//! Uma porta UDP. Nos testes, tudo passa por um roteador de mentira neste computador.

use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::Duration;

/// Para o roteador de mentira, o endereço de verdade vai na frente: quatro bytes e a porta.
const HEAD: usize = 6;

pub struct Wire {
    socket: UdpSocket,
    gateway: Option<SocketAddr>,
}

impl Wire {
    pub fn open(ip: IpAddr, gateway: Option<SocketAddr>) -> io::Result<Self> {
        Ok(Self { socket: UdpSocket::bind((ip, 0))?, gateway })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    pub fn try_clone(&self) -> io::Result<Self> {
        Ok(Self { socket: self.socket.try_clone()?, gateway: self.gateway })
    }

    pub fn set_read_timeout(&self, limit: Option<Duration>) -> io::Result<()> {
        self.socket.set_read_timeout(limit)
    }

    pub fn set_nonblocking(&self, nonblocking: bool) -> io::Result<()> {
        self.socket.set_nonblocking(nonblocking)
    }

    pub fn send_to(&self, data: &[u8], to: SocketAddr) -> io::Result<usize> {
        match (self.gateway, to.ip()) {
            (None, _) => self.socket.send_to(data, to),
            (Some(gateway), IpAddr::V4(ip)) => {
                let head = [&ip.octets()[..], &to.port().to_be_bytes()].concat();
                self.socket.send_to(&[&head, data].concat(), gateway)
            }
            (Some(_), IpAddr::V6(_)) => Err(ErrorKind::AddrNotAvailable.into()),
        }
    }

    pub fn recv_from(&self, buffer: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        let (len, from) = self.socket.recv_from(buffer)?;
        if self.gateway.is_none() {
            return Ok((len, from));
        }
        let head = buffer[..len].first_chunk::<HEAD>().ok_or(ErrorKind::WouldBlock)?;
        let ip = Ipv4Addr::new(head[0], head[1], head[2], head[3]);
        let from = SocketAddr::new(ip.into(), u16::from_be_bytes([head[4], head[5]]));
        buffer.copy_within(HEAD..len, 0);
        Ok((len - HEAD, from))
    }
}
