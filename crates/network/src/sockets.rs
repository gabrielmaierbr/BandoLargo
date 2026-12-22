//! Portas de rede deste computador, uma por endereço.

use std::collections::HashMap;
use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::mpsc::Sender;
use std::thread;

use crate::node::Command;

/// Mais endereços que isto só atrasaria a conexão.
const MAX_SOCKETS: usize = 8;

pub struct Sockets(HashMap<SocketAddr, UdpSocket>);

/// Endereço da rota principal na rede local.
pub fn main_ip() -> io::Result<IpAddr> {
    // Conectar um socket UDP só escolhe a rota. Nada é enviado.
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9))?;
    Ok(socket.local_addr()?.ip())
}

/// Endereços que outro computador pode alcançar, com o da rota principal na frente.
fn addresses() -> io::Result<Vec<IpAddr>> {
    let main = main_ip();
    let mut found: Vec<_> = if_addrs::get_if_addrs()?
        .into_iter()
        .filter(|interface| !interface.is_loopback() && !interface.is_link_local())
        .map(|interface| interface.ip())
        .collect();
    if let Ok(main) = main {
        found.retain(|ip| *ip != main);
        found.insert(0, main);
    }
    found.truncate(MAX_SOCKETS);
    if found.is_empty() {
        // Sem rede ainda dá para conversar entre dois programas no mesmo computador.
        found.push(Ipv4Addr::LOCALHOST.into());
    }
    Ok(found)
}

impl Sockets {
    /// Um endereço que não abre é ignorado, desde que sobre algum.
    pub fn open() -> io::Result<Self> {
        let mut sockets = HashMap::new();
        let mut failure = ErrorKind::AddrNotAvailable.into();
        for ip in addresses()? {
            let opened =
                UdpSocket::bind((ip, 0)).and_then(|socket| Ok((socket.local_addr()?, socket)));
            match opened {
                Ok((address, socket)) => {
                    sockets.insert(address, socket);
                }
                Err(error) => failure = error,
            }
        }
        if sockets.is_empty() { Err(failure) } else { Ok(Self(sockets)) }
    }

    pub fn addresses(&self) -> impl Iterator<Item = SocketAddr> {
        self.0.keys().copied()
    }

    pub fn send(&self, source: SocketAddr, destination: SocketAddr, data: &[u8]) {
        if let Some(socket) = self.0.get(&source) {
            // Um envio perdido é como um pacote perdido na rede.
            let _ = socket.send_to(data, destination);
        }
    }

    /// Entrega o que chega a `commands`, até a sala acabar.
    pub fn listen(&self, commands: &Sender<Command>) -> io::Result<()> {
        for (local, socket) in &self.0 {
            let (local, socket, commands) = (*local, socket.try_clone()?, commands.clone());
            socket.set_read_timeout(Some(std::time::Duration::from_millis(500)))?;
            thread::spawn(move || receive(local, &socket, &commands));
        }
        Ok(())
    }
}

fn receive(local: SocketAddr, socket: &UdpSocket, commands: &Sender<Command>) {
    let mut buffer = vec![0; 2048];
    loop {
        let command = match socket.recv_from(&mut buffer) {
            Ok((len, from)) => Command::Datagram { from, to: local, data: buffer[..len].to_vec() },
            // Pausa para notar que a sala acabou, ou aviso de que um envio não chegou.
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::ConnectionReset
                ) =>
            {
                Command::Nothing
            }
            Err(_) => return,
        };
        if commands.send(command).is_err() {
            return;
        }
    }
}
