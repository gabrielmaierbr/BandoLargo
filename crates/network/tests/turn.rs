//! Chamada em que toda a voz passa por um retransmissor de verdade, neste computador.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use bandolargo_meeting_point as meeting_point;
use bandolargo_network::{Network, Outcome, Path, Room, Sink, Turn, check_stun};
use rtc_shared::{TransportContext, TransportProtocol};
use rtc_stun::integrity::MessageIntegrity;
use rtc_turn::server::{AllocationId, Authenticator, Event, Server, ServerConfig};

const REALM: &str = "bando";

struct Users(Vec<u8>);

impl Authenticator for Users {
    fn credential_key(&self, username: &str, _: &str) -> Option<Vec<u8>> {
        (username == "gato").then(|| self.0.clone())
    }

    fn allow_peer(&self, _: &str, _: SocketAddr) -> bool {
        true
    }
}

/// Liga o retransmissor e devolve o endereço dele.
fn start_server(running: Arc<AtomicBool>) -> SocketAddr {
    let route = UdpSocket::bind("0.0.0.0:0").unwrap();
    route.connect("192.0.2.1:9").unwrap();
    let ip = route.local_addr().unwrap().ip();
    let listener = UdpSocket::bind((ip, 0)).unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let provider = rtc_crypto::default_provider().unwrap();
    let key = MessageIntegrity::long_term_integrity_key(
        "gato".into(),
        REALM.into(),
        "ninja".into(),
        provider.crypto(),
    )
    .unwrap();
    thread::spawn(move || {
        let config = ServerConfig { realm: REALM.into(), ..Default::default() };
        let mut server =
            Server::new(config, Arc::new(Users(key)), provider, Instant::now()).unwrap();
        let mut relays: HashMap<AllocationId, UdpSocket> = HashMap::new();
        let mut buffer = vec![0; 65536];
        while running.load(Ordering::Relaxed) {
            let now = Instant::now();
            server.handle_timeout(now).unwrap();
            loop {
                match listener.recv_from(&mut buffer) {
                    Ok((len, peer_addr)) => {
                        let transport = TransportContext {
                            local_addr: address,
                            peer_addr,
                            transport_protocol: TransportProtocol::UDP,
                            ecn: None,
                        };
                        let _ = server.handle_datagram(now, transport, &buffer[..len]);
                    }
                    Err(error) if error.kind() == ErrorKind::ConnectionReset => {}
                    Err(_) => break,
                }
            }
            for (id, socket) in &relays {
                while let Ok((len, peer)) = socket.recv_from(&mut buffer) {
                    let _ = server.handle_peer_data(now, *id, peer, &buffer[..len]);
                }
            }
            while let Some(event) = server.poll_event() {
                match event {
                    Event::AllocateRelay { allocation_id, .. } => {
                        let socket = UdpSocket::bind((ip, 0)).unwrap();
                        socket.set_nonblocking(true).unwrap();
                        let relay = socket.local_addr().unwrap();
                        server.complete_allocate(now, allocation_id, Ok(relay)).unwrap();
                        relays.insert(allocation_id, socket);
                    }
                    Event::ReleaseRelay { allocation_id } => {
                        relays.remove(&allocation_id);
                    }
                    Event::SendToClient { transport, data } => {
                        let _ = listener.send_to(&data, transport.peer_addr);
                    }
                    Event::SendToPeer { allocation_id, peer, data } => {
                        if let Some(socket) = relays.get(&allocation_id) {
                            let _ = socket.send_to(&data, peer);
                        }
                    }
                    _ => {}
                }
            }
            thread::sleep(Duration::from_millis(1));
        }
    });
    address
}

struct Counter(Arc<AtomicU32>);

impl Sink for Counter {
    fn voice(&mut self, _: u64, _: &[u8], _: u64) -> u32 {
        self.0.fetch_add(1, Ordering::Relaxed);
        0
    }
}

#[test]
fn voice_goes_through_the_relay_when_nothing_else_works() {
    let running = Arc::new(AtomicBool::new(true));
    let server = start_server(running.clone()).to_string();
    // O mesmo servidor responde à pergunta sobre o endereço público.
    assert!(matches!(check_stun(&server), Outcome::Answered(_)));

    let meeting = meeting_point::Server::start();
    let network = |password: &str| Network {
        meeting: vec![meeting.address.clone()],
        turn: Some(Turn { server: server.clone(), user: "gato".into(), password: password.into() }),
        only_turn: true,
        ..Network::default()
    };
    let heard = Arc::new(AtomicU32::new(0));
    let sinks = || {
        let heard = heard.clone();
        Box::new(move |_| Box::new(Counter(heard.clone())) as Box<dyn Sink>)
    };
    let host = Room::host("Ana", "Sala", (false, false), network("ninja"), sinks()).unwrap();
    let invite = host.snapshot().invite.unwrap_or_else(|| {
        thread::sleep(Duration::from_secs(3));
        host.snapshot().invite.unwrap()
    });
    let guest = Room::join(invite, "Leo", (false, false), network("ninja"), sinks());
    let limit = Instant::now() + Duration::from_secs(15);
    while heard.load(Ordering::Relaxed) < 20 {
        assert!(Instant::now() < limit, "{:?}", guest.snapshot());
        guest.media().voice(bandolargo_clock::now(), &[1; 40]);
        thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(host.snapshot().people[0].path, Some(Path::Relayed));
    guest.leave();
    host.close();
    running.store(false, Ordering::Relaxed);
}

#[test]
#[ignore = "pergunta a um servidor público da internet"]
fn public_stun_answers() {
    assert!(matches!(check_stun("stun.cloudflare.com:3478"), Outcome::Answered(_)));
    assert_eq!(check_stun("nao.existe.invalid:3478"), Outcome::Silent);
}
