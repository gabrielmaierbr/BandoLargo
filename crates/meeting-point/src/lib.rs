//! O ponto de encontro dentro deste processo, para os testes. Segue as mesmas regras do de verdade,
//! em `meeting-point/src/index.js`: ao mudar um, mudar o outro.

use std::collections::HashMap;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::http::StatusCode;
use tungstenite::protocol::CloseFrame;
use tungstenite::{Message, WebSocket, accept_hdr};

const MAX_MESSAGE: usize = 64 * 1024;
const MAX_GUESTS: usize = 16;
const MAX_GUEST_MESSAGES: u32 = 4;
const REPLACED: u16 = 4001;
const TOO_MUCH: u16 = 4002;
const HOST_GONE: u16 = 4004;
const TURN: Duration = Duration::from_millis(5);

enum Out {
    Data(Vec<u8>),
    Close(u16),
}

struct Host {
    id: u32,
    epoch: u64,
    out: Sender<Out>,
}

#[derive(Default)]
struct Room {
    owner: Option<String>,
    host: Option<Host>,
    guests: HashMap<u32, Sender<Out>>,
}

type Rooms = Arc<Mutex<HashMap<String, Room>>>;

/// Descartar desliga, com todos os que estão nele.
pub struct Server {
    pub address: String,
    closed: Arc<AtomicBool>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
    }
}

impl Default for Server {
    fn default() -> Self {
        Self::start()
    }
}

impl Server {
    /// # Panics
    /// Quando o sistema não libera uma porta.
    pub fn start() -> Self {
        Self::start_with(None)
    }

    /// O mesmo, entregando a senha de um retransmissor: endereço, nome e senha.
    ///
    /// # Panics
    /// Quando o sistema não libera uma porta.
    pub fn start_with(relay: Option<[String; 3]>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let closed = Arc::new(AtomicBool::new(false));
        let (rooms, is_closed) = (Rooms::default(), closed.clone());
        thread::spawn(move || {
            while !is_closed.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let (rooms, is_closed) = (rooms.clone(), is_closed.clone());
                        let relay = relay.clone();
                        thread::spawn(move || attend(stream, &rooms, relay.as_ref(), &is_closed));
                    }
                    Err(_) => thread::sleep(TURN),
                }
            }
        });
        Self { address, closed }
    }
}

fn lock(rooms: &Rooms) -> MutexGuard<'_, HashMap<String, Room>> {
    rooms.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Quem se ligou: o anfitrião ou um convidado, com o número dele.
struct Visitor {
    room: String,
    id: u32,
    is_host: bool,
}

fn refuse(status: StatusCode) -> ErrorResponse {
    let mut answer = ErrorResponse::new(None);
    *answer.status_mut() = status;
    if status == StatusCode::NOT_FOUND {
        answer.headers_mut().insert("X-Bando", 1.into());
    }
    answer
}

fn admit(request: &Request, rooms: &Rooms, out: Sender<Out>) -> Result<Visitor, StatusCode> {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let room = request.uri().path().strip_prefix("/v1/room/").unwrap_or_default();
    if room.len() != 64 {
        return Err(StatusCode::UPGRADE_REQUIRED);
    }
    let header = |name| request.headers().get(name).and_then(|value| value.to_str().ok());
    let mut rooms = lock(rooms);
    let place = rooms.entry(room.to_owned()).or_default();
    let is_host = header("X-Bando-Owner").is_some();
    if let Some(owner) = header("X-Bando-Owner") {
        let epoch = header("X-Bando-Epoch").and_then(|epoch| epoch.parse().ok());
        let epoch = epoch.filter(|_| owner.len() == 64).ok_or(StatusCode::BAD_REQUEST)?;
        let is_older = place.host.as_ref().is_some_and(|host| host.epoch > epoch);
        if place.owner.as_deref().is_some_and(|known| known != owner) || is_older {
            return Err(StatusCode::CONFLICT);
        }
        place.owner = Some(owner.to_owned());
        if let Some(old) = place.host.replace(Host { id, epoch, out }) {
            let _ = old.out.send(Out::Close(REPLACED));
        }
        for (_, guest) in place.guests.drain() {
            let _ = guest.send(Out::Close(HOST_GONE));
        }
    } else if place.host.is_none() {
        return Err(StatusCode::NOT_FOUND);
    } else if place.guests.len() >= MAX_GUESTS {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    } else {
        place.guests.insert(id, out);
    }
    Ok(Visitor { room: room.to_owned(), id, is_host })
}

fn attend(stream: TcpStream, rooms: &Rooms, relay: Option<&[String; 3]>, closed: &AtomicBool) {
    let _ = stream.set_nonblocking(false);
    let (out, to_send) = channel();
    let mut visitor = None;
    #[allow(clippy::result_large_err)] // A biblioteca pede este tipo.
    let check = |request: &Request, answer: Response| {
        if request.uri().path() == "/v1/relay" {
            let mut refusal = refuse(StatusCode::NOT_FOUND);
            let names = ["X-Bando-Relay", "X-Bando-User", "X-Bando-Password"];
            for (name, value) in names.into_iter().zip(relay.into_iter().flatten()) {
                refusal.headers_mut().insert(name, value.parse().unwrap());
            }
            refusal.headers_mut().insert("X-Bando-Seconds", 43_200.into());
            return Err(refusal);
        }
        visitor = Some(admit(request, rooms, out).map_err(refuse)?);
        Ok(answer)
    };
    let socket = accept_hdr(stream, check).ok();
    let Some(visitor) = visitor else { return };
    if let Some(mut socket) = socket {
        let _ = socket.get_ref().set_read_timeout(Some(TURN));
        serve(&mut socket, &visitor, rooms, &to_send, closed);
    }
    leave(&visitor, rooms);
}

fn serve(
    socket: &mut WebSocket<TcpStream>,
    visitor: &Visitor,
    rooms: &Rooms,
    to_send: &Receiver<Out>,
    closed: &AtomicBool,
) {
    let mut sent = 0;
    while !closed.load(Ordering::Relaxed) {
        for out in to_send.try_iter() {
            let done = match out {
                Out::Data(data) => socket.send(Message::binary(data)),
                Out::Close(code) => {
                    let frame = CloseFrame { code: code.into(), reason: "".into() };
                    let _ = socket.close(Some(frame));
                    let _ = socket.flush();
                    return;
                }
            };
            if done.is_err() {
                return;
            }
        }
        let data = match socket.read() {
            Ok(Message::Text(text)) if text.as_str() == "ping" => {
                let _ = socket.send(Message::text("pong"));
                continue;
            }
            Ok(Message::Binary(data)) => data,
            Ok(Message::Close(_)) => return,
            Ok(_) => continue,
            Err(tungstenite::Error::Io(error))
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                continue;
            }
            Err(_) => return,
        };
        sent += 1;
        let is_too_much =
            data.len() > MAX_MESSAGE || (!visitor.is_host && sent > MAX_GUEST_MESSAGES);
        if is_too_much {
            let frame = CloseFrame { code: TOO_MUCH.into(), reason: "".into() };
            let _ = socket.close(Some(frame));
            let _ = socket.flush();
            return;
        }
        pass(visitor, rooms, &data);
    }
}

fn pass(visitor: &Visitor, rooms: &Rooms, data: &[u8]) {
    let rooms = lock(rooms);
    let Some(room) = rooms.get(&visitor.room) else { return };
    if !visitor.is_host {
        if let Some(host) = room.host.as_ref().filter(|_| !data.is_empty()) {
            let _ = host.out.send(Out::Data([&visitor.id.to_be_bytes()[..], data].concat()));
        }
        return;
    }
    // Número do convidado na frente. Sem mais nada, é para desligar.
    let Some((guest, content)) = data.split_first_chunk::<4>() else { return };
    if let Some(guest) = room.guests.get(&u32::from_be_bytes(*guest)) {
        let _ = guest.send(if content.is_empty() {
            Out::Close(1000)
        } else {
            Out::Data(content.to_vec())
        });
    }
}

fn leave(visitor: &Visitor, rooms: &Rooms) {
    let mut rooms = lock(rooms);
    let Some(room) = rooms.get_mut(&visitor.room) else { return };
    if !visitor.is_host {
        room.guests.remove(&visitor.id);
        if let Some(host) = &room.host {
            let _ = host.out.send(Out::Data(visitor.id.to_be_bytes().to_vec()));
        }
    } else if room.host.as_ref().is_some_and(|host| host.id == visitor.id) {
        room.host = None;
        for (_, guest) in room.guests.drain() {
            let _ = guest.send(Out::Close(HOST_GONE));
        }
    }
}
