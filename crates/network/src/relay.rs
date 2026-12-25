//! O caminho pelo servidor do grupo, para quando duas redes não se ligam direto.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

use nekoyobu_protocol::{
    Lent, LentPass, Relayed, Ticket, address_of, number_of, read_relayed, wrap_relayed,
};

use crate::wire::Wire;

/// Até o servidor responder.
const INSIST: Duration = Duration::from_millis(250);
/// Depois, só para o roteador não fechar o caminho.
const KEEP: Duration = Duration::from_secs(10);

/// Onde fica o servidor, e o bilhete que ele aceita.
#[derive(Debug, Clone)]
pub struct RelayPass {
    /// `endereço:porta`, em UDP.
    pub server: String,
    pub ticket: Ticket,
    /// A senha da sala, para quem não é do servidor.
    pub lent: Option<LentPass>,
    /// Ele aceita levar as telas inteiras, e não só o bastante para não ficar sem nada.
    pub is_ample: bool,
}

impl RelayPass {
    fn hello(&self) -> Vec<u8> {
        self.lent.map_or_else(|| self.ticket.hello(), |lent| self.ticket.visit(&lent))
    }

    /// O endereço deste computador que leva ao servidor.
    pub(crate) fn nearest(&self) -> io::Result<IpAddr> {
        let mut last = io::ErrorKind::AddrNotAvailable.into();
        for server in self.server.to_socket_addrs()? {
            let any: IpAddr = match server {
                SocketAddr::V4(_) => Ipv4Addr::UNSPECIFIED.into(),
                SocketAddr::V6(_) => Ipv6Addr::UNSPECIFIED.into(),
            };
            // Conectar um socket UDP só escolhe a rota. Nada é enviado.
            let route = UdpSocket::bind((any, 0)).and_then(|it| it.connect(server).map(|()| it));
            match route.and_then(|it| it.local_addr()) {
                Ok(local) => return Ok(local.ip()),
                Err(error) => last = error,
            }
        }
        Err(last)
    }
}

/// Se o repasse deste servidor responde daqui a quem tem esta senha. Leva até uns três segundos.
pub fn relay_answers(lent: &Lent) -> bool {
    let Ok(ticket) = Ticket::random() else { return false };
    let hello = ticket.visit(&lent.pass);
    let Ok(places) = lent.server.to_socket_addrs() else { return false };
    places.take(2).any(|server| {
        let any: IpAddr = if server.is_ipv4() {
            Ipv4Addr::UNSPECIFIED.into()
        } else {
            Ipv6Addr::UNSPECIFIED.into()
        };
        let Ok(socket) = UdpSocket::bind((any, 0)) else { return false };
        if socket.set_read_timeout(Some(INSIST)).is_err() {
            return false;
        }
        let mut answer = [0; 64];
        // A senha pode ainda estar a caminho, pela outra ligação.
        (0..12).any(|_| {
            let _ = socket.send_to(&hello, server);
            let heard = socket.recv_from(&mut answer);
            heard.is_ok_and(|(len, _)| read_relayed(&answer[..len]) == Some(Relayed::Ready))
        })
    })
}

pub struct Relay {
    server: SocketAddr,
    hello: Vec<u8>,
    /// O meu número, como um endereço.
    pub address: SocketAddr,
    pub is_ready: bool,
    asked: Option<Instant>,
}

impl Relay {
    /// `None` quando o servidor não é alcançável por esta porta.
    pub fn open(local: SocketAddr, pass: &RelayPass) -> Option<Self> {
        let mut found = pass.server.to_socket_addrs().ok()?;
        let server = found.find(|server| server.is_ipv4() == local.is_ipv4())?;
        let address = address_of(pass.ticket.number());
        Some(Self { server, hello: pass.hello(), address, is_ready: false, asked: None })
    }

    pub fn owns(&self, from: SocketAddr) -> bool {
        self.server == from
    }

    /// Apresenta-se de novo, quando for hora.
    pub fn keep(&mut self, wire: &Wire) {
        let wait = if self.is_ready { KEEP } else { INSIST };
        if self.asked.is_none_or(|at| at.elapsed() >= wait) {
            self.asked = Some(Instant::now());
            let _ = wire.send_to(&self.hello, self.server);
        }
    }

    /// De quem é o pacote, e o que há nele.
    pub fn receive<'a>(&mut self, data: &'a [u8]) -> Option<(SocketAddr, &'a [u8])> {
        match read_relayed(data)? {
            Relayed::Ready => {
                self.is_ready = true;
                None
            }
            Relayed::Data(number, content) => Some((address_of(number), content)),
            Relayed::Hello(_) | Relayed::Visit(..) => None,
        }
    }

    /// Por aqui só se fala com outro número.
    pub fn send(&self, wire: &Wire, to: SocketAddr, data: &[u8]) {
        if let Some(number) = number_of(to) {
            let _ = wire.send_to(&wrap_relayed(number, data), self.server);
        }
    }
}
