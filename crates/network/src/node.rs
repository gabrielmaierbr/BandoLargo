//! Uma pessoa dentro da sala: junta a entrada, as conexões e o retrato para a tela.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use bandolargo_protocol::{Control, Invite, Member, PeerId, Refusal, Reply, clean_name};

use crate::entrance::{Attempts, Entrance, Knock};
use crate::peer::{Notice, Peer};
use crate::snapshot::{Board, End, Event, Person, Phase};
use crate::sockets::Sockets;
use crate::{Result, Sinks};

/// Contando com o anfitrião.
const MAX_PEOPLE: usize = 10;
const TICK: Duration = Duration::from_millis(500);
/// Tempo para a despedida chegar a todos.
const FAREWELL: Duration = Duration::from_millis(250);

pub enum Command {
    Datagram {
        from: SocketAddr,
        to: SocketAddr,
        data: Vec<u8>,
    },
    Knock(Knock),
    /// Voz codificada e quando foi captada.
    Voice(u64, Arc<[u8]>),
    Muted {
        mic: bool,
        all: bool,
    },
    /// Troca o convite. O anterior deixa de valer.
    NewInvite,
    Leave,
    /// Só acorda a thread.
    Nothing,
}

/// Só o anfitrião tem.
pub struct Hosting {
    /// Aberta enquanto a sala existir.
    pub _entrance: Entrance,
    pub invite: Invite,
    pub attempts: Attempts,
}

pub struct Node {
    pub me: Member,
    pub host: PeerId,
    pub room: String,
    pub sockets: Sockets,
    pub board: Board,
    pub sinks: Sinks,
    pub hosting: Option<Hosting>,
    /// Todos na sala, inclusive eu, na ordem de chegada.
    pub members: Vec<Member>,
    pub peers: Vec<Peer>,
    pub muted: (bool, bool),
    /// Já recebi a primeira lista de pessoas.
    pub entered: bool,
}

impl Node {
    pub fn run(mut self, commands: &Receiver<Command>) {
        self.publish();
        let end = self.serve(commands);
        self.board.finish(end);
        self.say_goodbye(commands);
    }

    fn serve(&mut self, commands: &Receiver<Command>) -> End {
        let mut next_tick = Instant::now();
        loop {
            let now = Instant::now();
            if now >= next_tick {
                next_tick = now + TICK;
                self.tick();
            }
            let (wake, end) = self.poll(now);
            if let Some(end) = end {
                return end;
            }
            let wait = wake.min(next_tick).saturating_duration_since(Instant::now());
            match commands.recv_timeout(wait) {
                Ok(Command::Leave) | Err(RecvTimeoutError::Disconnected) => return End::Mine,
                Ok(command) => self.handle(command),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    const fn is_host(&self) -> bool {
        self.hosting.is_some()
    }

    fn tick(&mut self) {
        for peer in &mut self.peers {
            peer.ping();
        }
        // De cada dupla de convidados, um só propõe. Repete enquanto a conexão não existir.
        let missing: Vec<_> = self
            .members
            .iter()
            .filter(|member| member.id < self.me.id && member.id != self.host && !self.is_host())
            .filter(|member| self.peers.iter().all(|peer| peer.member.id != member.id))
            .cloned()
            .collect();
        for member in missing {
            let to = member.id;
            if let Ok((sdp, peer)) = Peer::offer(member, (self.sinks)(to), &self.sockets) {
                self.peers.push(peer);
                self.send(self.host, &Control::Offer { from: self.me.id, to, sdp });
            }
        }
        self.publish();
    }

    /// Dá a vez a cada conexão. Devolve quando a próxima precisa de atenção.
    fn poll(&mut self, now: Instant) -> (Instant, Option<End>) {
        let mut wake = now + TICK;
        let mut notices = Vec::new();
        for peer in &mut self.peers {
            let mut said = Vec::new();
            wake = wake.min(peer.poll(&self.sockets, now, &mut said));
            notices.extend(said.into_iter().map(|notice| (peer.member.id, notice)));
        }
        if notices.is_empty() {
            return (wake, None);
        }
        for (from, notice) in notices {
            let end = match notice {
                Notice::Connected => self.connected(from),
                Notice::Said(message) => self.listen(from, message),
                Notice::Gone => self.gone(from),
            };
            if end.is_some() {
                return (now, end);
            }
        }
        self.publish();
        // As respostas acabaram de entrar na fila das conexões.
        (now, None)
    }

    fn connected(&mut self, id: PeerId) -> Option<End> {
        let (mic, all) = self.muted;
        self.send(id, &Control::Muted { mic, all });
        if self.is_host()
            && let Some(peer) = self.peers.iter().find(|peer| peer.member.id == id)
        {
            self.members.push(peer.member.clone());
            self.announce();
            self.board.tell(Event::Joined(id));
        }
        None
    }

    fn gone(&mut self, id: PeerId) -> Option<End> {
        let position = self.peers.iter().position(|peer| peer.member.id == id)?;
        let peer = self.peers.remove(position);
        if self.is_host() {
            if self.remove_member(id) {
                self.announce();
            }
        } else if id == self.host {
            return Some(if peer.connected { End::Lost } else { End::NoDirectPath });
        }
        None
    }

    fn remove_member(&mut self, id: PeerId) -> bool {
        let before = self.members.len();
        self.members.retain(|member| member.id != id);
        let removed = self.members.len() != before;
        if removed {
            self.board.tell(Event::Left(id));
        }
        removed
    }

    fn listen(&mut self, from: PeerId, message: Control) -> Option<End> {
        let trusted = from == self.host;
        match message {
            Control::Muted { mic, all } => {
                if let Some(peer) = self.peer(from) {
                    (peer.mic_muted, peer.deafened) = (mic, all);
                }
            }
            Control::Members(members) if trusted => self.update_members(members),
            Control::Closed if trusted => return Some(End::Closed),
            Control::Offer { from: origin, to, sdp } if self.is_host() && origin == from => {
                self.relay(to, &Control::Offer { from, to, sdp });
            }
            Control::Answer { from: origin, to, sdp } if self.is_host() && origin == from => {
                self.relay(to, &Control::Answer { from, to, sdp });
            }
            Control::Offer { from: origin, to, sdp } if trusted && to == self.me.id => {
                self.answer(origin, &sdp);
            }
            Control::Answer { from: origin, to, sdp } if trusted && to == self.me.id => {
                if let Some(peer) = self.peer(origin) {
                    // Uma resposta estragada vira nova tentativa quando o prazo acabar.
                    let _ = peer.accept(&sdp);
                }
            }
            // Fora de lugar ou de quem não pode mandar.
            _ => {}
        }
        None
    }

    fn relay(&mut self, to: PeerId, message: &Control) {
        if self.members.iter().any(|member| member.id == to) {
            self.send(to, message);
        }
    }

    fn answer(&mut self, origin: PeerId, offer: &str) {
        let Some(member) = self.members.iter().find(|member| member.id == origin).cloned() else {
            return;
        };
        if let Ok((sdp, peer)) = Peer::answer(member, (self.sinks)(origin), &self.sockets, offer) {
            // Uma proposta nova quer dizer que a conexão anterior morreu do outro lado.
            self.peers.retain(|peer| peer.member.id != origin);
            self.peers.push(peer);
            self.send(self.host, &Control::Answer { from: self.me.id, to: origin, sdp });
        }
    }

    fn update_members(&mut self, mut members: Vec<Member>) {
        members.truncate(MAX_PEOPLE);
        for member in &mut members {
            member.name = clean_name(&member.name);
        }
        let new = |ids: &[Member], id| ids.iter().all(|member| member.id != id);
        if self.entered {
            for member in members.iter().filter(|member| new(&self.members, member.id)) {
                self.board.tell(Event::Joined(member.id));
            }
            for member in self.members.iter().filter(|member| new(&members, member.id)) {
                self.board.tell(Event::Left(member.id));
            }
        } else {
            self.entered = true;
            self.board.tell(Event::Entered);
        }
        self.peers.retain(|peer| !new(&members, peer.member.id));
        self.members = members;
    }

    /// Manda a lista de pessoas a todos.
    fn announce(&mut self) {
        let message = Control::Members(self.members.clone());
        for member in self.members.clone() {
            self.send(member.id, &message);
        }
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Datagram { from, to, data } => {
                let now = Instant::now();
                let _ = self.peers.iter_mut().any(|peer| peer.receive(from, to, &data, now));
            }
            Command::Voice(at, packet) => {
                for peer in &mut self.peers {
                    peer.speak(at, &packet);
                }
            }
            Command::Muted { mic, all } => {
                self.muted = (mic, all);
                for peer in &mut self.peers {
                    peer.send(&Control::Muted { mic, all });
                }
            }
            Command::Knock(knock) => self.greet(knock),
            Command::NewInvite => {
                if let Some(hosting) = &mut self.hosting
                    && let Ok(invite) = Invite::new(hosting.invite.address)
                {
                    hosting.invite = invite;
                    self.publish();
                }
            }
            Command::Leave | Command::Nothing => {}
        }
    }

    fn greet(&mut self, knock: Knock) {
        let secret = &knock.request.secret;
        let allowed = self.hosting.as_mut().is_some_and(|hosting| {
            hosting.attempts.check(knock.from, &hosting.invite, secret, Instant::now())
        });
        let answer = if !allowed {
            Err(Refusal::WrongInvite)
        } else if self.peers.len() + 1 >= MAX_PEOPLE {
            Err(Refusal::Full)
        } else {
            match self.admit(&knock) {
                Ok(reply) => Ok(reply),
                // Proposta que não dá para entender: some sem resposta.
                Err(_) => return,
            }
        };
        let _ = knock.answer(answer.as_ref().map_err(|refusal| *refusal));
    }

    fn admit(&mut self, knock: &Knock) -> Result<Reply> {
        let id = PeerId::random()?;
        let member = Member { id, name: knock.request.name.clone() };
        let offer = &knock.request.offer;
        let (answer, peer) = Peer::answer(member, (self.sinks)(id), &self.sockets, offer)?;
        self.peers.push(peer);
        Ok(Reply { room: self.room.clone(), host: self.me.clone(), you: id, answer })
    }

    fn peer(&mut self, id: PeerId) -> Option<&mut Peer> {
        self.peers.iter_mut().find(|peer| peer.member.id == id)
    }

    fn send(&mut self, to: PeerId, message: &Control) {
        if let Some(peer) = self.peer(to) {
            peer.send(message);
        }
    }

    fn publish(&self) {
        let person = |member: &Member| {
            let peer = self.peers.iter().find(|peer| peer.member.id == member.id);
            Person {
                id: member.id,
                name: member.name.clone(),
                is_host: member.id == self.host,
                connected: peer.is_some_and(|peer| peer.connected),
                mic_muted: peer.is_some_and(|peer| peer.mic_muted),
                deafened: peer.is_some_and(|peer| peer.deafened),
                round_trip: peer.map_or(Duration::ZERO, |peer| peer.round_trip),
                voice_received: peer.map_or(0, |peer| peer.voice_received),
                voice_lost: peer.map_or(0, |peer| peer.voice_lost),
            }
        };
        let others = self.members.iter().filter(|member| member.id != self.me.id);
        let people = others.map(person).collect();
        self.board.update(|snapshot| {
            snapshot.phase = if self.entered { Phase::InRoom } else { Phase::Entering };
            snapshot.room.clone_from(&self.room);
            snapshot.is_host = self.is_host();
            if let Some(hosting) = &self.hosting {
                snapshot.invite = Some(hosting.invite.clone());
            }
            snapshot.people = people;
        });
    }

    /// Avisa que a sala fechou, espera o aviso sair e desliga.
    fn say_goodbye(mut self, commands: &Receiver<Command>) {
        if let Some(hosting) = self.hosting.take() {
            drop(hosting);
            for peer in &mut self.peers {
                peer.send(&Control::Closed);
            }
            let until = Instant::now() + FAREWELL;
            while Instant::now() < until {
                let now = Instant::now();
                for peer in &mut self.peers {
                    peer.poll(&self.sockets, now, &mut Vec::new());
                }
                if let Ok(command @ Command::Datagram { .. }) =
                    commands.recv_timeout(Duration::from_millis(10))
                {
                    self.handle(command);
                }
            }
        }
        for peer in &mut self.peers {
            peer.close(&self.sockets);
        }
    }
}
