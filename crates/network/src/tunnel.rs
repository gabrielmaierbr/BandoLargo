//! Um servidor de grupo no computador de alguém, sem mexer no roteador.
//!
//! De um lado, [`Gate`] atende pelo código do servidor nos pontos de encontro, como uma pessoa
//! atende pelo ID. Do outro, [`Tunnel`] abre uma porta só deste computador. O que entra por ela sai
//! no servidor, por uma conexão direta entre os dois. Cada ligação do programa vira uma corrente
//! dentro dela, e continua com a própria cifra, do programa ao servidor.
//!
//! Quem bate prova a chave que tem. Só depois de aceita pelo servidor a pessoa recebe uma resposta
//! com o endereço de quem hospeda.

use std::collections::HashMap;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, TryRecvError, channel, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bandolargo_protocol::{
    Block, Control, Keeping, Member, PeerId, PublicKey, Refusal, Reply, Request, Response,
    number_of,
};

use crate::entrance::Knock;
use crate::identity::{code, is_proven};
use crate::meeting::{self, Meeting, Status};
use crate::node::{Command, proven_key};
use crate::peer::{Notice, Peer};
use crate::room::{LateSink, newest_epoch};
use crate::snapshot::Path;
use crate::sockets::{Sockets, main_ip};
use crate::{Identity, Network, Result};

/// Pedaço que cabe em uma mensagem do canal.
const PIECE: usize = 16 * 1024;
/// O que pode estar a caminho em cada corrente, sem confirmação de que foi entregue.
const WINDOW: u64 = 1024 * 1024;
const CONFIRM_EVERY: u64 = 128 * 1024;
/// Pedaços lidos do programa, à espera de sair.
const READY: usize = 8;
/// Correntes de uma pessoa. O programa usa uma para conversar, e uma por arquivo.
const MOST_FLOWS: usize = 24;
const MOST_GUESTS: usize = 64;
/// Ligações de uma mesma pessoa: o programa dela e a anterior, que ainda não percebeu que caiu.
const MOST_EACH: usize = 3;

const TICK: Duration = Duration::from_millis(500);
const PUMP: Duration = Duration::from_millis(2);
const PING_WHILE_SENDING: Duration = Duration::from_millis(100);
/// Outra cópia atende pelo mesmo código. Tempo até tentar de novo.
const REOPEN: Duration = Duration::from_secs(60);
/// De quanto em quanto tempo olhar se este computador mudou de rede.
const LOOK: Duration = Duration::from_secs(10);
/// Tempo para o servidor provar que é ele, depois de ligado.
const PROOF_LIMIT: Duration = Duration::from_secs(10);
const RETRY: [u64; 5] = [2, 5, 10, 30, 60];
/// Quem espera ser aceito pergunta de novo neste intervalo.
const ASK_AGAIN: Duration = Duration::from_secs(15);

/// O que um pedaço é, nos dois primeiros bits do número da corrente.
const KIND: u32 = 3 << 30;
const DATA: u32 = 0;
/// Já foi entregue até aqui.
const HEARD: u32 = 1 << 30;
/// Deste lado não vem mais nada.
const END: u32 = 2 << 30;
/// Acabou para os dois.
const BROKEN: u32 = 3 << 30;

/// Uma ligação do programa com o servidor, dentro da conexão.
struct Flow {
    /// `None` depois que o outro lado acabou.
    out: Option<Sender<Vec<u8>>>,
    ready: Receiver<Vec<u8>>,
    /// Lido, e que ainda não coube.
    held: Option<Vec<u8>>,
    /// Quanto já foi entregue ao programa daqui.
    delivered: Receiver<u64>,
    socket: TcpStream,
    sent: u64,
    heard: u64,
    received: u64,
    consumed: u64,
    confirmed: u64,
    said_end: bool,
    heard_end: bool,
    is_broken: bool,
}

impl Drop for Flow {
    fn drop(&mut self) {
        // Solta também as threads que leem e escrevem.
        if self.is_broken || !self.said_end {
            let _ = self.socket.shutdown(Shutdown::Both);
        }
    }
}

impl Flow {
    fn open(socket: TcpStream, wake: &Sender<Command>) -> io::Result<Self> {
        socket.set_nodelay(true)?;
        let (out, arriving) = channel::<Vec<u8>>();
        let (ready_in, ready) = sync_channel::<Vec<u8>>(READY);
        let (delivered_in, delivered) = channel();
        let (reader, writer) = (socket.try_clone()?, socket.try_clone()?);
        let (one, other) = (wake.clone(), wake.clone());
        thread::spawn(move || read(reader, &ready_in, &one));
        thread::spawn(move || write(writer, &arriving, &delivered_in, &other));
        Ok(Self {
            out: Some(out),
            ready,
            held: None,
            delivered,
            socket,
            sent: 0,
            heard: 0,
            received: 0,
            consumed: 0,
            confirmed: 0,
            said_end: false,
            heard_end: false,
            is_broken: false,
        })
    }

    const fn is_over(&self) -> bool {
        self.is_broken || (self.said_end && self.heard_end && self.consumed == self.received)
    }

    /// Manda o que couber. Devolve se mandou algo.
    fn pump(&mut self, id: u32, peer: &mut Peer, now: Instant) -> bool {
        self.confirm(id, peer);
        if self.said_end || self.is_broken || self.sent - self.heard + PIECE as u64 > WINDOW {
            return false;
        }
        if self.held.is_none() {
            match self.ready.try_recv() {
                Ok(data) => self.held = Some(data),
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => {
                    self.said_end = peer.send_block(&Block::encode(id | END, self.sent, &[]));
                    return false;
                }
            }
        }
        if !peer.has_room(now) {
            return false;
        }
        let Some(data) = self.held.take() else { return false };
        if peer.send_block(&Block::encode(id | DATA, self.sent, &data)) {
            self.sent += data.len() as u64;
            return true;
        }
        self.held = Some(data);
        false
    }

    /// Conta ao outro lado o que o programa daqui já leu, para ele mandar mais.
    fn confirm(&mut self, id: u32, peer: &mut Peer) {
        loop {
            match self.delivered.try_recv() {
                Ok(len) => self.consumed += len,
                Err(TryRecvError::Empty) => break,
                // Quem escreve parou antes da hora: o programa daqui desligou.
                Err(TryRecvError::Disconnected) if self.consumed < self.received => {
                    self.is_broken = true;
                    let _ = peer.send_block(&Block::encode(id | BROKEN, 0, &[]));
                    return;
                }
                Err(TryRecvError::Disconnected) => break,
            }
        }
        if self.consumed - self.confirmed >= CONFIRM_EVERY
            && peer.send_block(&Block::encode(id | HEARD, self.consumed, &[]))
        {
            self.confirmed = self.consumed;
        }
    }

    fn is_waiting(&self) -> bool {
        self.held.is_some()
    }

    /// Falso quando o outro lado não segue as regras.
    fn hear(&mut self, kind: u32, block: Block) -> bool {
        match kind {
            DATA => {
                let len = block.data.len() as u64;
                self.received += len;
                if self.heard_end || self.received - self.confirmed > 2 * WINDOW {
                    return false;
                }
                if let Some(out) = &self.out {
                    let _ = out.send(block.data);
                }
            }
            HEARD => {
                if block.offset > self.sent {
                    return false;
                }
                self.heard = self.heard.max(block.offset);
            }
            // Sem mais nada a escrever, a thread termina e fecha a metade dela.
            END => (self.out, self.heard_end) = (None, true),
            _ => self.is_broken = true,
        }
        true
    }
}

fn read(mut socket: TcpStream, ready: &SyncSender<Vec<u8>>, wake: &Sender<Command>) {
    loop {
        let mut data = vec![0; PIECE];
        let len = match socket.read(&mut data) {
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Ok(len) if len > 0 => len,
            _ => break,
        };
        data.truncate(len);
        // Com a fila cheia, espera: é o que segura quem manda depressa demais.
        if ready.send(data).is_err() || wake.send(Command::Nothing).is_err() {
            return;
        }
    }
    let _ = wake.send(Command::Nothing);
}

fn write(
    mut socket: TcpStream,
    arriving: &Receiver<Vec<u8>>,
    delivered: &Sender<u64>,
    wake: &Sender<Command>,
) {
    for data in arriving {
        if socket.write_all(&data).is_err() {
            let _ = wake.send(Command::Nothing);
            return;
        }
        let _ = delivered.send(data.len() as u64);
        let _ = wake.send(Command::Nothing);
    }
    let _ = socket.shutdown(Shutdown::Write);
}

/// Uma porta só deste computador, por onde a voz de um canal vai e vem solta, sem corrente.
struct Side {
    socket: UdpSocket,
    /// Com quem ela fala: o servidor, ou o programa daqui.
    other: Option<SocketAddr>,
    closed: Arc<AtomicBool>,
}

impl Drop for Side {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
    }
}

impl Side {
    /// O que chega vira [`Command::Loose`], com este número.
    fn open(
        socket: UdpSocket,
        other: Option<SocketAddr>,
        (number, wake): (u32, &Sender<Command>),
    ) -> io::Result<Self> {
        let (reader, wake) = (socket.try_clone()?, wake.clone());
        reader.set_read_timeout(Some(Duration::from_millis(300)))?;
        let closed = Arc::<AtomicBool>::default();
        let is_closed = closed.clone();
        thread::spawn(move || {
            let mut buffer = [0; 2048];
            while !is_closed.load(Ordering::Relaxed) {
                // Um erro é a pausa para ver se acabou, ou o aviso de que ninguém estava lá.
                let Ok((len, from)) = reader.recv_from(&mut buffer) else { continue };
                let data = buffer[..len].to_vec();
                if wake.send(Command::Loose { number, from, data }).is_err() {
                    return;
                }
            }
        });
        Ok(Self { socket, other, closed })
    }

    fn send(&self, data: &[u8]) {
        if let Some(other) = self.other {
            let _ = self.socket.send_to(data, other);
        }
    }
}

/// Uma conexão direta e as correntes dentro dela.
struct Pipe {
    peer: Peer,
    side: Option<Side>,
    number: u32,
    flows: HashMap<u32, Flow>,
    /// De quem é, do lado do servidor.
    key: Option<PublicKey>,
}

/// O que aconteceu com uma conexão nesta volta.
#[derive(Default)]
struct Turn {
    is_connected: bool,
    is_over: bool,
    identity: Option<(PublicKey, Vec<u8>)>,
    /// Quando precisa ser chamada de novo.
    wake: Option<Instant>,
}

impl Pipe {
    fn new(peer: Peer, key: Option<PublicKey>) -> Self {
        Self { peer, side: None, number: 0, flows: HashMap::new(), key }
    }

    /// `server` é onde começam as correntes que o outro lado abre. Sem ele, só daqui se abre.
    fn turn(
        &mut self,
        sockets: &mut Sockets,
        now: Instant,
        (server, wake): (Option<SocketAddr>, &Sender<Command>),
    ) -> Turn {
        let mut turn = Turn::default();
        let mut notices = Vec::new();
        let mut next = self.peer.poll(sockets, now, &mut notices);
        for notice in notices {
            match notice {
                Notice::Connected => {
                    self.peer.open_files();
                    if server.is_some() {
                        self.peer.open_packets();
                    }
                    turn.is_connected = true;
                }
                Notice::Said(Control::Identity { key, proof }) => {
                    turn.identity = Some((key, proof));
                }
                Notice::Said(Control::Bye) | Notice::Gone => turn.is_over = true,
                Notice::Block(block) => {
                    let followed = self.receive(block, server, wake);
                    turn.is_over |= !followed;
                }
                Notice::Packet(data) => self.loose(&data, server, wake),
                Notice::Said(_) | Notice::KeyframeWanted(_) => {}
            }
        }
        if self.pump(now) {
            next = next.min(now + PUMP);
        }
        turn.wake = Some(next);
        turn
    }

    /// Entrega um pacote solto. Do lado do servidor, a porta se abre no primeiro.
    fn loose(&mut self, data: &[u8], server: Option<SocketAddr>, wake: &Sender<Command>) {
        if let (None, Some(_)) = (&self.side, server) {
            let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0));
            let open = |socket| Side::open(socket, server, (self.number, wake));
            self.side = socket.and_then(open).ok();
        }
        if let Some(side) = &self.side {
            side.send(data);
        }
    }

    /// O contrário: chegou à porta daqui.
    fn heard(&mut self, from: SocketAddr, data: &[u8]) {
        let Some(side) = &mut self.side else { return };
        // Só do próprio computador. O programa troca de porta a cada canal em que entra.
        if from.ip().is_loopback() {
            side.other = Some(from);
            self.peer.send_packet(data);
        }
    }

    /// Manda um pedaço de cada corrente por vez. Devolve se ainda há o que mandar.
    fn pump(&mut self, now: Instant) -> bool {
        let mut is_moving = true;
        let mut has_moved = false;
        while std::mem::take(&mut is_moving) {
            for (id, flow) in &mut self.flows {
                is_moving |= flow.pump(*id, &mut self.peer, now);
            }
            has_moved |= is_moving;
        }
        self.flows.retain(|_, flow| !flow.is_over());
        let is_busy = has_moved || self.flows.values().any(Flow::is_waiting);
        if is_busy {
            self.peer.ping_every(PING_WHILE_SENDING);
        }
        is_busy
    }

    fn receive(
        &mut self,
        block: Block,
        server: Option<SocketAddr>,
        wake: &Sender<Command>,
    ) -> bool {
        let (kind, id) = (block.number & KIND, block.number & !KIND);
        if let Some(flow) = self.flows.get_mut(&id) {
            return flow.hear(kind, block);
        }
        // O resto de uma que já acabou não interessa a ninguém.
        if kind != DATA || block.offset != 0 {
            return true;
        }
        let flow = server.filter(|_| self.flows.len() < MOST_FLOWS).and_then(|server| {
            let socket = TcpStream::connect_timeout(&server, Duration::from_secs(2)).ok()?;
            Flow::open(socket, wake).ok()
        });
        let Some(mut flow) = flow else {
            let _ = self.peer.send_block(&Block::encode(id | BROKEN, 0, &[]));
            return true;
        };
        let followed = flow.hear(kind, block);
        self.flows.insert(id, flow);
        followed
    }
}

/// Entrega um datagrama a quem ele pertence.
fn deliver<'a>(
    sockets: &mut Sockets,
    peers: impl Iterator<Item = &'a mut Peer>,
    (from, to): (SocketAddr, SocketAddr),
    data: &[u8],
) {
    if sockets.takes(from, to, data) || number_of(from).is_some() {
        return;
    }
    let path = if sockets.is_near(from.ip()) { Path::Local } else { Path::Internet };
    let now = Instant::now();
    let _ = { peers }.any(|peer| peer.receive((from, to), path, data, now));
}

fn nobody() -> Member {
    Member { id: PeerId(0), name: String::new(), addresses: Vec::new() }
}

/// O que o servidor diz de quem bate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    In,
    /// Falta a administração aceitar.
    Waiting,
    Refused,
}

type Judge = Box<dyn FnMut(PublicKey, &str) -> Admission + Send>;

/// A porta do servidor que está neste computador. Descartar a fecha, e desliga quem está nela.
#[derive(Debug)]
pub struct Gate {
    closed: Arc<AtomicBool>,
    is_open: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Gate {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Gate {
    /// Atende pela chave em `network.identity`, que é a do servidor, e leva a `server`. `judge`
    /// recebe a chave provada e o nome de quem bate.
    pub fn open(
        network: Network,
        server: SocketAddr,
        judge: impl FnMut(PublicKey, &str) -> Admission + Send + 'static,
    ) -> Option<Self> {
        let me = network.identity.clone()?;
        let (closed, is_open) = (Arc::<AtomicBool>::default(), Arc::<AtomicBool>::default());
        let mut keeper = Keeper {
            code: code(me.key()),
            me,
            network,
            server,
            judge: Box::new(judge),
            closed: closed.clone(),
            is_open: is_open.clone(),
        };
        let thread = thread::spawn(move || {
            while !keeper.is_closed() {
                if keeper.attend().is_err() {
                    keeper.rest(Duration::from_secs(5));
                }
            }
        });
        Some(Self { closed, is_open, thread: Some(thread) })
    }

    /// Algum ponto de encontro leva a ela.
    pub fn is_open(&self) -> bool {
        self.is_open.load(Ordering::Relaxed)
    }
}

struct Keeper {
    me: Arc<Identity>,
    code: String,
    network: Network,
    server: SocketAddr,
    judge: Judge,
    closed: Arc<AtomicBool>,
    is_open: Arc<AtomicBool>,
}

impl Keeper {
    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
    }

    fn rest(&self, time: Duration) {
        let until = Instant::now() + time;
        while Instant::now() < until && !self.is_closed() {
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn meet(&self, commands: &Sender<Command>) -> Vec<Meeting> {
        let (pass, epoch) = (self.me.door_pass(), newest_epoch());
        let servers = self.network.meeting.iter().cloned().enumerate();
        let open = |server| {
            Meeting::open(server, self.code.clone(), &pass, false, epoch, commands.clone())
        };
        servers.filter_map(open).collect()
    }

    /// Atende até fechar, ou até o computador mudar de rede.
    fn attend(&mut self) -> Result<()> {
        let (commands, received) = channel();
        let home = main_ip().ok();
        let mut sockets = Sockets::open(&self.network)?;
        sockets.explore(&self.network);
        sockets.listen(&commands)?;
        let mut meetings = self.meet(&commands);
        let mut status = vec![Status::Connecting; self.network.meeting.len()];
        let (mut guests, mut last) = (Vec::<Pipe>::new(), 0_u32);
        let (mut next_tick, mut next_look, mut reopen) = (Instant::now(), Instant::now(), None);
        while !self.is_closed() {
            let now = Instant::now();
            if now >= next_tick {
                next_tick = now + TICK;
                sockets.keep_open();
            }
            if now >= next_look {
                next_look = now + LOOK;
                // Sem rede nenhuma, espera ela voltar.
                if main_ip().is_ok_and(|ip| Some(ip) != home) {
                    break;
                }
            }
            if reopen.is_some_and(|at| at <= now) {
                reopen = None;
                meetings = self.meet(&commands);
            }
            let mut wake = next_tick;
            guests.retain_mut(|guest| {
                let turn = guest.turn(&mut sockets, now, (Some(self.server), &commands));
                if turn.is_connected
                    && let Some(proof) = self.me.prove(&guest.peer.prints)
                {
                    guest.peer.send(&Control::Identity { key: self.me.key(), proof });
                }
                wake = turn.wake.map_or(wake, |at| at.min(wake));
                if turn.is_over {
                    guest.peer.close(&mut sockets);
                }
                !turn.is_over
            });
            let wait = wake.saturating_duration_since(Instant::now());
            let first = received.recv_timeout(wait).ok();
            for command in first.into_iter().chain(received.try_iter().take(256)) {
                match command {
                    Command::Datagram { from, to, data } => {
                        let peers = guests.iter_mut().map(|guest| &mut guest.peer);
                        deliver(&mut sockets, peers, (from, to), &data);
                    }
                    Command::Loose { number, from, data } => {
                        // Daquela porta só fala o servidor.
                        let mut all = guests.iter_mut();
                        if from == self.server
                            && let Some(guest) = all.find(|guest| guest.number == number)
                        {
                            guest.heard(from, &data);
                        }
                    }
                    Command::Knock(knock) => {
                        last = last.wrapping_add(1);
                        self.receive((*knock, last), &sockets, &mut guests);
                    }
                    Command::Meeting(place, now_is) => {
                        if let Some(known) = status.get_mut(place) {
                            *known = now_is;
                        }
                        if now_is == Status::Taken {
                            reopen.get_or_insert_with(|| Instant::now() + REOPEN);
                        }
                        self.is_open.store(status.contains(&Status::Online), Ordering::Relaxed);
                    }
                    _ => {}
                }
            }
        }
        self.is_open.store(false, Ordering::Relaxed);
        drop(meetings);
        for guest in &mut guests {
            guest.peer.send(&Control::Bye);
            let _ = guest.peer.poll(&mut sockets, Instant::now(), &mut Vec::new());
            guest.peer.close(&mut sockets);
        }
        Ok(())
    }

    fn receive(
        &mut self,
        (knock, number): (Knock, u32),
        sockets: &Sockets,
        guests: &mut Vec<Pipe>,
    ) {
        let refuse = |knock: Knock, why| _ = knock.answer(Err(why));
        let request = &knock.request;
        // Um pedido de amizade para este código não tem quem o leia.
        let is_ours = request.approach.is_none() && request.secret == self.code;
        let Some(key) = proven_key(request).filter(|_| is_ours) else {
            return refuse(knock, Refusal::Denied);
        };
        match (self.judge)(key, &request.name) {
            Admission::In => {}
            // Sem o endereço daqui: ninguém desconhecido fica sabendo dele.
            Admission::Waiting => {
                let _ = knock.note();
                return;
            }
            Admission::Refused => return refuse(knock, Refusal::Denied),
        }
        while guests.iter().filter(|guest| guest.key == Some(key)).count() >= MOST_EACH {
            let oldest = guests.iter().position(|guest| guest.key == Some(key));
            oldest.map(|index| guests.remove(index));
        }
        if guests.len() >= MOST_GUESTS {
            return refuse(knock, Refusal::Full);
        }
        let Ok(id) = PeerId::random() else { return };
        let member = Member { id, ..nobody() };
        let answer = Peer::answer(member.clone(), Box::new(LateSink), sockets, &request.offer);
        let Ok((answer, peer)) = answer else { return };
        guests.push(Pipe { number, ..Pipe::new(peer, Some(key)) });
        let _ = knock.answer(Ok(Reply {
            room: String::new(),
            owner: None,
            keeping: Keeping::default(),
            host: member,
            you: id,
            epoch: 0,
            pass: String::new(),
            answer,
        }));
    }
}

/// Em que pé está o caminho até o servidor.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Way {
    #[default]
    Connecting,
    Open,
    /// Falta a administração aceitar.
    Waiting,
    Refused,
    /// O computador que hospeda está desligado, ou com o programa fechado.
    Absent,
    /// Ele respondeu, mas as duas redes não se ligam.
    NoPath,
    /// Os pontos de encontro não respondem, ou falta internet.
    Offline,
}

/// O caminho até um servidor que está no computador de alguém. Descartar o desfaz.
#[derive(Debug)]
pub struct Tunnel {
    /// A porta, só deste computador, que leva ao servidor.
    pub address: SocketAddr,
    way: Arc<Mutex<Way>>,
    closed: Arc<AtomicBool>,
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
        // Acorda quem espera nela, para a porta fechar.
        let _ = TcpStream::connect_timeout(&self.address, Duration::from_millis(200));
    }
}

impl Tunnel {
    /// Leva ao servidor deste código. `network.identity` é a de quem usa o programa.
    ///
    /// # Errors
    /// Quando o sistema não dá uma porta.
    pub fn open(code: String, name: String, network: Network) -> io::Result<Self> {
        let (listener, side) = twin_ports()?;
        let address = listener.local_addr()?;
        let (closed, way) = (Arc::<AtomicBool>::default(), Arc::<Mutex<Way>>::default());
        let (arrivals, arrived) = sync_channel(MOST_FLOWS);
        let is_closed = closed.clone();
        thread::spawn(move || {
            for socket in listener.incoming().flatten() {
                if is_closed.load(Ordering::Relaxed) {
                    return;
                }
                // Com muitas à espera, esta é desligada, e o programa tenta de novo.
                let _ = arrivals.try_send(socket);
            }
        });
        let digger =
            Digger { code, name, network, arrived, side, way: way.clone(), closed: closed.clone() };
        thread::spawn(move || digger.run());
        Ok(Self { address, way, closed })
    }

    pub fn way(&self) -> Way {
        *self.way.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A mesma porta para correntes e para pacotes soltos, como no servidor de verdade.
fn twin_ports() -> io::Result<(TcpListener, UdpSocket)> {
    let mut last = ErrorKind::AddrInUse.into();
    for _ in 0..16 {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        match UdpSocket::bind(listener.local_addr()?) {
            Ok(side) => return Ok((listener, side)),
            Err(error) => last = error,
        }
    }
    Err(last)
}

struct Digger {
    code: String,
    name: String,
    network: Network,
    arrived: Receiver<TcpStream>,
    /// A mesma porta, para os pacotes soltos.
    side: UdpSocket,
    way: Arc<Mutex<Way>>,
    closed: Arc<AtomicBool>,
}

impl Digger {
    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
    }

    fn set(&self, way: Way) {
        *self.way.lock().unwrap_or_else(PoisonError::into_inner) = way;
    }

    fn run(self) {
        let mut failures = 0;
        while !self.is_closed() {
            let (way, was_open) = self.cross();
            // Quem esperava uma porta que não abriu precisa saber já.
            self.arrived.try_iter().for_each(drop);
            self.set(way);
            failures = if was_open { 0 } else { failures + 1 };
            let wait = if way == Way::Waiting {
                ASK_AGAIN
            } else {
                Duration::from_secs(RETRY[failures.min(RETRY.len() - 1)])
            };
            let until = Instant::now() + wait;
            while Instant::now() < until && !self.is_closed() {
                thread::sleep(Duration::from_millis(50));
            }
        }
    }

    /// Bate, e leva as ligações até a conexão cair. Devolve por que acabou, e se chegou a abrir.
    fn cross(&self) -> (Way, bool) {
        let failed = (Way::Offline, false);
        let Some(me) = self.network.identity.clone() else { return failed };
        let Ok(mut sockets) = Sockets::open(&self.network) else { return failed };
        sockets.explore(&self.network);
        let Ok((offer, mut peer)) = Peer::offer(nobody(), Box::new(LateSink), &sockets) else {
            return failed;
        };
        let request = Request {
            secret: self.code.clone(),
            returning: None,
            name: self.name.clone(),
            addresses: Vec::new(),
            key: Some(me.key()),
            proof: me.knock(&self.code, &offer),
            offer,
            approach: None,
        };
        let reply = match meeting::knock(&self.network.meeting, &self.code, &request, || {}) {
            Ok(Response::Accepted(reply)) => reply,
            Ok(Response::Noted | Response::Wait) => return (Way::Waiting, false),
            Ok(Response::Refused(_)) => return (Way::Refused, false),
            Err(error) => {
                let is_absent = matches!(error.kind(), ErrorKind::NotFound | ErrorKind::TimedOut);
                return (if is_absent { Way::Absent } else { Way::Offline }, false);
            }
        };
        let (commands, received) = channel();
        if peer.accept(&reply.answer, &sockets.public()).is_err()
            || sockets.listen(&commands).is_err()
        {
            return (Way::NoPath, false);
        }
        self.carry(Pipe::new(peer, None), &mut sockets, (&commands, &received))
    }

    fn carry(
        &self,
        mut pipe: Pipe,
        sockets: &mut Sockets,
        (commands, received): (&Sender<Command>, &Receiver<Command>),
    ) -> (Way, bool) {
        let (mut is_open, mut last, mut next_tick) = (false, 0_u32, Instant::now());
        let side = self.side.try_clone();
        pipe.side = side.and_then(|side| Side::open(side, None, (0, commands))).ok();
        let mut connected = None;
        while !self.is_closed() {
            let now = Instant::now();
            if now >= next_tick {
                next_tick = now + TICK;
                sockets.keep_open();
            }
            let turn = pipe.turn(sockets, now, (None, commands));
            if turn.is_connected {
                connected = Some(now);
            }
            if let Some((key, proof)) = turn.identity {
                // Quem atende pelo código precisa ter a chave de onde ele saiu.
                if code(key) != self.code || !is_proven(key, &proof, &pipe.peer.prints) {
                    pipe.peer.close(sockets);
                    return (Way::Absent, false);
                }
                is_open = true;
                self.set(Way::Open);
            }
            let is_late = !is_open && connected.is_some_and(|at| now - at > PROOF_LIMIT);
            if turn.is_over || is_late {
                let way = if connected.is_some() { Way::Connecting } else { Way::NoPath };
                return (way, is_open);
            }
            if is_open {
                for socket in self.arrived.try_iter() {
                    if pipe.flows.len() < MOST_FLOWS
                        && let Ok(flow) = Flow::open(socket, commands)
                    {
                        last = (last + 1) & !KIND;
                        pipe.flows.insert(last, flow);
                    }
                }
            }
            // Uma ligação nova do programa não faz barulho: olha com frequência.
            let wake = turn.wake.map_or(next_tick, |at| at.min(next_tick));
            let wait = wake.saturating_duration_since(Instant::now());
            let first = received.recv_timeout(wait.min(Duration::from_millis(50))).ok();
            for command in first.into_iter().chain(received.try_iter().take(256)) {
                match command {
                    Command::Datagram { from, to, data } => {
                        deliver(sockets, std::iter::once(&mut pipe.peer), (from, to), &data);
                    }
                    Command::Loose { from, data, .. } if is_open => pipe.heard(from, &data),
                    _ => {}
                }
            }
        }
        pipe.peer.send(&Control::Bye);
        let _ = pipe.peer.poll(sockets, Instant::now(), &mut Vec::new());
        pipe.peer.close(sockets);
        (Way::Connecting, is_open)
    }
}
