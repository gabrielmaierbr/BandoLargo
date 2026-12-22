//! Criar uma sala, entrar em uma e conversar com ela a partir da tela.

use std::io::ErrorKind;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::thread::{self, JoinHandle};

use bandolargo_protocol::{
    Codec, Invite, Member, PeerId, Refusal, Request, Stream, clean_name, random_secret,
};

use crate::meeting::{self, clean_server};
use crate::node::{Command, Continuity, Hosting, MyScreen, Node};
use crate::peer::Peer;
use crate::snapshot::{self, Board, End, Event, Phase, Snapshot, View};
use crate::sockets::Sockets;
use crate::{Network, Result, Sink, Sinks, entrance};

/// Sala em que esta pessoa está. Descartar sai dela.
pub struct Room {
    commands: Sender<Command>,
    view: View,
    thread: Option<JoinHandle<()>>,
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
    pub fn picture(&self, captured_at: u64, codec: Codec, data: Arc<[u8]>) {
        let _ = self.0.send(Command::Picture(captured_at, codec, data));
    }

    /// Pede a esta pessoa uma imagem completa da tela dela.
    pub fn ask_keyframe(&self, from: PeerId) {
        let _ = self.0.send(Command::AskKeyframe(from));
    }
}

impl Room {
    /// Abre uma sala neste computador.
    ///
    /// # Errors
    /// Quando o sistema não libera uma porta de rede.
    pub fn host(
        name: &str,
        room: &str,
        muted: (bool, bool),
        network: Network,
        sinks: Sinks,
    ) -> Result<Self> {
        let sockets = Sockets::open()?;
        let (commands, received) = channel();
        let server = network.meeting.as_deref().and_then(clean_server);
        let hosting = Hosting::open(&sockets, &network, server.clone(), &commands)?;
        let addresses = hosting.invite.addresses.clone();
        let me = Member { id: PeerId::random()?, name: clean_name(name), addresses };
        let (board, view) = snapshot::board();
        let mut node = Node {
            host: me.id,
            epoch: 0,
            members: vec![me.clone()],
            me,
            room: clean_name(room),
            pass: random_secret()?,
            server,
            sockets,
            board: board.clone(),
            sinks,
            network,
            commands: commands.clone(),
            hosting: Some(hosting),
            continuity: Continuity::default(),
            peers: Vec::new(),
            muted,
            attempts: 0,
            entered: true,
            screen: MyScreen::default(),
        };
        board.tell(Event::Entered);
        let sender = commands.clone();
        let thread = thread::spawn(move || {
            node.meet();
            node.publish();
            // Sala só da rede local não fala com ninguém de fora.
            if node.network.internet || node.network.turn.is_some() || node.server.is_some() {
                node.sockets.explore(&node.network);
            }
            match node.sockets.listen(&sender) {
                Ok(()) => node.run(&received),
                Err(error) => node.board.finish(End::Failed(error.to_string())),
            }
        });
        Ok(Self { commands, view, thread: Some(thread) })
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
        let (name, sender) = (clean_name(name), commands.clone());
        let thread = thread::spawn(move || {
            match enter(&invite, name, muted, network, sinks, &board, &sender) {
                // O que a pessoa fez enquanto entrava está na fila, inclusive desistir.
                Ok(node) => node.run(&received),
                Err(end) => board.finish(end),
            }
        });
        Self { commands, view, thread: Some(thread) }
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

    /// Começa, muda ou para de compartilhar. `bitrate` é a taxa desejada, em bits por segundo.
    pub fn share(&self, stream: Option<Stream>, bitrate: u32) {
        self.command(Command::Share(stream, bitrate));
    }

    /// Passa a receber, ou deixa de receber, a tela desta pessoa.
    pub fn watch(&self, person: PeerId, on: bool) {
        self.command(Command::Watch(person, on));
    }

    fn command(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    pub fn set_muted(&self, mic: bool, all: bool) {
        self.command(Command::Muted { mic, all });
    }

    /// O convite anterior deixa de valer.
    pub fn renew_invite(&self) {
        self.command(Command::NewInvite);
    }

    /// Quem chegar daqui em diante precisa ser aceito.
    pub fn set_approval(&self, on: bool) {
        self.command(Command::SetApproval(on));
    }

    pub fn decide(&self, arrival: PeerId, accept: bool) {
        self.command(Command::Decide(arrival, accept));
    }

    pub fn remove(&self, person: PeerId) {
        self.command(Command::Remove(person));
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

/// Apresenta o convite e prepara a conexão com o anfitrião.
fn enter(
    invite: &Invite,
    name: String,
    muted: (bool, bool),
    network: Network,
    sinks: Sinks,
    board: &Board,
    commands: &Sender<Command>,
) -> std::result::Result<Node, End> {
    let failed = |error: &dyn std::fmt::Display| End::Failed(error.to_string());
    let mut sockets = Sockets::open().map_err(|error| failed(&error))?;
    // Convite só da rede local não fala com ninguém de fora.
    if !invite.is_local() || network.turn.is_some() {
        sockets.explore(&network);
    }
    // O anfitrião só diz quem é na resposta. Até lá, um lugar vazio.
    let nobody = Member { id: PeerId(0), name: String::new(), addresses: Vec::new() };
    let (offer, mut peer) =
        Peer::offer(nobody, Box::new(LateSink), &sockets).map_err(|error| failed(&error))?;
    let request = Request {
        secret: invite.secret.clone(),
        returning: None,
        name: name.clone(),
        addresses: if network.only_meeting { Vec::new() } else { sockets.doors() },
        offer,
    };
    let waiting = || board.update(|snapshot| snapshot.phase = Phase::Waiting);
    let answer = match &invite.server {
        Some(server) => meeting::knock(server, &invite.secret, &request, waiting),
        None => entrance::knock(&invite.addresses, &request, waiting),
    };
    let reply = match answer {
        Ok(Ok(reply)) => reply,
        Ok(Err(refusal)) => return Err(End::Refused(refusal)),
        // O ponto de encontro não conhece esta sala: fechou, ou o convite mudou.
        Err(error) if invite.server.is_some() && error.kind() == ErrorKind::NotFound => {
            return Err(End::Refused(Refusal::WrongInvite));
        }
        // Atendeu, mas não fala a nossa língua.
        Err(error) if error.kind() == ErrorKind::InvalidData => {
            return Err(End::Refused(Refusal::Version));
        }
        Err(_) => return Err(End::Unreachable),
    };
    peer.accept(&reply.answer).map_err(|error| failed(&error))?;
    peer.member = reply.host.clone();
    peer.replace_sink(sinks(reply.host.id));
    sockets.listen(commands).map_err(|error| failed(&error))?;
    let me = Member { id: reply.you, name, addresses: request.addresses };
    Ok(Node {
        host: reply.host.id,
        epoch: reply.epoch,
        members: vec![reply.host, me.clone()],
        me,
        room: reply.room,
        pass: reply.pass,
        server: invite.server.clone().or_else(|| clean_server(network.meeting.as_deref()?)),
        sockets,
        board: board.clone(),
        sinks,
        network,
        commands: commands.clone(),
        hosting: None,
        continuity: Continuity::default(),
        peers: vec![peer],
        muted,
        attempts: 0,
        entered: false,
        screen: MyScreen::default(),
    })
}

/// Lugar da saída de voz enquanto não se sabe de quem ela é.
#[derive(Default)]
pub struct LateSink;

impl Sink for LateSink {
    fn voice(&mut self, _: u64, _: &[u8], _: u64) -> u32 {
        0
    }
}
