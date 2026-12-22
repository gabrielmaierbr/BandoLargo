//! Troca inicial entre os dois computadores, por TCP na rede local.
//!
//! O convidado manda a senha e a oferta. O anfitrião só responde se a senha conferir.
//! Depois disso a conversa segue cifrada, direto entre os dois.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use crate::Result;
use crate::invite::Invite;

const PORT: u16 = 47800;
const TIMEOUT: Duration = Duration::from_secs(10);
/// Nenhuma mensagem legítima chega perto disto.
const MAX_MESSAGE: u32 = 64 * 1024;

pub struct Host {
    listener: TcpListener,
    pub invite: Invite,
}

/// Endereço deste computador na rede local.
fn local_ip() -> io::Result<IpAddr> {
    // Conectar um socket UDP só escolhe a rota. Nada é enviado.
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9))?;
    Ok(socket.local_addr()?.ip())
}

impl Host {
    pub fn open() -> Result<Self> {
        let any = Ipv4Addr::UNSPECIFIED;
        let listener = TcpListener::bind((any, PORT)).or_else(|_| TcpListener::bind((any, 0)))?;
        listener.set_nonblocking(true)?;
        let address = SocketAddr::new(local_ip()?, listener.local_addr()?.port());
        Ok(Self { listener, invite: Invite::new(address)? })
    }

    /// Espera um convidado com a senha certa. `None` se `cancelled` for ligado.
    pub fn wait<T>(
        &self,
        cancelled: &AtomicBool,
        mut answer: impl FnMut(IpAddr, &str) -> Result<(String, T)>,
    ) -> Result<Option<T>> {
        while !cancelled.load(Ordering::Relaxed) {
            match self.listener.accept() {
                Ok((stream, _)) => match self.greet(stream, &mut answer) {
                    Ok(Some(call)) => return Ok(Some(call)),
                    // Senha errada ou conexão estranha: continua esperando.
                    Ok(None) => {}
                    Err(error) => eprintln!("convidado recusado: {error}"),
                },
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(50));
                }
                Err(error) => return Err(error.into()),
            }
        }
        Ok(None)
    }

    fn greet<T>(
        &self,
        mut stream: TcpStream,
        answer: &mut impl FnMut(IpAddr, &str) -> Result<(String, T)>,
    ) -> Result<Option<T>> {
        stream.set_nonblocking(false)?;
        limit(&stream)?;
        if !self.invite.accepts(&read(&mut stream)?) {
            return Ok(None);
        }
        let offer = read(&mut stream)?;
        let (text, call) = answer(stream.local_addr()?.ip(), &offer)?;
        write(&mut stream, &text)?;
        Ok(Some(call))
    }
}

/// Entra pelo convite. `offer` recebe o endereço local que alcança o anfitrião.
pub fn join<T>(
    invite: &Invite,
    offer: impl FnOnce(IpAddr) -> Result<(String, T)>,
) -> Result<(String, T)> {
    let mut stream = TcpStream::connect_timeout(&invite.address, TIMEOUT)?;
    limit(&stream)?;
    let (text, call) = offer(stream.local_addr()?.ip())?;
    write(&mut stream, &invite.secret)?;
    write(&mut stream, &text)?;
    Ok((read(&mut stream)?, call))
}

fn limit(stream: &TcpStream) -> io::Result<()> {
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))
}

fn write(stream: &mut impl Write, text: &str) -> Result<()> {
    stream.write_all(&u32::try_from(text.len())?.to_be_bytes())?;
    Ok(stream.write_all(text.as_bytes())?)
}

fn read(stream: &mut impl Read) -> Result<String> {
    let mut len = [0; 4];
    stream.read_exact(&mut len)?;
    let len = u32::from_be_bytes(len);
    if len > MAX_MESSAGE {
        return Err("mensagem grande demais".into());
    }
    let mut data = vec![0; len as usize];
    stream.read_exact(&mut data)?;
    Ok(String::from_utf8(data)?)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn only_the_right_secret_gets_an_answer() {
        let mut host = Host::open().unwrap();
        host.invite.address.set_ip(Ipv4Addr::LOCALHOST.into());
        let good = host.invite.clone();
        let wrong = Invite { secret: "A".repeat(16), ..good.clone() };
        let cancelled = Arc::new(AtomicBool::new(false));
        let waiting = cancelled.clone();
        let host = thread::spawn(move || {
            host.wait(&waiting, |_, offer| Ok((format!("resposta a {offer}"), 7))).unwrap()
        });
        assert!(join(&wrong, |_| Ok(("intruso".into(), ()))).is_err());
        let (answer, ()) = join(&good, |_| Ok(("oferta".into(), ()))).unwrap();
        assert_eq!(answer, "resposta a oferta");
        assert_eq!(host.join().unwrap(), Some(7));
    }

    #[test]
    fn huge_message_is_refused() {
        assert!(read(&mut &[0xFF, 0xFF, 0xFF, 0xFF, 1][..]).is_err());
    }
}
