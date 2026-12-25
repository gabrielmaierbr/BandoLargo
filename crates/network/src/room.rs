//! Criar uma sala, entrar em uma e conversar com ela a partir da tela.

use std::collections::HashSet;
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nekoyobu_protocol::{
    Codec, Invite, Keeping, Member, PeerId, PublicKey, Refusal, Reply, Request, Response, Stream,
    clean_name, random_secret,
};

use nekoyobu_transfer::clean_file_name;

use crate::feed::Feed;
use crate::meeting;
use crate::node::{Chat, Command, Continuity, Files, Hosting, MyVideo, Node, Outgoing};
use crate::peer::Peer;
use crate::snapshot::{
    self, About, Board, End, Event, FileId, Key, Phase, Snapshot, Standing, View,
};
use crate::sockets::Sockets;
use crate::{Linked, Look, Network, Photo, Preview, Result, Rosters, Sink, Sinks};

/// Depois de tantos conflitos seguidos, a sala reabre com outro convite.
const MAX_CONFLICTS: u8 = 2;

/// Quanto insistir em uma sala que só quem a criou pode abrir, e o tempo entre as tentativas.
const PATIENCE: Duration = Duration::from_secs(8);
const BETWEEN_KNOCKS: Duration = Duration::from_secs(2);

/// Sala em que esta pessoa está. Descartar sai dela.
pub struct Room {
    commands: Sender<Command>,
    view: View,
    thread: Option<JoinHandle<()>>,
    /// Quantas mensagens escritas já mandei.
    said: AtomicU32,
}

/// Caminho da voz, do som e da tela até as outras pessoas, para as threads que os produzem.
/// `captured_at` está no relógio deste computador.
#[derive(Clone)]
pub struct MediaSender(Sender<Command>);

impl MediaSender {
    pub fn voice(&self, captured_at: u64, packet: &[u8]) {
        let _ = self.0.send(Command::Voice(captured_at, packet.into()));
    }

    /// Som que acompanha a tela.
    pub fn sound(&self, captured_at: u64, packet: &[u8]) {
        let _ = self.0.send(Command::Sound(captured_at, packet.into()));
    }

    /// Só vai para quem está assistindo.
    pub fn picture(&self, feed: Feed, captured_at: u64, codec: Codec, data: Arc<[u8]>) {
        let _ = self.0.send(Command::Picture(feed, captured_at, codec, data));
    }

    /// Pede a esta pessoa uma imagem completa.
    pub fn ask_keyframe(&self, feed: Feed, from: PeerId) {
        let _ = self.0.send(Command::AskKeyframe(feed, from));
    }
}

impl Room {
    /// Abre uma sala neste computador.
    ///
    /// # Errors
    /// Quando o sistema não libera uma porta de rede.
    pub fn host(
        name: &str,
        room: impl Into<About>,
        muted: (bool, bool),
        network: Network,
        sinks: Sinks,
    ) -> Result<Self> {
        Self::host_with(random_secret()?, name, room.into(), muted, network, sinks)
    }

    fn host_with(
        secret: String,
        name: &str,
        about: About,
        muted: (bool, bool),
        network: Network,
        sinks: Sinks,
    ) -> Result<Self> {
        let (commands, received) = channel();
        let (board, view) = snapshot::board();
        let sender = commands.clone();
        let owner = network.identity.as_ref().map(|identity| identity.key());
        let lent = network.lent.clone();
        let network = network.through(lent.as_ref());
        let about = About { owner, ..about };
        let visitor = Visitor::new(name, muted, network, sinks, board, commands.clone());
        let server = visitor.network.meeting.first().cloned();
        let invite = Invite { addresses: Vec::new(), secret, server, lent };
        let key = Key { invite, pass: random_secret()? };
        let node = visitor.open(about, key, 0)?;
        let thread = thread::spawn(move || stay(node, &sender, &received));
        Ok(Self { commands, view, thread: Some(thread), said: AtomicU32::new(0) })
    }

    /// Entra em uma sala. O resultado chega como [`Event`].
    pub fn join(
        invite: Invite,
        name: &str,
        muted: (bool, bool),
        network: Network,
        sinks: Sinks,
    ) -> Self {
        let (commands, received) = channel();
        let (board, view) = snapshot::board();
        board.update(|snapshot| snapshot.invite = Some(invite.clone()));
        let sender = commands.clone();
        let network = network.through(invite.lent.as_ref());
        let visitor = Visitor::new(name, muted, network, sinks, board.clone(), commands.clone());
        let thread = thread::spawn(move || match visitor.ask(&invite) {
            // O que a pessoa fez enquanto entrava está na fila, inclusive desistir.
            Ok(entry) => stay(visitor.enter(entry, &invite), &sender, &received),
            Err(door) => board.finish(door.into()),
        });
        Self { commands, view, thread: Some(thread), said: AtomicU32::new(0) }
    }

    /// Liga para um amigo, pela porta em `network.door`.
    pub(crate) fn call_friend(secret: String, name: &str, network: Network) -> Self {
        let invite = Invite { addresses: Vec::new(), secret, server: None, lent: None };
        Self::join(invite, name, (true, true), network, deaf())
    }

    /// Espera um amigo que está ligando. O pedido dele chega como um [`Command::Knock`].
    pub(crate) fn receive_friend(secret: String, name: &str, network: Network) -> Result<Self> {
        let network = Network { meeting: Vec::new(), ..network };
        Self::host_with(secret, name, About::from(""), (true, true), network, deaf())
    }

    pub(crate) fn sender(&self) -> Sender<Command> {
        self.commands.clone()
    }

    /// Volta a uma sala em que esta pessoa já esteve. Entra se houver alguém nela. Se não, a
    /// abre de novo, com o mesmo convite, a não ser que isso caiba só a quem a criou.
    pub fn reopen(
        key: Key,
        about: About,
        name: &str,
        muted: (bool, bool),
        network: Network,
        sinks: Sinks,
    ) -> Self {
        let (commands, received) = channel();
        let (board, view) = snapshot::board();
        board.update(|snapshot| snapshot.invite = Some(key.invite.clone()));
        let sender = commands.clone();
        let me = network.identity.as_ref().map(|identity| identity.key());
        let is_mine = about.owner.is_some() && about.owner == me;
        let network = network.through(key.invite.lent.as_ref());
        let may_open = is_mine || about.keeping != Keeping::Owner;
        let visitor = Visitor::new(name, muted, network, sinks, board.clone(), commands.clone());
        let found = move || {
            if may_open { visitor.find(about, key) } else { visitor.wait_for(&key.invite) }
        };
        let thread = thread::spawn(move || match found() {
            Ok(node) => stay(node, &sender, &received),
            Err(end) => board.finish(end),
        });
        Self { commands, view, thread: Some(thread), said: AtomicU32::new(0) }
    }

    pub fn snapshot(&self) -> Snapshot {
        self.view.snapshot()
    }

    pub fn poll(&self) -> Option<Event> {
        self.view.poll()
    }

    pub fn media(&self) -> MediaSender {
        MediaSender(self.commands.clone())
    }

    /// Formatos de vídeo que este computador consegue mostrar.
    pub fn set_plays(&self, codecs: Vec<Codec>) {
        self.command(Command::Plays(codecs));
    }

    /// Começa, muda ou para de enviar a tela ou a câmera. `bitrate` é a taxa desejada, em bits por segundo.
    pub fn share(&self, feed: Feed, stream: Option<Stream>, bitrate: u32) {
        self.command(Command::Share(feed, stream, bitrate));
    }

    /// Passa a receber, ou deixa de receber, a tela ou a câmera desta pessoa.
    pub fn watch(&self, feed: Feed, person: PeerId, on: bool) {
        self.command(Command::Watch(feed, person, on));
    }

    /// A imagem que pedi não veio: repete o pedido.
    pub fn watch_again(&self, feed: Feed, person: PeerId) {
        self.command(Command::WatchAgain(feed, person));
    }

    /// Manda uma mensagem escrita a uma pessoa, ou a todos. Devolve o número dela, para saber
    /// em [`Snapshot::undelivered`] a quem falta chegar.
    pub fn say(&self, to: Option<PeerId>, text: String) -> u32 {
        let number = self.said.fetch_add(1, Ordering::Relaxed) + 1;
        self.command(Command::Say(number, to, text));
        number
    }

    /// Manda o que há no link da mensagem `number`, aos mesmos que a receberam.
    pub fn preview(&self, number: u32, to: Option<PeerId>, preview: Preview) {
        self.command(Command::Preview(number, to, preview));
    }

    /// Oferece um arquivo a uma pessoa, ou a todos. Nada é enviado até alguém aceitar. `group` é o
    /// número da mensagem de que ele faz parte, já mandada, ou zero.
    pub fn offer_file(&self, to: Option<PeerId>, path: PathBuf, size: u64, group: u32) -> FileId {
        let number = self.said.fetch_add(1, Ordering::Relaxed) + 1;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let name = clean_file_name(&name);
        self.command(Command::OfferFile(Outgoing { number, to, path, name, size, group }));
        FileId { owner: None, number }
    }

    /// Aceita um arquivo. `target` precisa ter sido escolhido pela pessoa. Sem `replaces`, um
    /// arquivo que já exista ali fica como está, e o novo ganha um número.
    pub fn take_file(&self, id: FileId, target: PathBuf, replaces: bool) {
        self.command(Command::TakeFile(id, target, replaces));
    }

    /// Recusa, ou desiste de receber ou de mandar.
    pub fn stop_file(&self, id: FileId) {
        self.command(Command::StopFile(id));
    }

    pub fn hold_file(&self, id: FileId, on: bool) {
        self.command(Command::HoldFile(id, on));
    }

    fn command(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    pub fn set_muted(&self, mic: bool, all: bool) {
        self.command(Command::Muted { mic, all });
    }

    /// A voz destas pessoas é descartada na chegada, sem ser aberta. Elas não ficam sabendo.
    pub fn set_unheard(&self, who: HashSet<PeerId>) {
        self.command(Command::Unheard(who));
    }

    /// Sai na hora, para voltar logo. Quem abriu a sala não espera alguém ficar no lugar.
    pub fn vanish(&self) {
        self.command(Command::Vanish);
    }

    /// Para quem desligou o áudio total, que não recebe a minha voz, saber quem fala. Chamar quando
    /// muda.
    pub fn set_speaking(&self, on: bool) {
        self.command(Command::Speaking(on));
    }

    /// O convite anterior deixa de valer.
    pub fn renew_invite(&self) {
        self.command(Command::NewInvite);
    }

    /// Quem chegar daqui em diante, e não for conhecido, precisa ser aceito.
    pub fn set_approval(&self, on: bool) {
        self.command(Command::SetApproval(on));
    }

    pub fn decide(&self, arrival: PeerId, accept: bool) {
        self.command(Command::Decide(arrival, accept));
    }

    pub fn remove(&self, person: PeerId) {
        self.command(Command::Remove(person));
    }

    /// Conta a todos quanto reduzi o meu áudio total, em porcentagem.
    pub fn set_reduced(&self, cut: u8) {
        self.command(Command::Reduce(cut));
    }

    /// Chama para uma sala o amigo com quem é esta conversa. Se ele receber, volta um
    /// [`Event::Ringing`]. As versões até a 0.10.0 não entendem, e nada volta.
    pub fn call(&self, invite: &Invite, room: &str) {
        self.command(Command::Call(invite.in_old_words(), room.to_owned()));
    }

    /// Não vou à sala para a qual o amigo desta conversa me chamou.
    pub fn decline(&self) {
        self.command(Command::Decline);
    }

    /// Desisto de chamar o amigo desta conversa.
    pub fn call_off(&self) {
        self.command(Command::CallOff);
    }

    /// Conta ao amigo desta conversa como apareço, e o que estou jogando.
    pub fn set_presence(&self, presence: Standing) {
        self.command(Command::Presence(presence));
    }

    /// Os computadores da minha conta, e as listas que conheço das outras.
    pub fn set_links(&self, linked: Option<Arc<Linked>>, rosters: Rosters) {
        self.command(Command::Link(linked, rosters));
    }

    /// Conta que estou escrevendo, a todos ou só a esta pessoa. Vale por alguns segundos.
    pub fn typing(&self, to: Option<PeerId>) {
        self.command(Command::Typing(to));
    }

    /// Conta a todos que salvei os últimos segundos da tela desta pessoa.
    pub fn clipped(&self, of: PeerId) {
        self.command(Command::Clipped(of));
    }

    /// Conta a todos a frase do meu perfil.
    pub fn set_phrase(&self, phrase: &str) {
        self.command(Command::Phrase(phrase.to_owned()));
    }

    /// Quem não entra nas salas que eu abrir. Quem já estiver em uma sai dela.
    pub fn set_blocked(&self, blocked: Vec<PublicKey>) {
        self.command(Command::Block(blocked));
    }

    /// Quem é próximo, para se ligar direto onde os outros passam pelo servidor.
    pub fn set_close(&self, close: Vec<PublicKey>) {
        self.command(Command::Closest(close));
    }

    /// Quem eu conheço agora. Ver [`Network::known`].
    pub fn set_known(&self, known: Vec<PublicKey>) {
        self.command(Command::Known(known));
    }

    /// Quem pode estar neste canal de um servidor, e a senha de agora.
    pub fn set_only(&self, all: Vec<PublicKey>, secret: String) {
        self.command(Command::Only(all, secret));
    }

    /// Troca a minha foto para todos, com a versão animada, se houver. `None` a tira.
    /// A imagem larga do perfil. Vazia, deixa de haver.
    pub fn set_banner(&self, banner: Look) {
        self.command(Command::Banner(banner));
    }

    pub fn set_photo(&self, photo: Photo, motion: Photo) {
        self.command(Command::Photo(photo, motion));
    }

    /// Troca o nome da sala para todos. Só o anfitrião.
    pub fn rename(&self, name: &str) {
        self.command(Command::Rename(name.to_owned()));
    }

    /// O dono da sala pede para ser o anfitrião.
    pub fn claim(&self) {
        self.command(Command::Claim);
    }

    pub fn make_host(&self, person: PeerId) {
        self.command(Command::MakeHost(person));
    }

    /// Sai. A sala continua com os outros, se houver.
    pub fn leave(self) {
        self.end(Command::Leave);
    }

    /// Encerra para todos.
    pub fn close(self) {
        self.end(Command::Close);
    }

    /// Espera a despedida chegar, por no máximo alguns segundos.
    fn end(mut self, command: Command) {
        self.command(command);
        let entering = matches!(self.snapshot().phase, Phase::Entering | Phase::Waiting);
        if let Some(thread) = self.thread.take()
            && !entering
        {
            let _ = thread.join();
        }
    }

    /// Para testes: o programa some sem avisar.
    #[doc(hidden)]
    pub fn crash(&self) {
        self.command(Command::Crash);
    }

    /// Para testes: tira e põe o cabo de rede.
    #[doc(hidden)]
    pub fn unplug(&self, out: bool) {
        self.command(Command::Unplug(out));
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.command(Command::Leave);
    }
}

/// Vive na sala até sair dela.
fn stay(mut node: Node, commands: &Sender<Command>, received: &Receiver<Command>) {
    let board = node.board.clone();
    loop {
        if node.is_host() {
            node.meet();
            node.publish();
            node.sockets.explore(&node.network);
            if let Err(error) = node.sockets.listen(commands) {
                return board.finish(End::Failed(error.to_string()));
            }
        }
        let Some((visitor, about, key)) = node.run(received) else { return };
        match visitor.find(about, key) {
            Ok(next) => node = next,
            Err(end) => return board.finish(end),
        }
    }
}

/// O que a pessoa leva com ela até estar em uma sala.
pub struct Visitor {
    pub name: String,
    pub muted: (bool, bool),
    pub network: Network,
    pub sinks: Sinks,
    pub board: Board,
    pub commands: Sender<Command>,
    pub video: MyVideo,
    /// Quantas vezes seguidas o ponto de encontro disse que a sala já tem outro anfitrião.
    pub conflicts: u8,
}

/// Resposta do anfitrião que deixou entrar.
struct Entry {
    sockets: Sockets,
    peer: Peer,
    reply: Reply,
}

/// Por que não deu para entrar.
enum Door {
    /// O ponto de encontro não conhece esta sala: fechou, ou o convite mudou.
    Empty,
    /// O ponto de encontro acha que há um anfitrião, mas ele não responde.
    Silent,
    Shut(End),
}

impl From<Door> for End {
    fn from(door: Door) -> Self {
        match door {
            Door::Empty => Self::Refused(Refusal::WrongInvite),
            Door::Silent => Self::Unreachable,
            Door::Shut(end) => end,
        }
    }
}

fn failed(error: impl std::fmt::Display) -> End {
    End::Failed(error.to_string())
}

/// Maior que a geração de qualquer sala aberta antes de agora.
pub fn newest_epoch() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |now| now.as_secs())
}

impl Visitor {
    fn new(
        name: &str,
        muted: (bool, bool),
        network: Network,
        sinks: Sinks,
        board: Board,
        commands: Sender<Command>,
    ) -> Self {
        let (name, video) = (clean_name(name), MyVideo::default());
        Self { name, muted, network, sinks, board, commands, video, conflicts: 0 }
    }

    /// Entra na sala se houver alguém nela, ou a abre de novo.
    fn find(self, about: About, mut key: Key) -> std::result::Result<Node, End> {
        let epoch = match self.ask(&key.invite) {
            Ok(entry) => return Ok(self.enter(entry, &key.invite)),
            // Se duas pessoas abrirem juntas, a segunda fica e a primeira entra nela.
            Err(Door::Empty) => 0,
            // O computador do anfitrião sumiu sem avisar. Quem chega assume o lugar.
            Err(Door::Silent) => newest_epoch(),
            Err(Door::Shut(end)) => return Err(end),
        };
        if self.conflicts > MAX_CONFLICTS {
            // O convite antigo está preso a outra pessoa. Melhor uma sala com um novo que nenhuma.
            key.invite.secret = random_secret().map_err(failed)?;
        }
        self.open(about, key, epoch).map_err(failed)
    }

    /// Entra se a sala estiver aberta. Insiste um pouco: quem a criou pode estar voltando agora,
    /// por exemplo de uma atualização.
    fn wait_for(self, invite: &Invite) -> std::result::Result<Node, End> {
        let started = Instant::now();
        while started.elapsed() < PATIENCE {
            match self.ask(invite) {
                Ok(entry) => return Ok(self.enter(entry, invite)),
                Err(Door::Empty | Door::Silent) => thread::sleep(BETWEEN_KNOCKS),
                Err(Door::Shut(end)) => return Err(end),
            }
        }
        Err(End::Asleep)
    }

    /// Abre a sala neste computador.
    fn open(self, about: About, key: Key, epoch: u64) -> Result<Node> {
        let sockets = Sockets::open(&self.network)?;
        let Key { invite, pass } = key;
        let secret = invite.secret;
        let hosting = Hosting::open(&self.network, secret.clone());
        let me = Member { id: PeerId::random()?, name: self.name, addresses: Vec::new() };
        self.board.tell(Event::Entered);
        Ok(Node {
            host: me.id,
            epoch,
            members: vec![me.clone()],
            me,
            about,
            pass,
            secret,
            sockets,
            board: self.board,
            sinks: self.sinks,
            network: self.network,
            commands: self.commands,
            hosting: Some(hosting),
            continuity: Continuity::default(),
            peers: Vec::new(),
            muted: self.muted,
            speaking: false,
            unheard: HashSet::new(),
            attempts: 0,
            entered: true,
            video: self.video,
            chat: Chat::default(),
            files: Files::default(),
            conflicts: self.conflicts,
            born: Instant::now(),
        })
    }

    /// Apresenta o convite e prepara a conexão com o anfitrião.
    fn ask(&self, invite: &Invite) -> std::result::Result<Entry, Door> {
        let failed = |error: &dyn std::fmt::Display| Door::Shut(failed(error));
        let mut sockets = Sockets::open(&self.network).map_err(|error| failed(&error))?;
        sockets.explore(&self.network);
        // O anfitrião só diz quem é na resposta. Até lá, um lugar vazio.
        let nobody = Member { id: PeerId(0), name: String::new(), addresses: Vec::new() };
        let (offer, mut peer) =
            Peer::offer(nobody, Box::new(LateSink), &sockets).map_err(|error| failed(&error))?;
        let identity = self.network.identity.as_ref();
        let request = Request {
            proof: identity.and_then(|identity| identity.knock(&invite.secret, &offer)),
            secret: invite.secret.clone(),
            returning: None,
            name: self.name.clone(),
            addresses: Vec::new(),
            offer,
            key: identity.map(|identity| identity.key()),
            approach: None,
        };
        let waiting = || self.board.update(|snapshot| snapshot.phase = Phase::Waiting);
        // Sempre os nossos servidores: um convite não escolhe com quem este programa fala.
        let answer = self.network.knock(&invite.secret, &request, waiting);
        let reply = match answer {
            Ok(Response::Accepted(reply)) => *reply,
            Ok(Response::Refused(refusal)) => return Err(Door::Shut(End::Refused(refusal))),
            // Nenhuma sala responde assim.
            Ok(Response::Wait | Response::Noted) => return Err(Door::Shut(End::Unreachable)),
            Err(error) => {
                return Err(match error.kind() {
                    ErrorKind::NotFound => Door::Empty,
                    ErrorKind::TimedOut => Door::Silent,
                    // Atendeu, mas não fala a nossa língua.
                    ErrorKind::InvalidData => Door::Shut(End::Refused(Refusal::Version)),
                    _ => Door::Shut(End::Unreachable),
                });
            }
        };
        peer.accept(&reply.answer, &sockets.public()).map_err(|error| failed(&error))?;
        peer.member = reply.host.clone();
        peer.replace_sink((self.sinks)(reply.host.id));
        sockets.listen(&self.commands).map_err(|error| failed(&error))?;
        Ok(Entry { sockets, peer, reply })
    }

    fn enter(self, entry: Entry, invite: &Invite) -> Node {
        let Entry { sockets, peer, reply } = entry;
        let me = Member { id: reply.you, name: self.name, addresses: Vec::new() };
        Node {
            host: reply.host.id,
            epoch: reply.epoch,
            members: vec![reply.host, me.clone()],
            me,
            about: About { name: reply.room, owner: reply.owner, keeping: reply.keeping },
            pass: reply.pass,
            secret: invite.secret.clone(),
            sockets,
            board: self.board,
            sinks: self.sinks,
            network: self.network,
            commands: self.commands,
            hosting: None,
            continuity: Continuity::default(),
            peers: vec![peer],
            muted: self.muted,
            speaking: false,
            unheard: HashSet::new(),
            attempts: 0,
            entered: false,
            video: self.video,
            chat: Chat::default(),
            files: Files::default(),
            conflicts: 0,
            born: Instant::now(),
        }
    }
}

impl Network {
    /// Quem não pode estar aqui. Em um canal de um servidor, quem decide é a administração dele.
    pub(crate) fn refuses(&self, key: PublicKey) -> bool {
        let is_blocked = || self.blocked.contains(&key);
        self.only.as_ref().map_or_else(is_blocked, |only| !only.contains(&key))
    }

    /// Bate na porta da sala ou, em uma conversa a dois, na do amigo.
    pub(crate) fn knock(
        &self,
        secret: &str,
        request: &Request,
        waiting: impl Fn(),
    ) -> std::io::Result<Response> {
        match &self.door {
            Some(door) => door.knock(&self.meeting, request),
            None => meeting::knock(&self.meeting, secret, request, waiting),
        }
    }
}

/// Entre amigos só passam texto e arquivos.
fn deaf() -> Sinks {
    Box::new(|_| Box::new(LateSink))
}

/// Lugar da saída de voz enquanto não se sabe de quem ela é.
#[derive(Default)]
pub struct LateSink;

impl Sink for LateSink {
    fn voice(&mut self, _: u64, _: &[u8], _: u64) -> u32 {
        0
    }
}
