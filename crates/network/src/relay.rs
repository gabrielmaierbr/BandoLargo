//! Retransmissor (TURN), para quando duas redes não deixam a ligação direta se formar.
//!
//! O ponto de encontro entrega uma senha que vale por algumas horas. A chamada continua cifrada de
//! ponta a ponta: quem retransmite só vê pacotes. Havendo caminho direto, ele é o usado.

use std::net::{SocketAddr, UdpSocket};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use rtc_shared::{TransportContext, TransportMessage, TransportProtocol};
use rtc_turn::client::{Client, ClientConfig, Event};
use sansio::Protocol as _;

use crate::meeting;
use crate::traversal::resolve;

/// Senha de poucas horas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pass {
    /// `servidor:porta`
    pub server: String,
    pub user: String,
    pub password: String,
    pub until: Instant,
}

/// A última recebida, para não pedir outra a cada conversa.
static KNOWN: Mutex<Option<Pass>> = Mutex::new(None);

/// Sem uso garantido por este tempo, vale pedir outra.
const SPARE: Duration = Duration::from_secs(3600);
/// Depois de uma recusa. O servidor pode não ter retransmissor, ou já ter dado muitas hoje.
const AFTER_REFUSAL: Duration = Duration::from_secs(600);
static REFUSED: Mutex<Option<Instant>> = Mutex::new(None);

/// Uma senha válida. Demora até alguns segundos na primeira vez.
pub fn pass(servers: &[String]) -> Option<Pass> {
    let lock = |mutex: &'static Mutex<_>| mutex.lock().unwrap_or_else(PoisonError::into_inner);
    let mut known = lock(&KNOWN);
    if let Some(pass) = known.as_ref().filter(|pass| pass.until > Instant::now() + SPARE) {
        return Some(pass.clone());
    }
    let mut refused = REFUSED.lock().unwrap_or_else(PoisonError::into_inner);
    if refused.is_some_and(|at| at.elapsed() < AFTER_REFUSAL) {
        return None;
    }
    *known = servers.iter().find_map(|server| meeting::relay(server));
    *refused = known.is_none().then(Instant::now);
    known.clone()
}

pub struct Relay {
    client: Client,
    local: SocketAddr,
    server: SocketAddr,
    /// O nosso endereço no retransmissor.
    pub address: Option<SocketAddr>,
}

impl Relay {
    /// Pede um endereço. Ele chega em [`Self::address`], um instante depois.
    pub fn open(local: SocketAddr, pass: &Pass) -> Option<Self> {
        let server = resolve(&pass.server).filter(|_| local.is_ipv4())?;
        let config = ClientConfig {
            turn_serv_addr: server.to_string(),
            local_addr: local,
            username: pass.user.clone(),
            password: pass.password.clone(),
            ..ClientConfig::default()
        };
        let mut client = Client::new(config, rtc_crypto::default_provider().ok()?).ok()?;
        client.allocate(Instant::now()).ok()?;
        Some(Self { client, local, server, address: None })
    }

    /// O datagrama é do retransmissor?
    pub fn owns(&self, from: SocketAddr) -> bool {
        self.server == from
    }

    pub fn receive(&mut self, data: &[u8], now: Instant) {
        let _ = self.client.handle_read(TransportMessage {
            now,
            transport: TransportContext {
                local_addr: self.local,
                peer_addr: self.server,
                transport_protocol: TransportProtocol::UDP,
                ecn: None,
            },
            message: data.into(),
        });
    }

    /// Envia o que estiver pronto, e junta em `arrived` o que veio de outras pessoas.
    pub fn poll(
        &mut self,
        socket: &UdpSocket,
        now: Instant,
        arrived: &mut Vec<(SocketAddr, Vec<u8>)>,
    ) {
        if self.client.poll_timeout().is_some_and(|at| at <= now) {
            let _ = self.client.handle_timeout(now);
        }
        while let Some(event) = self.client.poll_event() {
            match event {
                Event::AllocateResponse(_, address) => self.address = Some(address),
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

    /// Manda a `to`. O primeiro pacote para cada destino só pede a permissão: a conexão insiste
    /// sozinha.
    pub fn send(&mut self, to: SocketAddr, data: &[u8], now: Instant) {
        let Some(address) = self.address else { return };
        let Ok(mut relay) = self.client.relay(address) else { return };
        if relay.send_to(now, data, to).is_err() {
            let _ = relay.create_permission(now, to);
        }
    }

    /// Devolve o endereço.
    pub fn close(&mut self, socket: &UdpSocket) {
        if let Some(address) = self.address.take()
            && let Ok(mut relay) = self.client.relay(address)
        {
            let _ = relay.close(Instant::now());
        }
        self.poll(socket, Instant::now(), &mut Vec::new());
    }
}
