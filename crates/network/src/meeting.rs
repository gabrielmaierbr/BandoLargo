//! Ponto de encontro: um servidor que apresenta quem quer entrar a quem criou a sala.
//!
//! Serve para quando ninguém consegue bater direto à porta do anfitrião. Os dois lados ligam
//! para fora, que toda rede permite. Voz e tela nunca passam por ele.

use std::collections::HashMap;
use std::io::{self, ErrorKind};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use bandolargo_protocol::{Refusal, Request, Response};
use rustls::ClientConfig;
use rustls_platform_verifier::BuilderVerifierExt;
use tungstenite::client::IntoClientRequest;
use tungstenite::handshake::client::{
    ClientHandshake, Request as HttpRequest, Response as HttpResponse,
};
use tungstenite::http::HeaderMap;
use tungstenite::protocol::frame::coding::CloseCode;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Connector, Message, WebSocket, client_tls_with_config};

use crate::entrance::{DECISION, Knock};
use crate::node::Command;
use crate::seal::{Mark, Seal, random_owner};

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

const TIMEOUT: Duration = Duration::from_secs(5);
/// Intervalo entre olhar o que chegou e o que há para mandar.
const TURN: Duration = Duration::from_millis(50);
const PING_EVERY: Duration = Duration::from_secs(25);
/// Sem resposta aos sinais, a conexão morreu sem avisar.
const SILENCE_LIMIT: Duration = Duration::from_secs(60);
/// Espera entre as tentativas de religar, da primeira à última.
const RETRY: [u64; 4] = [1, 3, 10, 30];
/// Outro anfitrião assumiu esta sala.
const REPLACED: u16 = 4001;
/// Não há mais anfitrião.
const HOST_GONE: u16 = 4004;
/// O recado ficou à espera de quem está fora.
const LEFT: u16 = 4005;

/// Situação da conexão com o servidor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Connecting,
    Online,
    Down,
    /// Outra pessoa atende por esta sala.
    Taken,
}

/// Só um servidor de testes, neste mesmo computador, dispensa a conexão cifrada.
fn is_here(server: &str) -> bool {
    server.starts_with("localhost:") || server.starts_with("127.0.0.1:")
}

fn failed(error: impl std::fmt::Display) -> io::Error {
    io::Error::other(error.to_string())
}

fn dial(server: &str) -> io::Result<TcpStream> {
    let target = if server.contains(':') { server.to_owned() } else { format!("{server}:443") };
    let mut failure = ErrorKind::AddrNotAvailable.into();
    for address in target.to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(error) => failure = error,
        }
    }
    Err(failure)
}

/// Os certificados são conferidos pelo próprio sistema, como em um navegador.
fn connector() -> io::Result<Connector> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .and_then(BuilderVerifierExt::with_platform_verifier)
        .map_err(failed)?
        .with_no_client_auth();
    Ok(Connector::Rustls(Arc::new(config)))
}

type Handshake = Result<(Socket, HttpResponse), tungstenite::HandshakeError<Client>>;
type Client = ClientHandshake<MaybeTlsStream<TcpStream>>;

fn address(server: &str, path: &str) -> String {
    let scheme = if is_here(server) { "ws" } else { "wss" };
    format!("{scheme}://{server}/v1/{path}")
}

fn call(server: &str, request: HttpRequest) -> io::Result<Handshake> {
    let stream = dial(server)?;
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let connector = if is_here(server) { Connector::Plain } else { connector()? };
    Ok(client_tls_with_config(request, stream, None, Some(connector)))
}

/// Como se apresentar em uma sala.
#[derive(Clone, Copy)]
enum As<'a> {
    Guest,
    /// Prova de dono e geração.
    Host(&'a str, u64),
    /// Com um recado que pode ficar à espera. O mesmo nome troca o anterior.
    Writer(&'a str),
}

/// O que o servidor disse neste cabeçalho, com qualquer dos nomes.
fn header<'a>(all: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut names = brand::ALL.iter().map(|brand| format!("{}{name}", brand.header));
    names.find_map(|name| all.get(name)?.to_str().ok())
}

/// Vai sempre com o primeiro nome: é o que todos os servidores entendem.
fn connect(server: &str, room: &str, who: As<'_>) -> io::Result<Socket> {
    let address = address(server, &format!("room/{room}"));
    let mut request = address.into_client_request().map_err(failed)?;
    let headers = request.headers_mut();
    match who {
        As::Guest => {}
        As::Host(owner, epoch) => {
            headers.insert("X-Bando-Owner", owner.parse().map_err(failed)?);
            headers.insert("X-Bando-Epoch", epoch.into());
        }
        As::Writer(name) => {
            headers.insert("X-Bando-Letter", name.parse().map_err(failed)?);
        }
    }
    match call(server, request)? {
        Ok((socket, _)) => {
            tcp(&socket).set_read_timeout(Some(TURN))?;
            Ok(socket)
        }
        Err(tungstenite::HandshakeError::Failure(tungstenite::Error::Http(answer))) => {
            Err(match answer.status().as_u16() {
                // Outros sites também respondem 404. O nosso se identifica.
                404 if header(answer.headers(), "").is_some() => ErrorKind::NotFound,
                409 => ErrorKind::AlreadyExists,
                _ => ErrorKind::ConnectionRefused,
            }
            .into())
        }
        Err(error) => Err(failed(error)),
    }
}

fn tcp(socket: &Socket) -> &TcpStream {
    match socket.get_ref() {
        MaybeTlsStream::Rustls(stream) => &stream.sock,
        MaybeTlsStream::Plain(stream) => stream,
        // As outras variantes não são compiladas neste programa.
        _ => unreachable!("conexão de um tipo que nunca é aberto"),
    }
}

/// `Ok(None)` quando ainda não chegou nada.
fn read(socket: &mut Socket) -> tungstenite::Result<Option<Message>> {
    match socket.read() {
        Ok(message) => Ok(Some(message)),
        Err(tungstenite::Error::Io(error))
            if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// Caminho de volta até quem bateu pelo ponto de encontro.
pub struct Line {
    guest: u32,
    mark: Mark,
    outgoing: Sender<Outgoing>,
    gone: Arc<AtomicBool>,
}

struct Outgoing {
    guest: u32,
    mark: Mark,
    content: Vec<u8>,
}

impl Line {
    pub fn write(&self, response: &Response) -> io::Result<()> {
        let mut content = Vec::new();
        response.write(&mut content)?;
        let outgoing = Outgoing { guest: self.guest, mark: self.mark, content };
        self.outgoing.send(outgoing).map_err(|_| ErrorKind::BrokenPipe.into())
    }

    pub fn is_gone(&self) -> bool {
        self.gone.load(Ordering::Relaxed)
    }
}

/// Sala aberta no ponto de encontro, para uma senha. Descartar a fecha.
pub struct Meeting {
    pub secret: String,
    closed: Arc<AtomicBool>,
}

impl Drop for Meeting {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
    }
}

impl Meeting {
    /// Recebe com `secret`. Quem conhece `pass`, a senha de quem já entrou, pode assumir a sala
    /// em uma geração igual ou mais nova. `shared` é a porta de quem volta com ela. `place` é o
    /// lugar do servidor na lista.
    pub fn open(
        (place, server): (usize, String),
        secret: String,
        pass: &str,
        shared: bool,
        epoch: u64,
        commands: Sender<Command>,
    ) -> Option<Self> {
        let seal = Seal::new(&secret)?;
        // Só com o convite ninguém se passa pelo anfitrião. As duas provas são diferentes, para o
        // servidor não ligar uma porta à outra.
        let proof = if shared { pass.to_owned() } else { format!("{pass}{secret}") };
        let owner = Seal::new(&proof)?.owner()?;
        let closed = Arc::new(AtomicBool::new(false));
        let attendant =
            Attendant { place, server, room: seal.room()?, owner, epoch, seal, commands, shared };
        let is_closed = closed.clone();
        thread::spawn(move || attendant.run(&is_closed));
        Some(Self { secret, closed })
    }
}

struct Attendant {
    place: usize,
    server: String,
    room: String,
    owner: String,
    epoch: u64,
    seal: Seal,
    commands: Sender<Command>,
    shared: bool,
}

impl Attendant {
    fn run(&self, closed: &AtomicBool) {
        let mut failures = 0;
        while !closed.load(Ordering::Relaxed) {
            let mut trouble = Status::Down;
            match connect(&self.server, &self.room, As::Host(&self.owner, self.epoch)) {
                Ok(mut socket) => {
                    failures = 0;
                    self.report(Status::Online);
                    let replaced = self.attend(&mut socket, closed);
                    let _ = socket.close(None);
                    let _ = socket.flush();
                    if replaced {
                        return self.report(Status::Taken);
                    }
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => trouble = Status::Taken,
                Err(_) => {}
            }
            if closed.load(Ordering::Relaxed) {
                return;
            }
            self.report(trouble);
            let wait = Duration::from_secs(RETRY[failures.min(RETRY.len() - 1)]);
            failures += 1;
            let until = Instant::now() + wait;
            while Instant::now() < until && !closed.load(Ordering::Relaxed) {
                thread::sleep(TURN);
            }
        }
    }

    /// Só a porta do convite interessa à tela.
    fn report(&self, status: Status) {
        if !self.shared {
            let _ = self.commands.send(Command::Meeting(self.place, status));
        }
    }

    /// Atende até a conexão cair. Devolve se outro anfitrião assumiu.
    fn attend(&self, socket: &mut Socket, closed: &AtomicBool) -> bool {
        let (outgoing, to_send) = channel::<Outgoing>();
        let mut guests: HashMap<u32, Arc<AtomicBool>> = HashMap::new();
        let (mut heard, mut pinged) = (Instant::now(), Instant::now());
        while !closed.load(Ordering::Relaxed) {
            if self.deliver(socket, &to_send).is_err() {
                break;
            }
            if pinged.elapsed() > PING_EVERY {
                pinged = Instant::now();
                if socket.send(Message::text("ping")).is_err() {
                    break;
                }
            }
            match read(socket) {
                Ok(Some(Message::Binary(data))) => {
                    heard = Instant::now();
                    self.receive(&data, &mut guests, &outgoing);
                }
                Ok(Some(Message::Close(frame))) => {
                    return frame.is_some_and(|frame| frame.code == CloseCode::from(REPLACED));
                }
                Ok(Some(_)) => heard = Instant::now(),
                Ok(None) if heard.elapsed() < SILENCE_LIMIT => {}
                Ok(None) | Err(_) => break,
            }
        }
        for gone in guests.values() {
            gone.store(true, Ordering::Relaxed);
        }
        false
    }

    fn deliver(
        &self,
        socket: &mut Socket,
        to_send: &Receiver<Outgoing>,
    ) -> tungstenite::Result<()> {
        for Outgoing { guest, mark, content } in to_send.try_iter() {
            if let Some((sealed, _)) = self.seal.close(&content, Some(mark)) {
                let labelled = [&guest.to_be_bytes()[..], &sealed].concat();
                socket.send(Message::binary(labelled))?;
            }
        }
        Ok(())
    }

    fn receive(
        &self,
        data: &[u8],
        guests: &mut HashMap<u32, Arc<AtomicBool>>,
        outgoing: &Sender<Outgoing>,
    ) {
        let Some((guest, sealed)) = data.split_first_chunk::<4>() else { return };
        let guest = u32::from_be_bytes(*guest);
        if sealed.is_empty() {
            if let Some(gone) = guests.remove(&guest) {
                gone.store(true, Ordering::Relaxed);
            }
            return;
        }
        // O que não foi lacrado com a senha some sem resposta.
        let Some((content, mark)) = self.seal.open(sealed, None) else { return };
        let gone = Arc::new(AtomicBool::new(false));
        let line = Line { guest, mark, outgoing: outgoing.clone(), gone: gone.clone() };
        match Request::read(&mut content.as_slice()) {
            Ok(Some(request)) => {
                guests.insert(guest, gone);
                let _ = self.commands.send(Command::Knock(Box::new(Knock::new(request, line))));
            }
            Ok(None) => {
                let _ = line.write(&Response::Refused(Refusal::Version));
            }
            Err(_) => {}
        }
    }
}

/// Liga para todos de uma vez e fica com o primeiro em que a sala está aberta. Só um recebe o
/// pedido: dois fariam a pessoa entrar em dobro.
fn reach(servers: &[String], room: &str) -> io::Result<(String, Socket)> {
    let (sender, answers) = channel();
    for server in servers {
        let (server, room, sender) = (server.clone(), room.to_owned(), sender.clone());
        thread::spawn(move || {
            let _ = sender.send(connect(&server, &room, As::Guest).map(|socket| (server, socket)));
        });
    }
    drop(sender);
    let mut failure = io::Error::from(ErrorKind::ConnectionRefused);
    for answer in answers {
        match answer {
            Ok(found) => return Ok(found),
            // Um servidor que diz que não há sala vale mais que um que não respondeu.
            Err(error) if failure.kind() != ErrorKind::NotFound => failure = error,
            Err(_) => {}
        }
    }
    Err(failure)
}

/// Apresenta o pedido pelos pontos de encontro. Nunca devolve [`Response::Wait`]: `waiting` avisa que o anfitrião está decidindo.
///
/// Um que acha que a sala está aberta pode estar atrasado. Sem resposta ali, vale perguntar aos
/// outros antes de desistir.
pub fn knock(
    servers: &[String],
    secret: &str,
    request: &Request,
    waiting: impl Fn(),
) -> io::Result<Response> {
    let mut servers = servers.to_vec();
    let mut failure = None;
    loop {
        let mut used = None;
        let error = match knock_once(&servers, secret, request, &waiting, &mut used) {
            Err(error) if error.kind() != ErrorKind::ConnectionAborted => error,
            answer => return answer,
        };
        // A primeira resposta de quem achou a sala é a que explica melhor.
        let error = failure.take().unwrap_or(error);
        let Some(used) = used else { return Err(error) };
        servers.retain(|server| *server != used);
        if servers.is_empty() {
            return Err(error);
        }
        failure = Some(error);
    }
}

fn knock_once(
    servers: &[String],
    secret: &str,
    request: &Request,
    waiting: &impl Fn(),
    used: &mut Option<String>,
) -> io::Result<Response> {
    let seal = Seal::new(secret).ok_or(ErrorKind::InvalidInput)?;
    let room = seal.room().ok_or(ErrorKind::InvalidInput)?;
    let mut content = Vec::new();
    request.write(&mut content)?;
    let (sealed, mark) = seal.close(&content, None).ok_or(ErrorKind::InvalidInput)?;
    let (server, mut socket) = reach(servers, &room).map_err(|error| match error.kind() {
        // Só quem está na sala pode demorar. O servidor sem resposta é outra coisa.
        ErrorKind::TimedOut => ErrorKind::ConnectionRefused.into(),
        _ => error,
    })?;
    *used = Some(server);
    let mut is_waiting = false;
    socket.send(Message::binary(sealed)).map_err(failed)?;
    let mut limit = Instant::now() + 2 * TIMEOUT;
    while Instant::now() < limit {
        let sealed = match read(&mut socket).map_err(failed)? {
            Some(Message::Binary(sealed)) => sealed,
            // O anfitrião fechou a sala bem agora.
            Some(Message::Close(Some(frame))) if u16::from(frame.code) == HOST_GONE => {
                return Err(ErrorKind::NotFound.into());
            }
            Some(Message::Close(_)) => return Err(ErrorKind::ConnectionReset.into()),
            _ => continue,
        };
        let (content, _) = seal.open(&sealed, Some(mark)).ok_or(ErrorKind::InvalidData)?;
        let answer = match Response::read(&mut content.as_slice())? {
            Response::Wait => {
                waiting();
                is_waiting = true;
                limit = Instant::now() + DECISION + TIMEOUT;
                continue;
            }
            answer => answer,
        };
        let _ = socket.close(None);
        let _ = socket.flush();
        return Ok(answer);
    }
    // Quem pediu para esperar existe, só não decidiu.
    Err(if is_waiting { ErrorKind::ConnectionAborted } else { ErrorKind::TimedOut }.into())
}

/// Deixa o pedido à espera de quem está fora, em todos os servidores: o primeiro em que a pessoa
/// aparecer o entrega. `name` é de quem manda, e um recado novo troca o anterior. Sem `request`,
/// apaga o que estava lá. Devolve se algum servidor aceitou.
pub fn leave(servers: &[String], secret: &str, name: &str, request: Option<&Request>) -> bool {
    let sealed = || {
        let seal = Seal::new(secret)?;
        let mut content = Vec::new();
        let sealed = match request {
            Some(request) => {
                request.write(&mut content).ok()?;
                seal.close(&content, None)?.0
            }
            None => content,
        };
        Some((seal.room()?, sealed))
    };
    let Some((room, sealed)) = sealed() else { return false };
    let leave_at = |server: &String| -> io::Result<bool> {
        let mut socket = connect(server, &room, As::Writer(name))?;
        socket.send(Message::binary(sealed.clone())).map_err(failed)?;
        let limit = Instant::now() + 2 * TIMEOUT;
        while Instant::now() < limit {
            match read(&mut socket).map_err(failed)? {
                // A pessoa acabou de abrir o programa, e respondeu ela mesma.
                Some(Message::Binary(_)) => {
                    let _ = socket.close(None);
                    let _ = socket.flush();
                    return Ok(true);
                }
                Some(Message::Close(frame)) => {
                    return Ok(frame.is_some_and(|frame| u16::from(frame.code) == LEFT));
                }
                _ => {}
            }
        }
        Ok(false)
    };
    // Um que não conhece recados, ou está fora do ar, só não conta.
    servers.iter().filter(|server| leave_at(server).unwrap_or(false)).count() > 0
}

/// Se há alguém na sala desta senha. Só olha: ninguém lá fica sabendo. `None` sem resposta.
pub fn is_open(servers: &[String], secret: &str) -> Option<bool> {
    let room = Seal::new(secret)?.room()?;
    // O anfitrião atende em todos: basta o primeiro que responder.
    servers.iter().find_map(|server| match connect(server, &room, As::Guest) {
        Ok(mut socket) => {
            let _ = socket.close(None);
            let _ = socket.flush();
            Some(true)
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Some(false),
        Err(_) => None,
    })
}

/// Quantos programas estão abertos agora. Só uma ligação, sem dizer de quem é. Descartar a encerra.
#[derive(Debug)]
pub struct Online {
    count: Arc<AtomicU32>,
    closed: Arc<AtomicBool>,
}

impl Drop for Online {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
    }
}

impl Online {
    /// Sem pressa de voltar: é só um número.
    const RETRY: [u64; 4] = [5, 30, 120, 300];

    pub fn open(server: String) -> Self {
        let (count, closed) = (Arc::<AtomicU32>::default(), Arc::<AtomicBool>::default());
        let (shown, is_closed) = (count.clone(), closed.clone());
        thread::spawn(move || {
            let mut failures = 0;
            while !is_closed.load(Ordering::Relaxed) {
                let start = Instant::now();
                let _ = Self::follow(&server, &shown, &is_closed);
                // Um servidor que aceita e logo desliga não é chamado sem parar.
                if start.elapsed() > SILENCE_LIMIT {
                    failures = 0;
                }
                shown.store(0, Ordering::Relaxed);
                let wait = Self::RETRY[failures.min(Self::RETRY.len() - 1)];
                failures += 1;
                let until = Instant::now() + Duration::from_secs(wait);
                while Instant::now() < until && !is_closed.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_millis(250));
                }
            }
        });
        Self { count, closed }
    }

    /// Comigo. `None` enquanto não se sabe.
    pub fn count(&self) -> Option<u32> {
        Some(self.count.load(Ordering::Relaxed)).filter(|count| *count > 0)
    }

    fn follow(server: &str, count: &AtomicU32, closed: &AtomicBool) -> io::Result<()> {
        let request = address(server, "online").into_client_request().map_err(failed)?;
        let (mut socket, _) = call(server, request)?.map_err(failed)?;
        tcp(&socket).set_read_timeout(Some(Duration::from_millis(500)))?;
        let (mut heard, mut pinged) = (Instant::now(), Instant::now());
        while !closed.load(Ordering::Relaxed) && heard.elapsed() < SILENCE_LIMIT {
            if pinged.elapsed() > PING_EVERY {
                pinged = Instant::now();
                if socket.send(Message::text("ping")).is_err() {
                    return Ok(());
                }
            }
            match read(&mut socket) {
                Ok(Some(Message::Text(text))) => {
                    heard = Instant::now();
                    if let Ok(total) = text.as_str().parse() {
                        count.store(total, Ordering::Relaxed);
                    }
                }
                Ok(Some(Message::Close(_))) | Err(_) => return Ok(()),
                Ok(_) => {}
            }
        }
        let _ = socket.close(None);
        let _ = socket.flush();
        Ok(())
    }
}

/// A hora e a assinatura deste resumo, nos cabeçalhos de uma recusa. `None` se o servidor não carimba.
pub fn stamp(server: &str, hash: &str) -> Option<(u64, String)> {
    let request = address(server, &format!("stamp/{hash}")).into_client_request().ok()?;
    let Err(tungstenite::HandshakeError::Failure(tungstenite::Error::Http(answer))) =
        call(server, request).ok()?
    else {
        return None;
    };
    let header = |name| header(answer.headers(), name);
    Some((header("-Time")?.parse().ok()?, header("-Signature")?.to_owned()))
}

/// Confere se o servidor existe e é um ponto de encontro. Demora até alguns segundos.
pub fn check(server: &str) -> bool {
    let server = server.to_owned();
    let (sender, answer) = channel();
    thread::spawn(move || {
        // Uma sala que ninguém criou: o servidor certo responde que ela não existe.
        let empty = Seal::new(&random_owner().unwrap_or_default()).and_then(|seal| seal.room());
        let answer = empty.map(|room| connect(&server, &room, As::Guest));
        let is_right = answer
            .is_some_and(|answer| answer.is_err_and(|error| error.kind() == ErrorKind::NotFound));
        let _ = sender.send(is_right);
    });
    answer.recv_timeout(3 * TIMEOUT).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "liga para um site da internet"]
    fn encrypted_connection_reaches_the_internet() {
        // Não é um ponto de encontro, mas responder já prova a conexão cifrada.
        let error = connect("developers.cloudflare.com", &"a".repeat(64), As::Guest).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::ConnectionRefused, "{error}");
        let wrong = connect("wrong.host.badssl.com", &"a".repeat(64), As::Guest).unwrap_err();
        assert_eq!(wrong.kind(), ErrorKind::Other, "certificado errado aceito");
    }
}
