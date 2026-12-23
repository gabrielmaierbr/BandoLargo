//! Descobre como este computador é visto de fora, perguntando a um servidor STUN (RFC 8489).
//!
//! Atravessa quase todos os roteadores. Entre duas redes muito restritas faltaria um
//! retransmissor (TURN), que existiu até a 0.9.0: ver o commit `6b10577`.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

use crate::Result;

/// Espera pela resposta antes de entrar sem ela.
const GATHER_LIMIT: Duration = Duration::from_millis(2500);
/// Uma pergunta pode se perder no caminho.
const ASK_AGAIN: Duration = Duration::from_millis(500);
/// Roteadores esquecem o caminho depois de 30 s sem uso.
const KEEP_ALIVE: Duration = Duration::from_secs(20);

const REQUEST: u16 = 0x0001;
const SUCCESS: u16 = 0x0101;
const COOKIE: [u8; 4] = [0x21, 0x12, 0xA4, 0x42];
const XOR_MAPPED_ADDRESS: u16 = 0x0020;

/// Só a resposta com a mesma marca vale: outra pessoa não consegue inventar um endereço.
type Mark = [u8; 12];

pub struct Traversal {
    server: SocketAddr,
    mark: Mark,
    asked_at: Instant,
    /// Nosso endereço visto de fora.
    pub public: Option<SocketAddr>,
}

fn resolve(server: &str) -> Option<SocketAddr> {
    server.to_socket_addrs().ok()?.find(SocketAddr::is_ipv4)
}

fn question(mark: Mark) -> Vec<u8> {
    [&REQUEST.to_be_bytes()[..], &[0, 0], &COOKIE, &mark].concat()
}

/// O endereço que a resposta conta. `None` se ela não for desta pergunta.
fn answer(data: &[u8], mark: Mark) -> Option<SocketAddr> {
    let (head, mut rest) = data.split_at_checked(20)?;
    if head[..2] != SUCCESS.to_be_bytes() || head[4..8] != COOKIE || head[8..] != mark {
        return None;
    }
    while let Some((head, content)) = rest.split_first_chunk::<4>() {
        let kind = u16::from_be_bytes([head[0], head[1]]);
        let len = usize::from(u16::from_be_bytes([head[2], head[3]]));
        let value = content.get(..len)?;
        if kind == XOR_MAPPED_ADDRESS {
            return address(value, mark);
        }
        // Cada parte ocupa um múltiplo de quatro.
        rest = content.get(len.next_multiple_of(4)..)?;
    }
    None
}

/// Vem embaralhado, para nenhum roteador no caminho o trocar.
fn address(value: &[u8], mark: Mark) -> Option<SocketAddr> {
    let (head, ip) = value.split_first_chunk::<4>()?;
    let port = u16::from_be_bytes([head[2] ^ COOKIE[0], head[3] ^ COOKIE[1]]);
    let mut mask = [0; 16];
    mask[..4].copy_from_slice(&COOKIE);
    mask[4..].copy_from_slice(&mark);
    let ip: IpAddr = match head[1] {
        1 => {
            let ip: [u8; 4] = ip.try_into().ok()?;
            Ipv4Addr::from(std::array::from_fn(|at| ip[at] ^ mask[at])).into()
        }
        2 => {
            let ip: [u8; 16] = ip.try_into().ok()?;
            Ipv6Addr::from(std::array::from_fn::<u8, 16, _>(|at| ip[at] ^ mask[at])).into()
        }
        _ => return None,
    };
    Some(SocketAddr::new(ip, port))
}

impl Traversal {
    /// `None` quando não há servidor, ou ele não existe.
    pub fn open(local: SocketAddr, server: Option<&str>) -> Option<Self> {
        let server = server.filter(|_| local.is_ipv4()).and_then(resolve)?;
        let mut mark = Mark::default();
        aws_lc_rs::rand::fill(&mut mark).ok()?;
        Some(Self { server, mark, asked_at: Instant::now(), public: None })
    }

    fn ask(&mut self, socket: &UdpSocket) {
        self.asked_at = Instant::now();
        let _ = socket.send_to(&question(self.mark), self.server);
    }

    /// Espera o endereço chegar. Roda antes de a sala usar a porta.
    pub fn gather(&mut self, socket: &UdpSocket) -> Result<()> {
        let limit = Instant::now() + GATHER_LIMIT;
        let mut buffer = [0; 2048];
        socket.set_read_timeout(Some(Duration::from_millis(50)))?;
        self.ask(socket);
        while self.public.is_none() && Instant::now() < limit {
            if self.asked_at.elapsed() > ASK_AGAIN {
                self.ask(socket);
            }
            if let Ok((len, from)) = socket.recv_from(&mut buffer)
                && self.owns(from)
            {
                self.receive(&buffer[..len]);
            }
        }
        Ok(())
    }

    /// O datagrama é do servidor?
    pub fn owns(&self, from: SocketAddr) -> bool {
        self.server == from
    }

    pub fn receive(&mut self, data: &[u8]) {
        self.public = answer(data, self.mark).or(self.public);
    }

    /// Pergunta de novo de tempos em tempos, para o roteador não fechar o caminho.
    pub fn keep(&mut self, socket: &UdpSocket) {
        if self.asked_at.elapsed() > KEEP_ALIVE {
            self.ask(socket);
        }
    }
}

/// O que o teste de conexão descobriu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Nosso endereço público.
    Answered(SocketAddr),
    /// O servidor não existe ou não respondeu.
    Silent,
}

/// Pergunta ao servidor STUN qual é o nosso endereço. Demora até alguns segundos.
pub fn check_stun(server: &str) -> Outcome {
    let answer = || {
        let socket = UdpSocket::bind((crate::sockets::main_ip().ok()?, 0)).ok()?;
        let mut traversal = Traversal::open(socket.local_addr().ok()?, Some(server))?;
        traversal.gather(&socket).ok()?;
        traversal.public
    };
    answer().map_or(Outcome::Silent, Outcome::Answered)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O exemplo da RFC 5769, com a parte `SOFTWARE` antes do endereço.
    #[test]
    fn reads_the_example_from_the_standard() {
        let mark = [0xb7, 0xe7, 0xa7, 0x01, 0xbc, 0x34, 0xd6, 0x86, 0xfa, 0x87, 0xdf, 0xae];
        let head = [&[0x01, 0x01, 0x00, 0x1c][..], &COOKIE, &mark].concat();
        let software = b"\x80\x22\x00\x0btest vector ";
        let v4 = b"\x00\x20\x00\x08\x00\x01\xa1\x47\xe1\x12\xa6\x43";
        let data = [&head[..], software, v4].concat();
        assert_eq!(answer(&data, mark), Some("192.0.2.1:32853".parse().unwrap()));
        let v6 = b"\x00\x20\x00\x14\x00\x02\xa1\x47\x01\x13\xa9\xfa\xa5\xd3\xf1\x79\
            \xbc\x25\xf4\xb5\xbe\xd2\xb9\xd9";
        let data6 = [&head[..], v6].concat();
        let expected = "[2001:db8:1234:5678:11:2233:4455:6677]:32853".parse().unwrap();
        assert_eq!(answer(&data6, mark), Some(expected));
        // De outra pergunta, cortada em qualquer lugar, ou de outro tipo.
        assert_eq!(answer(&data, [0; 12]), None);
        for len in 0..data.len() {
            assert_eq!(answer(&data[..len], mark), None, "{len}");
        }
        assert_eq!(answer(&question(mark), mark), None);
    }

    #[test]
    #[ignore = "pergunta a um servidor público da internet"]
    fn public_server_answers() {
        assert!(matches!(check_stun(crate::STUN), Outcome::Answered(_)));
        assert_eq!(check_stun("nao.existe.invalid:3478"), Outcome::Silent);
    }
}
