//! Porta de entrada da sala: quem chega apresenta o convite aqui.

use std::collections::HashMap;
use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use bandolargo_protocol::{Refusal, Reply, Request, Response};

use crate::meeting::Line;
use crate::node::Command;

const TIMEOUT: Duration = Duration::from_secs(5);
/// Quanto o anfitrião tem para decidir sobre quem chega.
pub const DECISION: Duration = Duration::from_secs(120);
/// Conversas de entrada ao mesmo tempo. As demais esperam.
const MAX_GREETINGS: usize = 8;

/// Alguém na porta, à espera de resposta.
pub struct Knock {
    pub request: Request,
    /// `None` pelo ponto de encontro, onde só chega quem tem a senha.
    pub from: Option<IpAddr>,
    way: Way,
}

/// Por onde a resposta volta.
enum Way {
    Direct(TcpStream),
    Meeting(Line),
}

impl Knock {
    pub const fn from_meeting(request: Request, line: Line) -> Self {
        Self { request, from: None, way: Way::Meeting(line) }
    }

    fn write(&mut self, response: &Response) -> io::Result<()> {
        match &mut self.way {
            Way::Direct(stream) => response.write(stream),
            Way::Meeting(line) => line.write(response),
        }
    }
    /// Avisa que o anfitrião está decidindo.
    pub fn ask_to_wait(&mut self) -> io::Result<()> {
        self.write(&Response::Wait)
    }

    pub fn answer(mut self, answer: Result<Reply, Refusal>) -> io::Result<()> {
        self.write(&match answer {
            Ok(reply) => Response::Accepted(Box::new(reply)),
            Err(refusal) => Response::Refused(refusal),
        })
    }

    /// A pessoa desistiu e fechou o programa.
    pub fn is_gone(&self) -> bool {
        let stream = match &self.way {
            Way::Direct(stream) => stream,
            Way::Meeting(line) => return line.is_gone(),
        };
        let mut byte = [0];
        let _ = stream.set_nonblocking(true);
        let closed = matches!(stream.peek(&mut byte), Ok(0));
        let _ = stream.set_nonblocking(false);
        closed
    }
}

/// Fecha a porta ao ser descartada.
pub struct Entrance {
    pub port: u16,
    closed: Arc<AtomicBool>,
}

impl Drop for Entrance {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
    }
}

impl Entrance {
    /// Abre em `port`. Ocupada, o sistema escolhe outra.
    pub fn open(port: u16, commands: &Sender<Command>) -> io::Result<Self> {
        let any = Ipv4Addr::UNSPECIFIED;
        let listener = TcpListener::bind((any, port)).or_else(|_| TcpListener::bind((any, 0)))?;
        let port = listener.local_addr()?.port();
        let closed = Arc::new(AtomicBool::new(false));
        let mut listeners = vec![listener];
        // Sem IPv6 neste computador, o IPv4 basta.
        listeners.extend(TcpListener::bind((Ipv6Addr::UNSPECIFIED, port)));
        for listener in listeners {
            listener.set_nonblocking(true)?;
            let (commands, closed) = (commands.clone(), closed.clone());
            thread::spawn(move || wait(&listener, &commands, &closed));
        }
        Ok(Self { port, closed })
    }
}

fn wait(listener: &TcpListener, commands: &Sender<Command>, closed: &AtomicBool) {
    let busy = Arc::new(AtomicUsize::new(0));
    while !closed.load(Ordering::Relaxed) {
        let arrived = if busy.load(Ordering::Relaxed) < MAX_GREETINGS {
            listener.accept()
        } else {
            Err(ErrorKind::WouldBlock.into())
        };
        let Ok((stream, from)) = arrived else {
            thread::sleep(Duration::from_millis(50));
            continue;
        };
        busy.fetch_add(1, Ordering::Relaxed);
        let (commands, busy) = (commands.clone(), busy.clone());
        thread::spawn(move || {
            // Conexão estranha: some sem resposta.
            let _ = greet(stream, from.ip(), &commands);
            busy.fetch_sub(1, Ordering::Relaxed);
        });
    }
}

fn greet(mut stream: TcpStream, from: IpAddr, commands: &Sender<Command>) -> io::Result<()> {
    stream.set_nonblocking(false)?;
    limit(&stream, TIMEOUT)?;
    match Request::read(&mut stream)? {
        Some(request) => {
            let _ = commands.send(Command::Knock(Knock {
                request,
                from: Some(from),
                way: Way::Direct(stream),
            }));
            Ok(())
        }
        None => Response::Refused(Refusal::Version).write(&mut stream),
    }
}

fn limit(stream: &TcpStream, time: Duration) -> io::Result<()> {
    stream.set_read_timeout(Some(time))?;
    stream.set_write_timeout(Some(TIMEOUT))
}

/// Liga para todos os endereços de uma vez e fica com o primeiro que atender.
fn reach(addresses: &[SocketAddr]) -> io::Result<TcpStream> {
    let (sender, answers) = channel();
    for address in addresses {
        let (address, sender) = (*address, sender.clone());
        thread::spawn(move || {
            let _ = sender.send(TcpStream::connect_timeout(&address, TIMEOUT));
        });
    }
    drop(sender);
    let mut failure = ErrorKind::AddrNotAvailable.into();
    for answer in answers {
        match answer {
            Ok(stream) => return Ok(stream),
            Err(error) => failure = error,
        }
    }
    Err(failure)
}

/// Apresenta o pedido ao anfitrião. `waiting` avisa que ele está decidindo.
pub fn knock(
    addresses: &[SocketAddr],
    request: &Request,
    waiting: impl Fn(),
) -> io::Result<Result<Reply, Refusal>> {
    let mut stream = reach(addresses)?;
    limit(&stream, TIMEOUT)?;
    request.write(&mut stream)?;
    loop {
        match Response::read(&mut stream)? {
            Response::Wait => {
                waiting();
                limit(&stream, DECISION + TIMEOUT)?;
            }
            Response::Refused(refusal) => return Ok(Err(refusal)),
            Response::Accepted(reply) => return Ok(Ok(*reply)),
        }
    }
}

/// Senhas erradas por endereço. Quem insiste espera.
#[derive(Default)]
pub struct Attempts(HashMap<IpAddr, (u32, Instant)>);

impl Attempts {
    const LIMIT: u32 = 5;
    const PAUSE: Duration = Duration::from_secs(60);

    /// `is_right` só vale para quem ainda não errou demais.
    pub fn check(&mut self, from: IpAddr, is_right: bool, now: Instant) -> bool {
        self.0.retain(|_, (_, last)| now.duration_since(*last) < Self::PAUSE);
        let blocked = self.0.get(&from).is_some_and(|(count, _)| *count >= Self::LIMIT);
        if !blocked && is_right {
            self.0.remove(&from);
            return true;
        }
        let entry = self.0.entry(from).or_insert((0, now));
        *entry = (entry.0 + 1, now);
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guessing_gets_blocked_for_a_while() {
        let (guesser, friend) = ([10, 0, 0, 2].into(), [10, 0, 0, 3].into());
        let mut attempts = Attempts::default();
        let start = Instant::now();
        for _ in 0..Attempts::LIMIT {
            assert!(!attempts.check(guesser, false, start));
        }
        assert!(!attempts.check(guesser, true, start));
        assert!(attempts.check(friend, true, start));
        assert!(attempts.check(guesser, true, start + Attempts::PAUSE));
    }

    #[test]
    fn first_door_to_answer_wins() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let open = listener.local_addr().unwrap();
        let closed = SocketAddr::new(open.ip(), 9);
        assert_eq!(reach(&[closed, open]).unwrap().peer_addr().unwrap(), open);
        assert!(reach(&[closed]).is_err());
        assert!(reach(&[]).is_err());
    }
}
