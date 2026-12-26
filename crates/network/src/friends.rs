//! Amigos: quem se acha pelo ID, a qualquer hora em que os dois estejam com o programa aberto.
//!
//! Cada pessoa atende em uma porta própria nos pontos de encontro, com um número que sai do ID
//! dela. Ali só passam o pedido de amizade e o convite para se ligar. A conversa vai direto entre
//! os dois computadores, em uma [`Room`] só deles.
//!
//! Quem sabe o ID consegue bater, e até atender no lugar de quem está fora. Por isso o ID não
//! basta para nada: cada um assina quem é, e o que revela o endereço vai lacrado com um segredo
//! que só os dois sabem calcular.

use std::collections::HashMap;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use nekoyobu_protocol::{Approach, PublicKey, Refusal, Request, Response};

use crate::entrance::Knock;
use crate::identity::{code, is_mailbox_of};
use crate::meeting::{self, Meeting, Status};
use crate::node::Command;
use crate::room::newest_epoch;
use crate::seal::Seal;
use crate::{Identity, Linked, Look, Network, Room, Rosters, Standing};

/// Tempo entre as voltas, quando nada acontece.
const TICK: Duration = Duration::from_millis(500);
/// O servidor aceita sessenta ligações por minuto de cada endereço. Aqui vão menos, para sobrar
/// para as salas.
const BURST: f32 = 24.0;
const PER_SECOND: f32 = 0.5;
/// Consultas ao mesmo tempo.
const MOST_ASKING: usize = 4;
/// De quanto em quanto tempo procurar quem não respondeu. Quem chega avisa, então isto é só para
/// o caso de um aviso se perder. Cada olhada gasta a cota do ponto de encontro.
const LOOK_AGAIN: Duration = Duration::from_secs(2 * 60 * 60);
/// Um pedido que ainda não chegou à pessoa.
const ASK_AGAIN: Duration = Duration::from_secs(3 * 60);
/// Depois de quedas seguidas.
const AFTER_FALL: [u64; 5] = [3, 10, 60, 600, 1800];
/// Os dois podem ter aberto o programa juntos: uma ligação mais nova que isto não é trocada por
/// causa de um aviso que já estava a caminho.
const FORMING: Duration = Duration::from_secs(2);
/// A outra cópia deste programa, com a mesma chave, tem este tempo até a próxima tentativa.
const REOPEN: Duration = Duration::from_secs(60);

/// Quem alguém é, e onde deixar o que só ele pode ler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Contact {
    pub key: PublicKey,
    pub mailbox: PublicKey,
    pub name: String,
}

pub enum FriendEvent {
    /// Alguém que tem o meu ID quer ser amigo.
    Wants(Contact),
    /// A pessoa a quem pedi aceitou.
    Accepted(Contact),
    /// O pedido para este ID chegou, ou espera por ela, e falta a pessoa responder.
    Delivered(String),
    /// Outro computador com a minha conta atende os amigos, ou deixou de atender.
    Elsewhere(bool),
    /// Uma conversa com este amigo está se formando. Troca a anterior.
    Linked { key: PublicKey, link: u64, room: Room },
}

/// Quem está na lista.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Book {
    pub friends: Vec<(PublicKey, PublicKey)>,
    /// IDs a quem pedi amizade.
    pub asked: Vec<String>,
    pub blocked: Vec<PublicKey>,
}

enum Ask {
    Book(Book),
    Me(String, Look, Look, Look),
    Presence(Standing),
    Phrase(String),
    Link(Option<Arc<Linked>>, Rosters),
    /// Passo a atender aqui, no lugar do outro computador.
    Claim,
    /// A conversa acabou. Verdadeiro quando chegou a existir, e quando a pessoa se despediu.
    Ended {
        key: PublicKey,
        link: u64,
        connected: bool,
        farewell: bool,
    },
    /// Alguém na porta, ou a situação dela.
    Door(Command),
    Answered(Target, Outcome),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Target {
    Friend(PublicKey),
    /// Só se sabe o ID.
    Asked(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    /// A pessoa está com o programa aberto.
    Noted,
    /// Não está, e o pedido espera por ela.
    Left,
    Absent,
}

/// O que leva à porta de um amigo.
pub struct Door {
    /// O ID dele.
    code: String,
    approach: Approach,
    pair: Seal,
}

impl std::fmt::Debug for Door {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Door({})", self.code)
    }
}

impl Door {
    fn to(me: &Identity, key: PublicKey, mailbox: PublicKey) -> Option<Self> {
        let code = code(key);
        let approach = me.approach(&code);
        Some(Self { approach, code, pair: Seal::new(&me.pair(key, mailbox)?)? })
    }

    /// Bate com `request` lacrado: nem quem sabe o ID, nem o servidor, vê o que há nele.
    pub fn knock(&self, servers: &[String], request: &Request) -> io::Result<Response> {
        let mut content = Vec::new();
        request.write(&mut content)?;
        let (sealed, _) = self.pair.close(&content, None).ok_or(io::ErrorKind::InvalidInput)?;
        let approach = Approach { call: hex(&sealed), ..self.approach.clone() };
        knock(servers, &self.code, approach, "")
    }
}

pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

pub fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.is_ascii() || !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok()).collect()
}

/// Um pedido vazio: só o `approach` interessa.
fn empty(secret: &str, name: &str) -> Request {
    Request {
        secret: secret.to_owned(),
        returning: None,
        name: name.to_owned(),
        addresses: Vec::new(),
        offer: String::new(),
        key: None,
        proof: None,
        approach: None,
    }
}

fn knock(servers: &[String], code: &str, approach: Approach, name: &str) -> io::Result<Response> {
    let request = Request { approach: Some(approach), ..empty("", name) };
    meeting::knock(servers, code, &request, || {})
}

/// Olha de novo por quem não estava: pergunta a um servidor só, um de cada vez. Quem está com o programa
/// aberto atende em todos, então basta um dizer que não. Os outros só se ele não souber responder.
fn look_again(
    servers: &[String],
    turn: usize,
    ask: impl Fn(&[String]) -> io::Result<Response>,
) -> io::Result<Response> {
    if servers.len() < 2 {
        return ask(servers);
    }
    let mut others = servers.to_vec();
    let one = others.remove(turn % servers.len());
    match ask(&[one]) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => ask(&others),
        answer => answer,
    }
}

/// Confere um ID escrito ou colado, e o devolve como o programa o mostra.
pub fn read_code(text: &str) -> Option<String> {
    let letters: String = text
        .chars()
        .filter(|letter| !letter.is_whitespace() && *letter != '-')
        .collect::<String>()
        .to_ascii_uppercase();
    let is_ours = |letter: char| {
        (letter.is_ascii_uppercase() || ('2'..='9').contains(&letter)) && !"IO".contains(letter)
    };
    (letters.len() == 12 && letters.chars().all(is_ours))
        .then(|| format!("{}-{}-{}", &letters[..4], &letters[4..8], &letters[8..]))
}

/// A lista em funcionamento. Descartar fecha a porta. As conversas são de quem as recebeu.
pub struct Friends {
    asks: Sender<Ask>,
    events: Receiver<FriendEvent>,
    closed: Arc<AtomicBool>,
}

impl Drop for Friends {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
    }
}

impl Friends {
    /// Atende pelo ID desta pessoa. `None` sem uma chave.
    pub fn open(name: &str, network: Network, book: Book) -> Option<Self> {
        let me = network.identity.clone()?;
        let (asks, received) = channel();
        let (sender, events) = channel();
        let (door, at_door) = channel();
        let forward = asks.clone();
        // Termina quando a mesa e as portas dela fecharem.
        thread::spawn(move || {
            for command in at_door {
                if forward.send(Ask::Door(command)).is_err() {
                    return;
                }
            }
        });
        let desk = Desk {
            code: code(me.key()),
            me,
            name: name.to_owned(),
            status: vec![Status::Connecting; network.meeting.len()],
            network,
            book: Book::default(),
            doors: HashMap::new(),
            due: HashMap::new(),
            falls: HashMap::new(),
            absent: HashMap::new(),
            links: HashMap::new(),
            last_link: 0,
            asking: 0,
            allowance: (BURST, Instant::now()),
            swept: None,
            reopen: None,
            epoch: newest_epoch(),
            is_elsewhere: false,
            wanted: Vec::new(),
            meetings: Vec::new(),
            door,
            asks: asks.clone(),
            events: sender,
        };
        let closed = Arc::new(AtomicBool::new(false));
        let is_closed = closed.clone();
        thread::spawn(move || desk.run(book, &received, &is_closed));
        Some(Self { asks, events, closed })
    }

    pub fn poll(&self) -> Option<FriendEvent> {
        self.events.try_recv().ok()
    }

    /// A lista mudou.
    pub fn set_book(&self, book: Book) {
        let _ = self.asks.send(Ask::Book(book));
    }

    /// Nome, foto e a imagem larga do perfil para as próximas conversas.
    pub fn set_me(&self, name: &str, photo: Look, banner: Look, effect: Look) {
        let _ = self.asks.send(Ask::Me(name.to_owned(), photo, banner, effect));
    }

    /// Como apareço nas próximas ligações.
    pub fn set_presence(&self, presence: Standing) {
        let _ = self.asks.send(Ask::Presence(presence));
    }

    /// Os computadores das contas, para as próximas ligações.
    pub fn set_links(&self, linked: Option<Arc<Linked>>, rosters: Rosters) {
        let _ = self.asks.send(Ask::Link(linked, rosters));
    }

    /// Outro computador atende pela minha conta. Passa a ser este.
    pub fn claim(&self) {
        let _ = self.asks.send(Ask::Claim);
    }

    /// A frase do perfil, para as próximas ligações.
    pub fn set_phrase(&self, phrase: &str) {
        let _ = self.asks.send(Ask::Phrase(phrase.to_owned()));
    }

    /// A conversa `link` acabou. `connected` se ela chegou a existir, e `farewell` se a pessoa se
    /// despediu.
    pub fn ended(&self, key: PublicKey, link: u64, connected: bool, farewell: bool) {
        let _ = self.asks.send(Ask::Ended { key, link, connected, farewell });
    }
}

struct Link {
    number: u64,
    commands: Sender<Command>,
    since: Instant,
}

/// Quem cuida da porta e de procurar os amigos.
struct Desk {
    me: Arc<Identity>,
    code: String,
    name: String,
    network: Network,
    book: Book,
    doors: HashMap<PublicKey, Arc<Door>>,
    /// Quando procurar cada um.
    due: HashMap<Target, Instant>,
    /// Quedas seguidas de cada conversa.
    falls: HashMap<PublicKey, usize>,
    /// Quem não estava, e quantas vezes já o procurei desde que cheguei.
    absent: HashMap<PublicKey, usize>,
    links: HashMap<PublicKey, Link>,
    last_link: u64,
    asking: usize,
    /// Consultas que ainda cabem, e quando a conta foi feita.
    allowance: (f32, Instant),
    /// Situação da minha porta em cada servidor.
    status: Vec<Status>,
    /// A última vez que procurei todos.
    swept: Option<Instant>,
    /// Outra cópia minha atende. Quando tentar de novo.
    reopen: Option<Instant>,
    epoch: u64,
    is_elsewhere: bool,
    /// Quem já pediu amizade desde que o programa abriu.
    wanted: Vec<PublicKey>,
    meetings: Vec<Meeting>,
    door: Sender<Command>,
    asks: Sender<Ask>,
    events: Sender<FriendEvent>,
}

impl Desk {
    fn run(mut self, book: Book, received: &Receiver<Ask>, closed: &AtomicBool) {
        self.set_book(book);
        self.attend();
        while !closed.load(Ordering::Relaxed) {
            match received.recv_timeout(TICK) {
                Ok(ask) => self.handle(ask),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.review(Instant::now());
        }
    }

    /// Abre a porta em todos os pontos de encontro.
    fn attend(&mut self) {
        self.meetings.clear();
        let pass = self.me.door_pass();
        for server in self.network.meeting.iter().cloned().enumerate() {
            let code = self.code.clone();
            let door = Meeting::open(server, code, &pass, false, self.epoch, self.door.clone());
            self.meetings.extend(door);
        }
    }

    fn handle(&mut self, ask: Ask) {
        let now = Instant::now();
        match ask {
            Ask::Book(book) => self.set_book(book),
            Ask::Me(name, photo, banner, effect) => {
                self.name = name;
                (self.network.photo, self.network.motion) = (photo.still, photo.motion);
                self.network.banner = banner;
                self.network.effect = effect;
            }
            Ask::Presence(presence) => self.network.presence = presence,
            Ask::Phrase(phrase) => self.network.phrase = phrase,
            Ask::Link(linked, rosters) => {
                (self.network.linked, self.network.rosters) = (linked, rosters);
            }
            Ask::Claim => {
                // O relógio do outro computador pode estar adiantado.
                self.epoch = newest_epoch().max(self.epoch + 3600);
                (self.reopen, self.swept) = (None, None);
                if std::mem::take(&mut self.is_elsewhere) {
                    let _ = self.events.send(FriendEvent::Elsewhere(false));
                }
                self.status.fill(Status::Connecting);
                self.attend();
            }
            Ask::Ended { key, link, connected, farewell } => {
                if self.links.get(&key).is_none_or(|known| known.number != link) {
                    return;
                }
                self.links.remove(&key);
                if connected || farewell {
                    self.falls.remove(&key);
                }
                let wait = if farewell { LOOK_AGAIN } else { self.fall(key) };
                if self.is_friend(key) {
                    self.due.insert(Target::Friend(key), now + wait);
                }
            }
            Ask::Door(Command::Meeting(place, status)) => {
                if let Some(known) = self.status.get_mut(place) {
                    *known = status;
                }
                let is_elsewhere =
                    self.status.contains(&Status::Taken) && !self.status.contains(&Status::Online);
                if self.is_elsewhere != is_elsewhere && status != Status::Connecting {
                    self.is_elsewhere = is_elsewhere;
                    let _ = self.events.send(FriendEvent::Elsewhere(is_elsewhere));
                }
                let is_fresh = self.swept.is_none_or(|at| now - at > REOPEN);
                match status {
                    // Acabei de chegar, ou a internet voltou: os outros precisam saber.
                    Status::Online if is_fresh => {
                        self.swept = Some(now);
                        self.absent.clear();
                        self.targets().into_iter().for_each(|target| {
                            self.due.insert(target, now);
                        });
                    }
                    Status::Taken => _ = self.reopen.get_or_insert(now + REOPEN),
                    _ => {}
                }
            }
            Ask::Door(Command::Knock(knock)) => self.receive(*knock),
            Ask::Door(_) => {}
            Ask::Answered(target, outcome) => {
                self.asking -= 1;
                if let Target::Friend(key) = target {
                    match outcome {
                        Outcome::Absent => *self.absent.entry(key).or_default() += 1,
                        _ => _ = self.absent.remove(&key),
                    }
                }
                let wait = match (&target, outcome) {
                    (Target::Friend(key), Outcome::Noted) => {
                        self.start(*key);
                        // Quem começa é ele. Se a ligação não vier, o aviso se perdeu ou chegou cedo
                        // demais: repete, cada vez com menos pressa.
                        if self.links.contains_key(key) { LOOK_AGAIN } else { self.fall(*key) }
                    }
                    (Target::Asked(code), Outcome::Noted | Outcome::Left) => {
                        let _ = self.events.send(FriendEvent::Delivered(code.clone()));
                        LOOK_AGAIN
                    }
                    (Target::Friend(_), Outcome::Absent | Outcome::Left) => LOOK_AGAIN,
                    (Target::Asked(_), Outcome::Absent) => ASK_AGAIN,
                };
                // Pode ter saído da lista, ou já ser hora de procurar de novo.
                if let Some(at) = self.due.get_mut(&target).filter(|at| **at > now) {
                    *at = now + wait;
                }
            }
        }
    }

    /// Mais uma vez não deu certo. Devolve quanto esperar.
    fn fall(&mut self, key: PublicKey) -> Duration {
        let falls = self.falls.entry(key).or_default();
        let wait = AFTER_FALL[(*falls).min(AFTER_FALL.len() - 1)];
        *falls += 1;
        Duration::from_secs(wait)
    }

    fn is_friend(&self, key: PublicKey) -> bool {
        self.book.friends.iter().any(|(friend, _)| *friend == key)
    }

    /// De cada dupla, só um começa a ligação. Assim nunca há duas ao mesmo tempo.
    fn i_start(&self, key: PublicKey) -> bool {
        self.me.key() < key
    }

    /// Todos com quem falta me ligar.
    fn targets(&self) -> Vec<Target> {
        let friends = self.book.friends.iter().map(|(key, _)| *key);
        let away = friends.filter(|key| !self.links.contains_key(key)).map(Target::Friend);
        away.chain(self.book.asked.iter().cloned().map(Target::Asked)).collect()
    }

    fn set_book(&mut self, book: Book) {
        // De quem desisti, o pedido não pode chegar depois.
        for given_up in self.book.asked.iter().filter(|asked| !book.asked.contains(asked)) {
            let code = given_up.clone();
            if !book.friends.iter().any(|(key, _)| self::code(*key) == code)
                && let Some(letter) = self.me.letter(&code)
            {
                let servers = self.network.meeting.clone();
                thread::spawn(move || meeting::leave(&servers, &code, &letter, None));
            }
        }
        self.book = book;
        let (me, friends) = (&self.me, &self.book.friends);
        self.doors.retain(|key, _| friends.iter().any(|(friend, _)| friend == key));
        for (key, mailbox) in friends {
            if !self.doors.contains_key(key)
                && let Some(door) = Door::to(me, *key, *mailbox)
            {
                self.doors.insert(*key, Arc::new(door));
            }
        }
        self.links.retain(|key, _| friends.iter().any(|(friend, _)| friend == key));
        let targets = self.targets();
        self.due.retain(|target, _| targets.contains(target));
        for target in targets {
            self.due.entry(target).or_insert_with(Instant::now);
        }
    }

    /// Procura quem está na hora.
    fn review(&mut self, now: Instant) {
        if self.reopen.is_some_and(|at| at <= now) {
            self.reopen = None;
            self.attend();
        }
        let (left, since) = self.allowance;
        let earned = now.duration_since(since).as_secs_f32() * PER_SECOND;
        self.allowance = ((left + earned).min(BURST), now);
        // Sem a minha porta aberta, ninguém conseguiria responder.
        if !self.status.contains(&Status::Online) {
            return;
        }
        let ready = self.due.iter().filter(|(_, at)| **at <= now);
        let ready: Vec<_> = ready.map(|(target, _)| target.clone()).collect();
        for target in ready {
            if self.asking >= MOST_ASKING || self.allowance.0 < 1.0 {
                return;
            }
            if matches!(&target, Target::Friend(key) if self.links.contains_key(key)) {
                self.due.insert(target, now + LOOK_AGAIN);
                continue;
            }
            self.allowance.0 -= 1.0;
            self.asking += 1;
            self.due.insert(target.clone(), now + LOOK_AGAIN);
            self.look_for(target);
        }
    }

    /// Conta que estou aqui, ou pede amizade, sem travar a mesa.
    fn look_for(&self, target: Target) {
        let (servers, name) = (self.network.meeting.clone(), self.name.clone());
        let door = match &target {
            Target::Friend(key) => self.doors.get(key).cloned(),
            Target::Asked(_) => None,
        };
        let absent = match &target {
            Target::Friend(key) => self.absent.get(key).copied(),
            Target::Asked(_) => None,
        };
        let (me, asks) = (self.me.clone(), self.asks.clone());
        thread::spawn(move || {
            let answer = match (&target, door) {
                (Target::Asked(code), _) => knock(&servers, code, me.approach(code), &name),
                (_, Some(door)) => {
                    let ask = |servers: &[String]| door.knock(servers, &empty(&door.code, &name));
                    match absent {
                        Some(turn) => look_again(&servers, turn, ask),
                        None => ask(&servers),
                    }
                }
                (_, None) => Err(io::ErrorKind::NotFound.into()),
            };
            let outcome = match (answer, &target) {
                (Ok(Response::Noted), _) => Outcome::Noted,
                (_, Target::Asked(code)) => {
                    let request = Request { approach: Some(me.approach(code)), ..empty("", &name) };
                    let is_left = me.letter(code).is_some_and(|letter| {
                        meeting::leave(&servers, code, &letter, Some(&request))
                    });
                    if is_left { Outcome::Left } else { Outcome::Absent }
                }
                _ => Outcome::Absent,
            };
            let _ = asks.send(Ask::Answered(target, outcome));
        });
    }

    fn is_forming(&self, key: PublicKey) -> bool {
        self.links.get(&key).is_some_and(|link| link.since.elapsed() < FORMING)
    }

    /// Para uma conversa a dois.
    fn pair_network(&self) -> Network {
        Network { pair: true, reduced: 0, blocked: Vec::new(), ..self.network.clone() }
    }

    /// O amigo está com o programa aberto: liga para ele, se couber a mim.
    fn start(&mut self, key: PublicKey) {
        let Some(door) = self.doors.get(&key).filter(|_| self.i_start(key)).cloned() else {
            return;
        };
        if self.is_forming(key) {
            return;
        }
        let secret = door.code.clone();
        let network = Network { door: Some(door), ..self.pair_network() };
        self.add_link(key, Room::call_friend(secret, &self.name, network));
    }

    fn add_link(&mut self, key: PublicKey, room: Room) {
        self.last_link += 1;
        let number = self.last_link;
        self.links.insert(key, Link { number, commands: room.sender(), since: Instant::now() });
        let _ = self.events.send(FriendEvent::Linked { key, link: number, room });
    }

    /// Alguém bateu. Só chega aqui quem sabe o meu ID.
    fn receive(&mut self, knock: Knock) {
        let refuse = |knock: Knock| _ = knock.answer(Err(Refusal::Denied));
        let approach = knock.request.approach.clone();
        let Some(approach) = approach.filter(|it| is_mailbox_of(it, &self.code)) else {
            return refuse(knock);
        };
        let (key, mailbox) = (approach.key, approach.mailbox);
        let is_blocked = self.book.blocked.contains(&key);
        if key == self.me.key() || (is_blocked && !approach.call.is_empty()) {
            return refuse(knock);
        }
        let is_known = self.is_friend(key);
        let is_expected = self.book.asked.contains(&code(key));
        if approach.call.is_empty() {
            let name = knock.request.name.clone();
            // A mesma resposta para todos: não conta se a pessoa está bloqueada.
            let _ = knock.note();
            if is_blocked {
                return;
            }
            let contact = Contact { key, mailbox, name };
            if is_known {
                self.due.insert(Target::Friend(key), Instant::now());
            } else if is_expected {
                self.accept(contact);
            } else if !self.wanted.contains(&key) {
                self.wanted.push(key);
                let _ = self.events.send(FriendEvent::Wants(contact));
            }
            return;
        }
        if !is_known && !is_expected {
            return refuse(knock);
        }
        let Some(request) = Door::to(&self.me, key, mailbox).and_then(|door| {
            let (content, _) = door.pair.open(&unhex(&approach.call)?, None)?;
            Request::read(&mut content.as_slice()).ok().flatten()
        }) else {
            return refuse(knock);
        };
        if !is_known {
            self.accept(Contact { key, mailbox, name: request.name.clone() });
        }
        if request.returning.is_some() {
            // Caiu e quer voltar à mesma conversa.
            match self.links.get(&key) {
                Some(link) => _ = link.commands.send(Command::Knock(Box::new(knock.with(request)))),
                None => refuse(knock),
            }
        } else if request.secret != self.code {
            refuse(knock);
        } else if request.offer.is_empty() {
            let _ = knock.note();
            self.start(key);
        } else if self.i_start(key) {
            refuse(knock);
        } else {
            match Room::receive_friend(self.code.clone(), &self.name, self.pair_network()) {
                Ok(room) => {
                    let _ = room.sender().send(Command::Knock(Box::new(knock.with(request))));
                    self.add_link(key, room);
                }
                Err(_) => refuse(knock),
            }
        }
    }

    /// Quem eu pedi respondeu que sim.
    fn accept(&mut self, contact: Contact) {
        let code = code(contact.key);
        let mut book = self.book.clone();
        book.asked.retain(|asked| *asked != code);
        book.friends.push((contact.key, contact.mailbox));
        self.set_book(book);
        let _ = self.events.send(FriendEvent::Accepted(contact));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whoever_was_away_is_looked_for_in_one_place_at_a_time() {
        let servers = ["a".to_owned(), "b".to_owned()];
        let asked = std::cell::RefCell::new(Vec::new());
        let look = |turn, kind: io::ErrorKind| {
            let ask = |some: &[String]| {
                asked.borrow_mut().push(some.concat());
                Err(kind.into())
            };
            let _ = look_again(&servers, turn, ask);
            std::mem::take(&mut *asked.borrow_mut())
        };
        assert_eq!(look(1, io::ErrorKind::NotFound), ["b"]);
        assert_eq!(look(2, io::ErrorKind::NotFound), ["a"]);
        // Fora do ar, ou com a cota do dia no fim: vale perguntar ao outro.
        assert_eq!(look(1, io::ErrorKind::ConnectionRefused), ["b", "a"]);
        let found = look_again(&servers, 0, |some| {
            assert_eq!(some, ["a"]);
            Ok(Response::Noted)
        });
        assert!(matches!(found, Ok(Response::Noted)));
    }

    #[test]
    fn codes_are_read_however_they_are_written() {
        let me = Identity::from_seed(&[7; 32]).unwrap();
        let code = code(me.key());
        let loose = code.replace('-', "").to_lowercase();
        for text in [code.clone(), loose.clone(), format!("  {} {}\n", &loose[..5], &loose[5..])] {
            assert_eq!(read_code(&text).as_ref(), Some(&code), "{text}");
        }
        for text in ["", "ABCD-EFGH", "ABCD-EFGH-JKL1", "ABCD-EFGH-JKLO", "ABCD-EFGH-JKLÇ"] {
            assert_eq!(read_code(text), None, "{text}");
        }
    }

    #[test]
    fn only_the_two_of_them_read_the_call() {
        let new = || Identity::from_seed(&Identity::new_seed().unwrap()).unwrap();
        let (ana, leo, eve) = (new(), new(), new());
        let (to_leo, to_ana) = (ana.approach(&code(leo.key())), leo.approach(&code(ana.key())));
        assert!(is_mailbox_of(&to_leo, &code(leo.key())));
        // Mandado a outra pessoa, com outra caixa ou por outra chave, não vale.
        assert!(!is_mailbox_of(&to_leo, &code(eve.key())));
        let swapped = Approach { mailbox: to_ana.mailbox, ..to_leo.clone() };
        assert!(!is_mailbox_of(&swapped, &code(leo.key())));
        let stolen = Approach { key: eve.key(), ..to_leo.clone() };
        assert!(!is_mailbox_of(&stolen, &code(leo.key())));

        let pair = ana.pair(leo.key(), to_ana.mailbox).unwrap();
        assert_eq!(leo.pair(ana.key(), to_leo.mailbox).unwrap(), pair);
        assert_ne!(eve.pair(leo.key(), to_ana.mailbox).unwrap(), pair);
        assert_ne!(eve.pair(ana.key(), to_leo.mailbox).unwrap(), pair);
        assert_eq!(unhex(&hex(&[0, 7, 255])), Some(vec![0, 7, 255]));
        assert!(unhex("abc").is_none() && unhex("zz").is_none() && unhex("éé").is_none());
    }
}
