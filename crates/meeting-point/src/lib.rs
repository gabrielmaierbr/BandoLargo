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
const LEFT: u16 = 4005;
const MAX_LETTER: usize = 4 * 1024;
const MAX_LETTERS: usize = 32;
const TURN: Duration = Duration::from_millis(5);

/// A “sala” em que cada programa aberto deixa uma ligação, para serem contados.
const ONLINE: &str = "online";

enum Out {
    Data(Vec<u8>),
    Count(usize),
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
    /// Pedidos à espera do anfitrião, por remetente. Aqui não vencem.
    letters: HashMap<String, Vec<u8>>,
}

/// O número de um pedido à espera sai do começo do nome dele, para a resposta achar o caminho.
fn number_of(letter: &str) -> u32 {
    u32::from_str_radix(&letter[..8], 16).unwrap_or_default()
}

impl Room {
    fn tell(&self, number: u32, data: &[u8]) {
        if let Some(host) = &self.host {
            let _ = host.out.send(Out::Data([&number.to_be_bytes()[..], data].concat()));
        }
    }

    /// Conta quem está aqui, e diz a todos.
    fn count(&self) {
        for guest in self.guests.values() {
            let _ = guest.send(Out::Count(self.guests.len()));
        }
    }

    /// Grava, troca ou, sem conteúdo, apaga o pedido deste remetente.
    fn write(&mut self, letter: &str, data: &[u8]) -> bool {
        if data.is_empty() {
            self.letters.remove(letter);
            return true;
        }
        let is_full = self.letters.len() >= MAX_LETTERS && !self.letters.contains_key(letter);
        if data.len() > MAX_LETTER || is_full {
            return false;
        }
        self.letters.insert(letter.to_owned(), data.to_vec());
        self.tell(number_of(letter), data);
        true
    }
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
                        thread::spawn(move || attend(stream, &rooms, &is_closed));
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
    /// O nome do pedido que ele traz.
    letter: Option<String>,
    /// Sem anfitrião: só deixa o pedido.
    is_writer: bool,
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
    if request.uri().path() == "/v1/online" {
        let mut rooms = lock(rooms);
        let place = rooms.entry(ONLINE.to_owned()).or_default();
        place.guests.insert(id, out);
        place.count();
        let room = ONLINE.to_owned();
        return Ok(Visitor { room, id, is_host: false, letter: None, is_writer: false });
    }
    let room = request.uri().path().strip_prefix("/v1/room/").unwrap_or_default();
    if room.len() != 64 {
        return Err(StatusCode::UPGRADE_REQUIRED);
    }
    let header = |name: &str| {
        let mut names = brand::ALL.iter().map(|brand| format!("{}{name}", brand.header));
        names.find_map(|name| request.headers().get(name)?.to_str().ok())
    };
    let mut rooms = lock(rooms);
    let place = rooms.entry(room.to_owned()).or_default();
    let is_host = header("-Owner").is_some();
    let is_name = |it: &&str| it.len() == 64 && it.bytes().all(|it| it.is_ascii_hexdigit());
    let letter = header("-Letter").filter(is_name).map(str::to_owned);
    let is_writer = !is_host && letter.is_some() && place.host.is_none();
    if let Some(owner) = header("-Owner") {
        let epoch = header("-Epoch").and_then(|epoch| epoch.parse().ok());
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
        place.letters.iter().for_each(|(name, data)| place.tell(number_of(name), data));
    } else if is_writer {
        // Nada a fazer até o pedido chegar.
    } else if place.host.is_none() {
        return Err(StatusCode::NOT_FOUND);
    } else if place.guests.len() >= MAX_GUESTS {
        return Err(StatusCode::SERVICE_UNAVAILABLE);
    } else {
        place.guests.insert(id, out);
    }
    Ok(Visitor { room: room.to_owned(), id, is_host, letter, is_writer })
}

fn attend(stream: TcpStream, rooms: &Rooms, closed: &AtomicBool) {
    let _ = stream.set_nonblocking(false);
    let (out, to_send) = channel();
    let mut visitor = None;
    #[allow(clippy::result_large_err)] // A biblioteca pede este tipo.
    let check = |request: &Request, answer: Response| {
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
                Out::Count(count) => socket.send(Message::text(count.to_string())),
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
            Ok(Message::Text(_)) if visitor.room == ONLINE => return hang_up(socket, TOO_MUCH),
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
            return hang_up(socket, TOO_MUCH);
        }
        if let Some(code) = pass(visitor, rooms, &data) {
            return hang_up(socket, code);
        }
    }
}

fn hang_up(socket: &mut WebSocket<TcpStream>, code: u16) {
    let _ = socket.close(Some(CloseFrame { code: code.into(), reason: "".into() }));
    let _ = socket.flush();
}

/// Devolve com que código desligar, quando acabou.
fn pass(visitor: &Visitor, rooms: &Rooms, data: &[u8]) -> Option<u16> {
    if visitor.room == ONLINE {
        return Some(TOO_MUCH);
    }
    let mut rooms = lock(rooms);
    let room = rooms.get_mut(&visitor.room)?;
    if let Some(letter) = visitor.letter.as_ref().filter(|_| visitor.is_writer || data.is_empty()) {
        return Some(if room.write(letter, data) { LEFT } else { TOO_MUCH });
    }
    if !visitor.is_host {
        if !data.is_empty() {
            room.tell(visitor.id, data);
        }
        return None;
    }
    // Número do convidado na frente. Sem mais nada, é para desligar.
    let (guest, content) = data.split_first_chunk::<4>()?;
    let number = u32::from_be_bytes(*guest);
    if let Some(guest) = room.guests.get(&number) {
        let _ = guest.send(if content.is_empty() {
            Out::Close(1000)
        } else {
            Out::Data(content.to_vec())
        });
    } else if !content.is_empty() {
        // A resposta a um pedido que esperava: já foi lido.
        room.letters.retain(|name, _| number_of(name) != number);
    }
    None
}

fn leave(visitor: &Visitor, rooms: &Rooms) {
    let mut rooms = lock(rooms);
    let Some(room) = rooms.get_mut(&visitor.room) else { return };
    if visitor.is_writer {
        return;
    }
    if !visitor.is_host {
        room.guests.remove(&visitor.id);
        if visitor.room == ONLINE {
            return room.count();
        }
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
