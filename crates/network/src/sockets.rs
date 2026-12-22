//! Portas de rede deste computador, uma por endereço, e os caminhos para fora dele.

use std::collections::HashMap;
use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

use bandolargo_protocol::is_local;
use str0m::Candidate;

use crate::node::Command;
use crate::traversal::Traversal;
use crate::{Network, Result};

/// Mais endereços que isto só atrasaria a conexão.
const MAX_SOCKETS: usize = 8;
/// Porta preferida para a voz. Ocupada, o sistema escolhe outra. A entrada usa o mesmo número,
/// para os outros saberem onde bater se esta pessoa virar anfitriã.
const PORT: u16 = 47800;

/// Origem, destino e conteúdo.
type Datagram = (SocketAddr, SocketAddr, Vec<u8>);

pub struct Sockets {
    sockets: HashMap<SocketAddr, UdpSocket>,
    /// Na rota principal.
    main: SocketAddr,
    traversal: Option<Traversal>,
    /// Endereço que o roteador abriu para a voz.
    mapped: Option<SocketAddr>,
    only_turn: bool,
    /// Simula o cabo fora do lugar.
    pub unplugged: bool,
}

/// Endereço da rota principal na rede local.
pub fn main_ip() -> io::Result<IpAddr> {
    // Conectar um socket UDP só escolhe a rota. Nada é enviado.
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9))?;
    Ok(socket.local_addr()?.ip())
}

/// Endereços que outro computador pode alcançar, com o da rota principal na frente.
fn addresses() -> io::Result<Vec<IpAddr>> {
    let mut found: Vec<_> = if_addrs::get_if_addrs()?
        .into_iter()
        .filter(|interface| !interface.is_loopback() && !interface.is_link_local())
        .map(|interface| interface.ip())
        .collect();
    if let Ok(main) = main_ip() {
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

fn open_at(ip: IpAddr) -> io::Result<UdpSocket> {
    UdpSocket::bind((ip, PORT)).or_else(|_| UdpSocket::bind((ip, 0)))
}

impl Sockets {
    /// Um endereço que não abre é ignorado, desde que sobre algum.
    pub fn open() -> io::Result<Self> {
        let mut sockets = HashMap::new();
        let mut main = None;
        let mut failure = ErrorKind::AddrNotAvailable.into();
        for ip in addresses()? {
            match open_at(ip).and_then(|socket| Ok((socket.local_addr()?, socket))) {
                Ok((address, socket)) => {
                    main.get_or_insert(address);
                    sockets.insert(address, socket);
                }
                Err(error) => failure = error,
            }
        }
        let main = main.ok_or(failure)?;
        let (traversal, mapped) = (None, None);
        Ok(Self { sockets, main, traversal, mapped, only_turn: false, unplugged: false })
    }

    /// Pergunta a servidores de fora como sair da rede. Pode levar alguns segundos, e roda
    /// antes de [`Sockets::listen`].
    pub fn explore(&mut self, network: &Network) {
        self.only_turn = network.only_turn;
        let Some(socket) = self.sockets.get(&self.main) else { return };
        if let Some(mut traversal) = Traversal::open(self.main, network)
            && traversal.gather(socket).is_ok()
        {
            self.traversal = Some(traversal);
        }
    }

    pub const fn main(&self) -> SocketAddr {
        self.main
    }

    pub const fn set_mapped(&mut self, address: SocketAddr) {
        self.mapped = Some(address);
    }

    /// Endereços próprios de IPv6 que valem na internet.
    pub fn global_v6(&self) -> impl Iterator<Item = IpAddr> {
        self.sockets.keys().map(SocketAddr::ip).filter(|ip| ip.is_ipv6() && !is_local(*ip))
    }

    /// Onde esta pessoa atenderia a porta, se virasse anfitriã.
    pub fn doors(&self) -> Vec<SocketAddr> {
        let port = self.main.port();
        let mut doors = vec![self.main];
        doors.extend(self.global_v6().map(|ip| SocketAddr::new(ip, port)));
        doors
    }

    /// Todos os caminhos a oferecer para a outra pessoa.
    pub fn candidates(&self) -> Result<Vec<Candidate>> {
        let mut all = Vec::new();
        let traversal = self.traversal.as_ref();
        if !self.only_turn {
            for address in self.sockets.keys() {
                all.push(Candidate::host(*address, "udp")?);
            }
            let public = traversal.and_then(|traversal| traversal.public);
            for outside in public.into_iter().chain(self.mapped) {
                if outside != self.main {
                    all.push(Candidate::server_reflexive(outside, self.main, "udp")?);
                }
            }
        }
        if let Some(relayed) = traversal.and_then(|traversal| traversal.relayed) {
            all.push(Candidate::relayed(relayed, self.main, "udp")?);
        }
        Ok(all)
    }

    /// O endereço fica na mesma rede que este computador.
    pub fn is_near(&self, ip: IpAddr) -> bool {
        // Em IPv6 os vizinhos também têm endereços públicos, com a primeira metade igual à nossa.
        let neighbor = |own: IpAddr| match (own, ip) {
            (IpAddr::V6(own), IpAddr::V6(ip)) => own.segments()[..4] == ip.segments()[..4],
            _ => false,
        };
        is_local(ip) || self.sockets.keys().any(|address| neighbor(address.ip()))
    }

    pub fn is_relayed(&self, address: SocketAddr) -> bool {
        self.traversal.as_ref().is_some_and(|traversal| traversal.relayed == Some(address))
    }

    pub fn send(&mut self, source: SocketAddr, destination: SocketAddr, data: &[u8]) {
        if self.unplugged {
            return;
        }
        if self.is_relayed(source) {
            if let Some(traversal) = &mut self.traversal {
                traversal.relay(destination, data, Instant::now());
            }
        } else if let Some(socket) = self.sockets.get(&source) {
            // Um envio perdido é como um pacote perdido na rede.
            let _ = socket.send_to(data, destination);
        }
    }

    /// Conversa com os servidores de fora. Devolve o que chegou pelo retransmissor, como
    /// (origem, destino, dados), e quando voltar.
    pub fn poll(&mut self, now: Instant) -> (Vec<Datagram>, Option<Instant>) {
        let (Some(traversal), Some(socket)) = (&mut self.traversal, self.sockets.get(&self.main))
        else {
            return (Vec::new(), None);
        };
        if self.unplugged {
            return (Vec::new(), None);
        }
        let mut arrived = Vec::new();
        traversal.poll(socket, now, &mut arrived);
        let relayed = traversal.relayed;
        let arrived =
            arrived.into_iter().filter_map(|(from, data)| Some((from, relayed?, data))).collect();
        (arrived, traversal.wake())
    }

    /// Fica com o datagrama se ele for de um servidor de fora.
    pub fn takes(&mut self, from: SocketAddr, to: SocketAddr, data: &[u8]) -> bool {
        match &mut self.traversal {
            Some(traversal) if to == self.main && traversal.owns(from) => {
                traversal.receive(from, data, Instant::now());
                true
            }
            _ => false,
        }
    }

    /// Entrega o que chega a `commands`, até a sala acabar.
    pub fn listen(&self, commands: &Sender<Command>) -> io::Result<()> {
        for (local, socket) in &self.sockets {
            let (local, socket, commands) = (*local, socket.try_clone()?, commands.clone());
            socket.set_read_timeout(Some(Duration::from_millis(500)))?;
            thread::spawn(move || receive(local, &socket, &commands));
        }
        Ok(())
    }

    pub fn close(&mut self) {
        if let (Some(traversal), Some(socket)) = (&mut self.traversal, self.sockets.get(&self.main))
        {
            traversal.close(socket);
        }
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
