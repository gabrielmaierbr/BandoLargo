//! Porta de entrada da sala: quem chega apresenta o convite aqui.

use std::collections::HashMap;
use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

use bandolargo_protocol::{Invite, Refusal, Reply, Request};

use crate::node::Command;

/// Porta preferida. Ocupada, o sistema escolhe outra.
const PORT: u16 = 47800;
const TIMEOUT: Duration = Duration::from_secs(5);
/// Conversas de entrada ao mesmo tempo. As demais esperam.
const MAX_GREETINGS: usize = 8;

/// Alguém na porta, à espera de resposta.
pub struct Knock {
    pub request: Request,
    pub from: IpAddr,
    stream: TcpStream,
}

impl Knock {
    pub fn answer(mut self, answer: Result<&Reply, Refusal>) -> io::Result<()> {
        Reply::write(answer, &mut self.stream)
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
    pub fn open(commands: Sender<Command>) -> io::Result<Self> {
        let any = Ipv4Addr::UNSPECIFIED;
        let listener = TcpListener::bind((any, PORT)).or_else(|_| TcpListener::bind((any, 0)))?;
        listener.set_nonblocking(true)?;
        let port = listener.local_addr()?.port();
        let closed = Arc::new(AtomicBool::new(false));
        let flag = closed.clone();
        thread::spawn(move || wait(&listener, &commands, &flag));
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
    limit(&stream)?;
    match Request::read(&mut stream)? {
        Ok(request) => {
            let _ = commands.send(Command::Knock(Knock { request, from, stream }));
            Ok(())
        }
        Err(refusal) => Reply::write(Err(refusal), &mut stream),
    }
}

fn limit(stream: &TcpStream) -> io::Result<()> {
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))
}

/// Apresenta o convite ao anfitrião.
pub fn knock(address: SocketAddr, request: &Request) -> io::Result<Result<Reply, Refusal>> {
    let mut stream = TcpStream::connect_timeout(&address, TIMEOUT)?;
    limit(&stream)?;
    request.write(&mut stream)?;
    Reply::read(&mut stream)
}

/// Convites errados por endereço. Quem insiste espera.
#[derive(Default)]
pub struct Attempts(HashMap<IpAddr, (u32, Instant)>);

impl Attempts {
    const LIMIT: u32 = 5;
    const PAUSE: Duration = Duration::from_secs(60);

    /// Confere o convite, sem nem olhar para quem errou demais.
    pub fn check(&mut self, from: IpAddr, invite: &Invite, secret: &str, now: Instant) -> bool {
        self.0.retain(|_, (_, last)| now.duration_since(*last) < Self::PAUSE);
        let blocked = self.0.get(&from).is_some_and(|(count, _)| *count >= Self::LIMIT);
        if !blocked && invite.accepts(secret) {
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
        let invite = Invite::new("10.0.0.1:1".parse().unwrap()).unwrap();
        let (guesser, friend) = ([10, 0, 0, 2].into(), [10, 0, 0, 3].into());
        let mut attempts = Attempts::default();
        let start = Instant::now();
        for _ in 0..Attempts::LIMIT {
            assert!(!attempts.check(guesser, &invite, "errado", start));
        }
        assert!(!attempts.check(guesser, &invite, &invite.secret, start));
        assert!(attempts.check(friend, &invite, &invite.secret, start));
        assert!(attempts.check(guesser, &invite, &invite.secret, start + Attempts::PAUSE));
    }
}
