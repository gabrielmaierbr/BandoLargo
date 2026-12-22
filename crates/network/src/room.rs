//! Criar uma sala, entrar em uma e conversar com ela a partir da tela.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::thread::{self, JoinHandle};

use bandolargo_protocol::{Invite, Member, PeerId, Refusal, Request, clean_name};

use crate::entrance::{self, Attempts, Entrance};
use crate::node::{Command, Hosting, Node};
use crate::peer::Peer;
use crate::snapshot::{self, Board, End, Event, Snapshot, View};
use crate::sockets::{self, Sockets};
use crate::{Result, Sinks};

/// Sala em que esta pessoa está. Descartar sai dela.
pub struct Room {
    commands: Sender<Command>,
    view: View,
    thread: Option<JoinHandle<()>>,
}

/// Caminho da voz até as outras pessoas, para a thread de áudio.
#[derive(Clone)]
pub struct VoiceSender(Sender<Command>);

impl VoiceSender {
    /// `captured_at` está no relógio deste computador.
    pub fn send(&self, captured_at: u64, packet: &[u8]) {
        let _ = self.0.send(Command::Voice(captured_at, packet.into()));
    }
}

impl Room {
    /// Abre uma sala neste computador.
    ///
    /// # Errors
    /// Quando o sistema não libera uma porta de rede.
    pub fn host(name: &str, room: &str, muted: (bool, bool), sinks: Sinks) -> Result<Self> {
        let sockets = Sockets::open()?;
        let (commands, received) = channel();
        let entrance = Entrance::open(commands.clone())?;
        let ip = sockets::main_ip().unwrap_or(std::net::Ipv4Addr::LOCALHOST.into());
        let invite = Invite::new(SocketAddr::new(ip, entrance.port))?;
        let me = Member { id: PeerId::random()?, name: clean_name(name) };
        sockets.listen(&commands)?;
        let (board, view) = snapshot::board();
        let node = Node {
            host: me.id,
            members: vec![me.clone()],
            me,
            room: clean_name(room),
            sockets,
            board: board.clone(),
            sinks,
            hosting: Some(Hosting { _entrance: entrance, invite, attempts: Attempts::default() }),
            peers: Vec::new(),
            muted,
            entered: true,
        };
        // O retrato já nasce pronto, para a tela não piscar.
        board.tell(Event::Entered);
        let thread = thread::spawn(move || node.run(&received));
        Ok(Self { commands, view, thread: Some(thread) })
    }

    /// Entra em uma sala. O resultado chega como [`Event`].
    pub fn join(invite: Invite, name: &str, muted: (bool, bool), sinks: Sinks) -> Self {
        let (commands, received) = channel();
        let (board, view) = snapshot::board();
        board.update(|snapshot| snapshot.invite = Some(invite.clone()));
        let (name, sender) = (clean_name(name), commands.clone());
        let thread =
            thread::spawn(move || match enter(&invite, name, muted, sinks, &board, &sender) {
                Ok(node) => node.run(&received),
                Err(end) => board.finish(end),
            });
        Self { commands, view, thread: Some(thread) }
    }

    pub fn snapshot(&self) -> Snapshot {
        self.view.snapshot()
    }

    pub fn poll(&self) -> Option<Event> {
        self.view.poll()
    }

    pub fn voice(&self) -> VoiceSender {
        VoiceSender(self.commands.clone())
    }

    pub fn set_muted(&self, mic: bool, all: bool) {
        let _ = self.commands.send(Command::Muted { mic, all });
    }

    /// O convite anterior deixa de valer.
    pub fn renew_invite(&self) {
        let _ = self.commands.send(Command::NewInvite);
    }

    /// Sai e espera a despedida chegar, por no máximo uma fração de segundo.
    pub fn leave(mut self) {
        let _ = self.commands.send(Command::Leave);
        let entering = self.snapshot().phase == snapshot::Phase::Entering;
        if let Some(thread) = self.thread.take()
            && !entering
        {
            let _ = thread.join();
        }
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Leave);
    }
}

/// Apresenta o convite e prepara a conexão com o anfitrião.
fn enter(
    invite: &Invite,
    name: String,
    muted: (bool, bool),
    sinks: Sinks,
    board: &Board,
    commands: &Sender<Command>,
) -> std::result::Result<Node, End> {
    let failed = |error: &dyn std::fmt::Display| End::Failed(error.to_string());
    let sockets = Sockets::open().map_err(|error| failed(&error))?;
    // O anfitrião só diz quem é na resposta. Até lá, um lugar vazio.
    let nobody = PeerId(0);
    let host = Member { id: nobody, name: String::new() };
    let voice = LateSink::default();
    let (offer, mut peer) =
        Peer::offer(host, Box::new(voice.clone()), &sockets).map_err(|error| failed(&error))?;
    let request = Request { secret: invite.secret.clone(), name: name.clone(), offer };
    let reply = match entrance::knock(invite.address, &request) {
        Ok(Ok(reply)) => reply,
        Ok(Err(refusal)) => return Err(End::Refused(refusal)),
        // Conectou e foi desligado sem resposta: não é um programa compatível.
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            return Err(End::Refused(Refusal::Version));
        }
        Err(_) => return Err(End::Unreachable),
    };
    peer.accept(&reply.answer).map_err(|error| failed(&error))?;
    peer.member = reply.host.clone();
    voice.fill(sinks(reply.host.id));
    sockets.listen(commands).map_err(|error| failed(&error))?;
    let me = Member { id: reply.you, name };
    Ok(Node {
        host: reply.host.id,
        members: vec![reply.host, me.clone()],
        me,
        room: reply.room,
        sockets,
        board: board.clone(),
        sinks,
        hosting: None,
        peers: vec![peer],
        muted,
        entered: false,
    })
}

/// Saída de voz escolhida depois que a conexão já foi proposta.
#[derive(Clone, Default)]
struct LateSink(Arc<std::sync::Mutex<Option<Box<dyn crate::VoiceSink>>>>);

impl LateSink {
    fn fill(&self, sink: Box<dyn crate::VoiceSink>) {
        *self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(sink);
    }
}

impl crate::VoiceSink for LateSink {
    fn play(&mut self, sequence: u64, packet: &[u8], captured_at: u64) -> u32 {
        let mut sink = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        sink.as_mut().map_or(0, |sink| sink.play(sequence, packet, captured_at))
    }
}
