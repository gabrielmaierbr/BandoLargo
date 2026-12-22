//! Atravessa roteadores: descobre o endereço público e, se houver, usa um retransmissor.

use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};
use std::time::{Duration, Instant};

use rtc_shared::{TransportContext, TransportMessage, TransportProtocol};
use rtc_turn::client::{Client, ClientConfig, Event};
use sansio::Protocol as _;

use crate::{Network, Result};

/// Espera pelas respostas antes de entrar sem elas.
const GATHER_LIMIT: Duration = Duration::from_millis(2500);
/// Roteadores esquecem o caminho depois de 30 s sem uso.
const KEEP_ALIVE: Duration = Duration::from_secs(20);

pub struct Traversal {
    client: Client,
    local: SocketAddr,
    servers: Vec<SocketAddr>,
    has_stun: bool,
    asked_at: Instant,
    /// Nosso endereço visto de fora.
    pub public: Option<SocketAddr>,
    /// Endereço no retransmissor.
    pub relayed: Option<SocketAddr>,
}

fn resolve(server: &str) -> Option<SocketAddr> {
    let with_port = if server.rsplit_once(':').is_some_and(|(_, port)| port.parse::<u16>().is_ok())
    {
        server.to_owned()
    } else {
        format!("{server}:3478")
    };
    with_port.to_socket_addrs().ok()?.find(SocketAddr::is_ipv4)
}

impl Traversal {
    /// `None` quando não há servidor configurado ou nenhum deles existe.
    pub fn open(local: SocketAddr, network: &Network) -> Option<Self> {
        let stun = network.stun.as_deref().and_then(resolve);
        let turn = network.turn.as_ref().and_then(|turn| Some((resolve(&turn.server)?, turn)));
        if !local.is_ipv4() || (stun.is_none() && turn.is_none()) {
            return None;
        }
        let text = |address: Option<SocketAddr>| address.map(|a| a.to_string()).unwrap_or_default();
        let config = ClientConfig {
            stun_serv_addr: text(stun),
            turn_serv_addr: text(turn.map(|(address, _)| address)),
            local_addr: local,
            username: turn.map(|(_, turn)| turn.user.clone()).unwrap_or_default(),
            password: turn.map(|(_, turn)| turn.password.clone()).unwrap_or_default(),
            ..ClientConfig::default()
        };
        let mut client = Client::new(config, rtc_crypto::default_provider().ok()?).ok()?;
        let now = Instant::now();
        if stun.is_some() {
            client.send_binding_request(now).ok()?;
        }
        if turn.is_some() {
            client.allocate(now).ok()?;
        }
        Some(Self {
            client,
            local,
            servers: stun.into_iter().chain(turn.map(|(address, _)| address)).collect(),
            has_stun: stun.is_some(),
            asked_at: now,
            public: None,
            relayed: None,
        })
    }

    /// Espera os endereços chegarem. Roda antes de a sala usar a porta.
    pub fn gather(&mut self, socket: &UdpSocket) -> Result<()> {
        let limit = Instant::now() + GATHER_LIMIT;
        let turn = self.servers.len() > usize::from(self.has_stun);
        let mut buffer = [0; 2048];
        socket.set_read_timeout(Some(Duration::from_millis(50)))?;
        while Instant::now() < limit {
            self.poll(socket, Instant::now(), &mut Vec::new());
            if (self.public.is_some() || !self.has_stun) && (self.relayed.is_some() || !turn) {
                break;
            }
            if let Ok((len, from)) = socket.recv_from(&mut buffer) {
                self.receive(from, &buffer[..len], Instant::now());
            }
        }
        Ok(())
    }

    /// O datagrama é de um dos servidores?
    pub fn owns(&self, from: SocketAddr) -> bool {
        self.servers.contains(&from)
    }

    pub fn receive(&mut self, from: SocketAddr, data: &[u8], now: Instant) {
        let _ = self.client.handle_read(TransportMessage {
            now,
            transport: TransportContext {
                local_addr: self.local,
                peer_addr: from,
                transport_protocol: TransportProtocol::UDP,
                ecn: None,
            },
            message: data.into(),
        });
    }

    /// Envia o que estiver pronto e junta em `arrived` o que veio pelo retransmissor.
    pub fn poll(
        &mut self,
        socket: &UdpSocket,
        now: Instant,
        arrived: &mut Vec<(SocketAddr, Vec<u8>)>,
    ) {
        if self.has_stun && now.duration_since(self.asked_at) > KEEP_ALIVE {
            self.asked_at = now;
            let _ = self.client.send_binding_request(now);
        }
        if self.client.poll_timeout().is_some_and(|at| at <= now) {
            let _ = self.client.handle_timeout(now);
        }
        while let Some(event) = self.client.poll_event() {
            match event {
                Event::BindingResponse(_, address) => self.public = Some(address),
                Event::AllocateResponse(_, address) => self.relayed = Some(address),
                Event::DataIndicationOrChannelData(_, from, data) => {
                    arrived.push((from, data.to_vec()));
                }
                _ => {}
            }
        }
        while let Some(message) = self.client.poll_write() {
            let _ = socket.send_to(&message.message, message.transport.peer_addr);
        }
    }

    pub fn wake(&mut self) -> Option<Instant> {
        self.client.poll_timeout()
    }

    /// Manda pelo retransmissor. O primeiro pacote para cada destino só pede a permissão: a
    /// conexão insiste sozinha.
    pub fn relay(&mut self, to: SocketAddr, data: &[u8], now: Instant) {
        let Some(relayed) = self.relayed else { return };
        let Ok(mut relay) = self.client.relay(relayed) else { return };
        if relay.send_to(now, data, to).is_err() {
            let _ = relay.create_permission(now, to);
        }
    }

    /// Devolve o endereço ao retransmissor.
    pub fn close(&mut self, socket: &UdpSocket) {
        if let Some(relayed) = self.relayed.take()
            && let Ok(mut relay) = self.client.relay(relayed)
        {
            let _ = relay.close(Instant::now());
        }
        self.poll(socket, Instant::now(), &mut Vec::new());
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
    let network = Network { stun: Some(server.to_owned()), ..Network::default() };
    let answer = || {
        let socket = UdpSocket::bind((crate::sockets::main_ip().ok()?, 0)).ok()?;
        let mut traversal = Traversal::open(socket.local_addr().ok()?, &network)?;
        traversal.gather(&socket).ok()?;
        traversal.public
    };
    answer().map_or(Outcome::Silent, Outcome::Answered)
}
