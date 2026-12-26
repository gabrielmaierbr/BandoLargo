//! Uma pessoa dentro da sala: junta as conexões, a entrada e o retrato para a tela.
//!
//! [`hosting`] é o que só o anfitrião faz. [`continuity`] mantém a sala viva quando alguém cai.

mod chat;
mod continuity;
mod files;
mod hosting;
mod video;

use std::collections::HashSet;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use nekoyobu_domain::MAX_PEOPLE;
use nekoyobu_protocol::{
    Codec, Control, Invite, Linked, Member, Mood, PeerId, Presence, PublicKey, Stream, clean_name,
    clean_phrase, judge, number_of,
};

pub use chat::Chat;
pub use continuity::{Continuity, Returned};
pub use files::{Files, Outgoing};
pub use hosting::{Hosting, proven_key};
pub use video::MyVideo;

use nekoyobu_transfer::{Digest, FileTrouble, Progress};

use crate::entrance::Knock;
use crate::feed::{Each, Feed};
use crate::identity::is_proven;
use crate::meeting::Status;
use crate::peer::{Notice, Peer};
use crate::room::Visitor;
use crate::snapshot::{
    About, Arrival, Board, End, Event, FileId, Key, Listening, Path, Person, Phase, Playing,
    Standing,
};
use crate::sockets::Sockets;
use crate::{Look, MOST_PHOTO, Network, Photo, Preview, Rosters, Sinks, photo};

const TICK: Duration = Duration::from_millis(500);
const PUMP: Duration = Duration::from_millis(2);
/// Com arquivo saindo, os ecos dizem cedo se a conexão está enchendo.
const PING_WHILE_SENDING: Duration = Duration::from_millis(100);
/// Tempo para alguém provar quem é, depois de conectado.
/// Quantas pessoas assistindo a uma tela se acompanham, digam o que disserem.
const MOST_WATCHERS: usize = 64;
const PROOF_LIMIT: Duration = Duration::from_secs(10);
/// Tempo para a despedida chegar a todos.
const FAREWELL: Duration = Duration::from_millis(250);

pub enum Command {
    /// Sai já, sem passar a sala a ninguém: todos estão saindo ao mesmo tempo.
    Vanish,
    /// Um pacote solto chegou à porta de um túnel.
    Loose {
        number: u32,
        from: SocketAddr,
        data: Vec<u8>,
    },
    Datagram {
        from: SocketAddr,
        to: SocketAddr,
        data: Vec<u8>,
    },
    Knock(Box<Knock>),
    /// De quem a voz deve ser descartada.
    Unheard(HashSet<PeerId>),
    /// Comecei ou parei de falar.
    /// Voz codificada e quando foi captada.
    Voice(u64, Arc<[u8]>),
    /// Som da tela.
    Sound(u64, Arc<[u8]>),
    /// Quadro da minha tela ou câmera, e quando foi captado.
    Picture(Feed, u64, Codec, Arc<[u8]>),
    AskKeyframe(Feed, PeerId),
    Plays(Vec<Codec>),
    /// A minha foto, e a versão animada dela.
    Photo(Photo, Photo),
    Banner(Look),
    Effect(Look),
    /// Quem não entra nas salas que eu abrir.
    Block(Vec<PublicKey>),
    /// Quem eu conheço agora.
    Known(Vec<PublicKey>),
    /// Quem é próximo. Ver [`Network::close`].
    Closest(Vec<PublicKey>),
    /// Quem pode estar neste canal, e a senha dele.
    Only(Vec<PublicKey>, String),
    Reduce(u8),
    /// O que compartilho e a taxa desejada.
    Share(Feed, Option<Stream>, u32),
    Watch(Feed, PeerId, bool),
    WatchAgain(Feed, PeerId),
    /// Mensagem escrita, com o número dela. Para uma pessoa, ou para todos.
    Say(u32, Option<PeerId>, String),
    Preview(u32, Option<PeerId>, Preview),
    /// Oferece um arquivo.
    OfferFile(Outgoing),
    /// Aceita, gravando neste caminho, e se pode trocar o que está nele.
    TakeFile(FileId, PathBuf, bool),
    /// Recusa ou desiste.
    StopFile(FileId),
    HoldFile(FileId, bool),
    /// O disco avançou.
    Stored(PeerId, u32, Progress),
    /// O resumo de um arquivo meu ficou pronto.
    Hashed(u32, Result<Digest, FileTrouble>),
    Muted {
        mic: bool,
        all: bool,
    },
    /// Troca o convite. O anterior deixa de valer.
    NewInvite,
    SetApproval(bool),
    /// Resposta a quem está na porta.
    Decide(PeerId, bool),
    Remove(PeerId),
    MakeHost(PeerId),
    Rename(String),
    /// Sou o dono e quero ser o anfitrião.
    Claim,
    /// O ponto de encontro deste lugar da lista atendeu ou caiu.
    Meeting(usize, Status),
    /// Resultado de uma tentativa de voltar à sala.
    Returned(Box<Returned>),
    /// Sai. Com gente na sala, o anfitrião a passa adiante.
    Leave,
    /// Chama o amigo desta conversa para uma sala, com o convite e o nome dela.
    Call(String, String),
    /// Recusa a chamada dele, ou desiste da minha.
    Decline,
    CallOff,
    Presence(Standing),
    Phrase(String),
    /// Estou escrevendo, para todos ou só para esta pessoa.
    Typing(Option<PeerId>),
    Clipped(PeerId),
    /// A lista da minha conta mudou, ou a de outras.
    Link(Option<Arc<Linked>>, Rosters),
    /// Encerra para todos.
    Close,
    /// Só acorda a thread.
    Nothing,
    /// Para testes: some sem avisar.
    Crash,
    /// Para testes: tira e põe o cabo de rede.
    Unplug(bool),
}

pub struct Node {
    pub me: Member,
    pub host: PeerId,
    /// Quantas vezes a sala trocou de anfitrião.
    pub epoch: u64,
    pub about: About,
    /// Senha para voltar depois de uma queda.
    pub pass: String,
    /// Senha do convite. A mesma enquanto ninguém a trocar, seja quem for o anfitrião.
    pub secret: String,
    pub sockets: Sockets,
    pub board: Board,
    pub sinks: Sinks,
    pub network: Network,
    pub commands: Sender<Command>,
    pub hosting: Option<Hosting>,
    pub continuity: Continuity,
    /// Todos na sala, inclusive eu, na ordem de chegada. Quem caiu continua por um tempo.
    pub members: Vec<Member>,
    pub peers: Vec<Peer>,
    pub muted: (bool, bool),
    /// Quem eu não quero ouvir. Elas não ficam sabendo.
    pub unheard: HashSet<PeerId>,
    /// Quantas conexões já propus.
    pub attempts: u32,
    /// Já recebi a primeira lista de pessoas.
    pub entered: bool,
    pub video: MyVideo,
    pub chat: Chat,
    pub files: Files,
    /// Ver [`Visitor::conflicts`].
    pub conflicts: u8,
    pub born: Instant,
}

/// Por que esta pessoa deixou de estar na sala.
enum Stop {
    Over(End),
    /// Some sem despedida.
    Crash,
    /// A sala foi aberta em outro computador, e aqui não há ninguém.
    Elsewhere,
}

impl Node {
    /// Quando a sala está em outro computador, devolve o que é preciso para ir até ela.
    pub fn run(mut self, commands: &Receiver<Command>) -> Option<(Visitor, About, Key)> {
        self.publish();
        match self.serve(commands) {
            Stop::Over(end) => {
                self.board.finish(end);
                self.say_goodbye(commands);
                None
            }
            Stop::Crash => None,
            Stop::Elsewhere => Some(self.pack_up()),
        }
    }

    fn pack_up(mut self) -> (Visitor, About, Key) {
        self.stop_hosting();
        self.board.update(|snapshot| {
            snapshot.phase = Phase::Entering;
            snapshot.is_host = false;
            snapshot.arrivals.clear();
        });
        let invite = Invite {
            addresses: Vec::new(),
            secret: self.secret,
            server: self.network.meeting.first().cloned(),
            lent: self.network.lent.clone(),
        };
        let visitor = Visitor {
            name: self.me.name,
            muted: self.muted,
            network: self.network,
            sinks: self.sinks,
            board: self.board,
            commands: self.commands,
            video: self.video,
            conflicts: self.conflicts.saturating_add(1),
        };
        (visitor, self.about, Key { invite, pass: self.pass })
    }

    fn serve(&mut self, commands: &Receiver<Command>) -> Stop {
        let mut next_tick = Instant::now();
        loop {
            let now = Instant::now();
            if now >= next_tick {
                next_tick = now + TICK;
                if let Some(end) = self.tick(now) {
                    return Stop::Over(end);
                }
                if self.review_conflict(now) {
                    return Stop::Elsewhere;
                }
            }
            self.send_blocks(now);
            self.peers.iter_mut().for_each(Peer::send_motion);
            let (wake, end) = self.poll(now);
            if let Some(end) = end {
                return Stop::Over(end);
            }
            // Com arquivo saindo, volta logo para mandar mais.
            let wake = if self.files.is_sending() { wake.min(now + PUMP) } else { wake };
            let wait = wake.min(next_tick).saturating_duration_since(Instant::now());
            match commands.recv_timeout(wait) {
                Ok(Command::Crash) => return Stop::Crash,
                Ok(Command::Leave) => {
                    if !self.start_leaving() {
                        return Stop::Over(End::Mine);
                    }
                }
                Ok(Command::Vanish) => return Stop::Over(End::Mine),
                Ok(Command::Close) => {
                    if self.is_host() {
                        self.broadcast(&Control::Closed);
                    }
                    return Stop::Over(End::Mine);
                }
                Err(RecvTimeoutError::Disconnected) => return Stop::Over(End::Mine),
                Ok(command) => self.handle(command),
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }

    pub const fn is_host(&self) -> bool {
        self.hosting.is_some()
    }

    fn tick(&mut self, now: Instant) -> Option<End> {
        for peer in &mut self.peers {
            peer.ping();
        }
        self.introduce_myself();
        self.tune_video(now);
        self.tell_watchers();
        if self.is_host() {
            self.review_arrivals(now);
        }
        let end = self.review_strangers(now).or_else(|| self.keep_alive(now));
        self.publish();
        end
    }

    /// Em um canal, quem não provou ser um dos membros sai. Se for o anfitrião, saio eu.
    fn review_strangers(&mut self, now: Instant) -> Option<End> {
        let only = self.network.only.as_ref()?;
        let is_stranger = |peer: &&Peer| match peer.identity {
            Some(key) => !only.contains(&key),
            None => peer.since.is_some_and(|at| now.duration_since(at) > PROOF_LIMIT),
        };
        let ids: Vec<_> =
            self.peers.iter().filter(is_stranger).map(|peer| peer.member.id).collect();
        if self.is_host() {
            ids.into_iter().for_each(|id| self.turn_away(id));
            return None;
        }
        ids.contains(&self.host).then_some(End::Closed)
    }

    /// De cada dupla de convidados, um só propõe. Repete enquanto a conexão não existir.
    fn introduce_myself(&mut self) {
        if self.is_host() || !self.is_connected(self.host) {
            return;
        }
        let (now, host) = (Instant::now(), self.host);
        self.peers.retain(|peer| peer.member.id == host || !peer.is_ignored(now));
        let missing: Vec<_> = self
            .members
            .iter()
            .filter(|member| member.id < self.me.id && member.id != self.host)
            .filter(|member| self.peers.iter().all(|peer| peer.member.id != member.id))
            .cloned()
            .collect();
        for member in missing {
            let to = member.id;
            if let Ok((sdp, mut peer)) = Peer::offer(member, (self.sinks)(to), &self.sockets) {
                self.attempts = self.attempts.wrapping_add(1);
                peer.attempt = self.attempts;
                self.peers.push(peer);
                let (from, attempt) = (self.me.id, self.attempts);
                self.send(self.host, &Control::Offer { from, to, attempt, sdp });
            }
        }
    }

    /// Dá a vez a cada conexão. Devolve quando a próxima precisa de atenção.
    fn poll(&mut self, now: Instant) -> (Instant, Option<End>) {
        self.sockets.keep_open();
        let mut wake = now + TICK;
        let mut notices = Vec::new();
        for peer in &mut self.peers {
            let mut said = Vec::new();
            peer.is_deaf = self.muted.1;
            peer.is_unheard = self.unheard.contains(&peer.member.id);
            wake = wake.min(peer.poll(&mut self.sockets, now, &mut said));
            notices.extend(said.into_iter().map(|notice| (peer.member.id, notice)));
        }
        if notices.is_empty() {
            return (wake, None);
        }
        for (from, notice) in notices {
            let end = match notice {
                Notice::Connected => {
                    self.connected(from);
                    None
                }
                Notice::Said(message) => self.listen(from, message),
                Notice::KeyframeWanted(feed) => {
                    self.board.tell(Event::KeyframeWanted(feed));
                    None
                }
                Notice::Block(block) => {
                    self.receive_block(from, block);
                    None
                }
                // Só existe em um túnel.
                Notice::Packet(_) => None,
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

    /// Voltei a uma sala, e ainda não sei se quem a abriu é alguém que conheço.
    fn is_unsure_of(&self, id: PeerId) -> bool {
        self.network.wary && !self.entered && !self.is_host() && id == self.host
    }

    /// O anfitrião prova quem é antes de contar quem está na sala. `None` quando é conhecido.
    fn doubt_host(&mut self) -> Option<End> {
        let host = self.host;
        let peer = self.peer(host)?;
        let (name, key) = (clean_name(&peer.member.name), peer.identity);
        if key.is_some_and(|key| self.network.known.contains(&key)) {
            return None;
        }
        Some(End::Stranger { name, key })
    }

    fn connected(&mut self, id: PeerId) {
        if self.is_unsure_of(id) {
            // Nem foto, nem nada além de quem sou, que já foi no pedido.
            return self.prove_myself(id);
        }
        let (mic, all) = self.muted;
        // Antes de provar quem sou: quem me conhece não me vê online nem por um instante.
        if self.network.pair {
            let presence = self.presence();
            self.send(id, &presence);
        }
        self.send(id, &Control::Muted { mic, all });
        if self.network.reduced > 0 {
            self.send(id, &Control::Reduced(self.network.reduced));
        }
        if !self.network.phrase.is_empty() {
            self.send(id, &Control::Phrase(self.network.phrase.clone()));
        }
        if self.network.photo.is_some() {
            self.send(id, &photo::message(&self.network.photo));
        }
        let parts = photo::parts(&self.network.motion);
        let has_banner = self.network.banner.still.is_some();
        let banner = has_banner.then(|| photo::banner(&self.network.banner));
        let has_effect = self.network.effect.still.is_some();
        let effect = has_effect.then(|| photo::effect(&self.network.effect));
        let rest = effect.into_iter().chain(banner).flatten();
        if let Some(peer) = self.peer(id) {
            peer.leaving = parts.into_iter().chain(rest).collect();
        }
        self.prove_myself(id);
        self.introduce_video(id);
        self.repeat_messages(id);
        self.resume_files(id);
        if self.is_host() {
            self.welcome(id);
        } else if id == self.host {
            self.back_with_host();
        }
    }

    fn presence(&self) -> Control {
        let Standing { mood, playing, listening } = &self.network.presence;
        let icon = playing.as_ref().and_then(Playing::write_icon);
        let playing = playing.as_ref().map(|it| {
            (it.name.clone(), u32::try_from(it.since.elapsed().as_secs()).unwrap_or(u32::MAX))
        });
        let listening = listening.as_ref().map(Listening::write);
        Control::Presence(Presence { mood: *mood, playing, listening, icon })
    }

    /// A conexão caiu ou não se formou. Quem saiu de propósito se despede antes.
    fn gone(&mut self, id: PeerId) -> Option<End> {
        let position = self.peers.iter().position(|peer| peer.member.id == id)?;
        let peer = self.peers.remove(position);
        self.files.suspend(id);
        for feed in Feed::ALL {
            if peer.stream[feed].is_some() {
                self.board.tell(Event::ShareEnded(feed, id));
            }
        }
        if self.is_host() {
            self.missed(id);
        } else if id == self.host {
            if !self.entered {
                return Some(if peer.connected {
                    End::Lost
                } else {
                    End::NoDirectPath(peer.why())
                });
            }
            self.lost_host();
        }
        None
    }

    fn remove_member(&mut self, id: PeerId) -> bool {
        let before = self.members.len();
        self.members.retain(|member| member.id != id);
        self.peers.retain(|peer| peer.member.id != id);
        self.continuity.forget(id);
        self.chat.forget(id);
        self.files.forget(id);
        let removed = self.members.len() != before;
        if removed {
            self.board.tell(Event::Left(id));
        }
        removed
    }

    fn listen(&mut self, from: PeerId, message: Control) -> Option<End> {
        let trusted = from == self.host && !self.is_host();
        if self.network.pair {
            match message {
                Control::Bye => return Some(End::Closed),
                Control::Call { invite, room } => {
                    if let Ok(invite) = invite.parse::<Invite>() {
                        self.send(from, &Control::Ringing);
                        let room = clean_name(&room);
                        self.board.tell(Event::Called { invite, room });
                    }
                    return None;
                }
                Control::Ringing => {
                    self.board.tell(Event::Ringing);
                    return None;
                }
                Control::Declined => {
                    self.board.tell(Event::Declined);
                    return None;
                }
                Control::CallOff => {
                    self.board.tell(Event::CallOff);
                    return None;
                }
                Control::Presence(Presence { mood, playing, listening, icon }) => {
                    let playing = playing.and_then(|(name, seconds)| {
                        let since = Duration::from_secs(seconds.into());
                        let since = Instant::now().checked_sub(since)?;
                        let name = clean_name(&name);
                        let icon = icon.and_then(|icon| Playing::read_icon(&icon));
                        (!name.is_empty()).then_some(Playing { name, since, icon })
                    });
                    if let Some(peer) = self.peer(from) {
                        (peer.mood, peer.playing) = (mood, playing);
                        peer.listening = listening.and_then(Listening::read);
                    }
                    return None;
                }
                // A dois, ninguém troca de papel nem traz mais gente.
                Control::Claim
                | Control::HostLost { .. }
                | Control::NewHost { .. }
                | Control::Handover { .. }
                | Control::Offer { .. }
                | Control::Answer { .. } => return None,
                _ => {}
            }
        }
        match message {
            Control::Muted { mic, all } => {
                if let Some(peer) = self.peer(from) {
                    (peer.mic_muted, peer.deafened, peer.told_mute) = (mic, all, true);
                }
            }
            // Até a 0.20.0, contava a quem não ouvia quem estava falando.
            Control::Speaking(_) => {}
            Control::Reduced(cut) => {
                if let Some(peer) = self.peer(from) {
                    peer.reduced = if cut < 100 { cut } else { 0 };
                }
            }
            Control::Typing => self.board.tell(Event::Typing(from)),
            Control::Near => {
                if let Some(peer) = self.peer(from) {
                    peer.wants_near();
                }
                self.draw_near(from);
            }
            Control::Ways(ways) => {
                if let Some(peer) = self.peer(from) {
                    peer.come_near(ways);
                }
            }
            Control::Clipped(of) => {
                let is_here = self.members.iter().any(|member| member.id == of);
                if is_here && of != from {
                    self.board.tell(Event::Clipped { by: from, of });
                }
            }
            Control::Phrase(text) => {
                if let Some(peer) = self.peer(from) {
                    peer.phrase = clean_phrase(&text);
                }
            }
            Control::Photo(text) => {
                if let Some(peer) = self.peer(from) {
                    // A animada, se houver, vem depois.
                    (peer.photo, peer.motion) = (photo::read(&text, MOST_PHOTO), None);
                }
            }
            Control::Motion { part, of, data } => {
                if let Some(peer) = self.peer(from)
                    && let Some(motion) = peer.arriving.take(part, of, &data)
                {
                    peer.motion = Some(motion);
                }
            }
            Control::Banner(text) => {
                if let Some(peer) = self.peer(from) {
                    peer.banner = Look { still: photo::read(&text, MOST_PHOTO), motion: None };
                }
            }
            Control::MovingBanner { part, of, data } => {
                if let Some(peer) = self.peer(from)
                    && let Some(motion) = peer.arriving_banner.take(part, of, &data)
                {
                    peer.banner.motion = Some(motion);
                }
            }
            Control::Effect(text) => {
                if let Some(peer) = self.peer(from) {
                    peer.effect = Look { still: photo::read(&text, MOST_PHOTO), motion: None };
                }
            }
            Control::MovingEffect { part, of, data } => {
                if let Some(peer) = self.peer(from)
                    && let Some(motion) = peer.arriving_effect.take(part, of, &data)
                {
                    peer.effect.motion = Some(motion);
                }
            }
            Control::Watchers(mut all) => {
                all.truncate(MOST_WATCHERS);
                if let Some(peer) = self.peer(from) {
                    peer.watchers = all;
                }
            }
            Control::Plays(codecs) => {
                if let Some(peer) = self.peer(from) {
                    peer.plays = codecs;
                    peer.plays.truncate(4);
                }
            }
            Control::Sharing(stream) => self.they_share(Feed::Screen, from, stream),
            Control::Watching(on) => self.they_watch(Feed::Screen, from, on),
            Control::Camera(stream) => self.they_share(Feed::Camera, from, stream),
            Control::WatchingCamera(on) => self.they_watch(Feed::Camera, from, on),
            Control::Say { number, text, private, signed } => {
                self.they_said(from, number, &text, private, signed);
            }
            Control::Heard(number) => self.they_heard(from, number),
            Control::Preview { number, link, title, picture } => {
                self.they_previewed(from, number, link, &title, &picture);
            }
            Control::File(said) => self.they_noted(from, said),
            Control::Identity { key, proof } => {
                if let Some(peer) = self.peer(from).filter(|peer| peer.identity.is_none())
                    && is_proven(key, &proof, &peer.prints)
                    && self.is_listed(from, key)
                {
                    if let Some(peer) = self.peer(from) {
                        peer.identity = Some(key);
                    }
                    if self.is_host() && self.network.refuses(key) {
                        self.turn_away(from);
                    }
                    self.draw_near(from);
                }
            }
            Control::Badge(badge) => {
                let peer = self.peer(from)?;
                let known = peer.identity;
                peer.badge = Some(badge);
                if let Some(key) = known
                    && self.is_listed(from, key)
                {
                    // A lista nova pode ter deixado alguém de fora.
                    self.review_all();
                }
            }
            Control::Unlinked(roster) => {
                let me = self.network.identity.as_ref().map(|it| it.key());
                let mine = self.network.linked.as_deref();
                let is_newer = mine.is_none_or(|mine| roster.replaces(&mine.roster));
                let is_out =
                    mine.is_none_or(|mine| !roster.devices.contains(&mine.device.public()));
                if is_newer && is_out && me.is_some_and(|me| roster.is_from(me)) {
                    self.board.tell(Event::Unlinked(Box::new(roster)));
                }
            }
            Control::Claim => self.claimed(from),
            Control::Bye => self.said_goodbye(from),
            Control::HostLost { epoch } => self.heard_host_lost(from, epoch),
            Control::NewHost { epoch, .. } => self.new_host(from, epoch),
            Control::Offer { from: origin, to, attempt, sdp }
                if self.is_host() && origin == from =>
            {
                self.relay(to, &Control::Offer { from, to, attempt, sdp });
            }
            Control::Answer { from: origin, to, attempt, sdp }
                if self.is_host() && origin == from =>
            {
                self.relay(to, &Control::Answer { from, to, attempt, sdp });
            }
            Control::Members(members) if trusted && self.is_unsure_of(from) => {
                if let Some(end) = self.doubt_host() {
                    return Some(end);
                }
                self.update_members(members);
                self.connected(from);
            }
            message if trusted => return self.obey(message),
            // Fora de lugar ou de quem não pode mandar.
            _ => {}
        }
        None
    }

    /// Mensagens que só valem vindas do anfitrião.
    fn obey(&mut self, message: Control) -> Option<End> {
        match message {
            Control::Members(members) => self.update_members(members),
            Control::Pass(pass) => self.pass = pass,
            Control::Room { name, owner, keeping } => {
                self.about = About { owner, keeping, ..name.as_str().into() };
            }
            Control::Invite(invite) => {
                if let Ok(invite) = invite.parse::<Invite>() {
                    self.secret.clone_from(&invite.secret);
                    self.board.update(|snapshot| snapshot.invite = Some(invite));
                }
            }
            Control::Closed => return Some(End::Closed),
            Control::Removed => return Some(End::Removed),
            Control::Handover { to } => self.handed_over(to),
            Control::Offer { from: origin, to, attempt, sdp } if to == self.me.id => {
                self.answer(origin, attempt, &sdp);
            }
            Control::Answer { from: origin, to, attempt, sdp } if to == self.me.id => {
                let mine = self.sockets.public();
                if let Some(peer) = self.peer(origin).filter(|peer| peer.attempt == attempt) {
                    // Uma resposta estragada vira nova tentativa quando o prazo acabar.
                    let _ = peer.accept(&sdp, &mine);
                }
            }
            _ => {}
        }
        None
    }

    /// Onde tudo passa pelo servidor, chega mais perto de quem provou ser alguém próximo.
    fn draw_near(&mut self, id: PeerId) {
        let Some(peer) = self.peers.iter_mut().find(|peer| peer.member.id == id) else { return };
        if peer.identity.is_some_and(|key| self.network.close.contains(&key)) {
            peer.draw_near(&self.sockets);
        }
    }

    fn prove_myself(&mut self, to: PeerId) {
        let Some(identity) = self.network.identity.clone() else { return };
        self.show_badge(to);
        if let Some(proof) = self.peer(to).and_then(|peer| identity.prove(&peer.prints)) {
            self.send(to, &Control::Identity { key: identity.key(), proof });
        }
    }

    /// Mostra que este computador pode usar a minha conta.
    fn show_badge(&mut self, to: PeerId) {
        let Some(linked) = self.network.linked.clone() else { return };
        if let Some(place) = self.peer(to).and_then(|peer| peer.prints.mine_first()) {
            self.send(to, &Control::Badge(linked.badge(&place)));
        }
    }

    /// Quem provou ter esta chave está em um computador da conta. Se não estiver, fica sabendo.
    fn is_listed(&mut self, id: PeerId, key: PublicKey) -> bool {
        let Some(peer) = self.peers.iter().find(|peer| peer.member.id == id) else { return false };
        let known = self.network.rosters.get(&key);
        let Some(place) = peer.prints.theirs_first() else { return known.is_none() };
        let verdict = judge(key, known, peer.badge.as_ref(), &place);
        let Some(roster) = verdict.roster else { return verdict.is_welcome };
        if known != Some(&roster) {
            self.board.tell(Event::Listed(key, Box::new(roster.clone())));
            self.network.rosters.insert(key, roster.clone());
        }
        if !verdict.is_welcome {
            self.send(id, &Control::Unlinked(roster));
            if self.is_host() && !self.network.pair {
                self.turn_away(id);
            }
        }
        verdict.is_welcome
    }

    /// Confere de novo todos os que já provaram quem são.
    fn review_all(&mut self) {
        let all: Vec<_> =
            self.peers.iter().filter_map(|it| Some((it.member.id, it.identity?))).collect();
        for (id, key) in all {
            if !self.is_listed(id, key)
                && let Some(peer) = self.peer(id)
            {
                peer.identity = None;
            }
        }
    }

    fn relay(&mut self, to: PeerId, message: &Control) {
        if self.members.iter().any(|member| member.id == to) {
            self.send(to, message);
        }
    }

    fn answer(&mut self, origin: PeerId, attempt: u32, offer: &str) {
        let Some(member) = self.members.iter().find(|member| member.id == origin).cloned() else {
            return;
        };
        if let Ok((sdp, peer)) = Peer::answer(member, (self.sinks)(origin), &self.sockets, offer) {
            // Uma proposta nova quer dizer que a conexão anterior morreu do outro lado.
            self.peers.retain(|peer| peer.member.id != origin);
            self.peers.push(peer);
            let (from, to) = (self.me.id, origin);
            self.send(self.host, &Control::Answer { from, to, attempt, sdp });
        }
    }

    fn update_members(&mut self, mut members: Vec<Member>) {
        members.truncate(MAX_PEOPLE);
        for member in &mut members {
            member.name = clean_name(&member.name);
            member.addresses.truncate(8);
        }
        let new = |ids: &[Member], id| ids.iter().all(|member| member.id != id);
        if self.entered {
            for member in members.iter().filter(|member| new(&self.members, member.id)) {
                self.board.tell(Event::Joined(member.id));
            }
            for member in self.members.iter().filter(|member| new(&members, member.id)) {
                self.board.tell(Event::Left(member.id));
                self.chat.forget(member.id);
                self.files.forget(member.id);
            }
        } else {
            self.entered = true;
            self.board.tell(Event::Entered);
        }
        self.peers.retain(|peer| !new(&members, peer.member.id));
        self.members = members;
    }

    fn broadcast(&mut self, message: &Control) {
        for peer in &mut self.peers {
            peer.send(message);
        }
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Datagram { from, to, data } => {
                if self.sockets.unplugged {
                    return;
                }
                match self.sockets.unwrap(from, &data) {
                    Some(Some((from, to, data))) => self.deliver(from, to, data),
                    Some(None) => {}
                    None if self.sockets.takes(from, to, &data) => {}
                    None => self.deliver(from, to, &data),
                }
            }
            // Até saber com quem falo, nada sai do microfone.
            Command::Voice(..) if !self.entered => {}
            Command::Voice(at, packet) => {
                for peer in &mut self.peers {
                    peer.speak(at, &packet);
                }
            }
            Command::Muted { mic, all } => {
                self.muted = (mic, all);
                self.broadcast(&Control::Muted { mic, all });
            }
            Command::Unheard(who) => self.unheard = who,
            Command::Sound(at, packet) => self.send_sound(at, &packet),
            Command::Picture(feed, at, codec, data) => self.send_picture(feed, at, codec, &data),
            Command::AskKeyframe(feed, from) => {
                if let Some(peer) = self.peer(from) {
                    peer.ask_keyframe(feed);
                }
            }
            Command::Reduce(cut) => {
                self.network.reduced = cut;
                self.broadcast(&Control::Reduced(cut));
            }
            Command::Photo(photo, motion) => {
                self.broadcast(&photo::message(&photo));
                let parts = photo::parts(&motion);
                for peer in &mut self.peers {
                    peer.leave_later(parts.clone(), photo::Kind::Photo);
                }
                (self.network.photo, self.network.motion) = (photo, motion);
            }
            Command::Banner(banner) => {
                let parts = photo::banner(&banner);
                for peer in &mut self.peers {
                    peer.leave_later(parts.clone(), photo::Kind::Banner);
                }
                self.network.banner = banner;
            }
            Command::Effect(effect) => {
                let parts = photo::effect(&effect);
                for peer in &mut self.peers {
                    peer.leave_later(parts.clone(), photo::Kind::Effect);
                }
                self.network.effect = effect;
            }
            Command::Block(blocked) => {
                self.network.blocked = blocked;
                if self.is_host() {
                    let is_blocked =
                        |peer: &&Peer| peer.identity.is_some_and(|key| self.network.refuses(key));
                    let ids: Vec<_> =
                        self.peers.iter().filter(is_blocked).map(|peer| peer.member.id).collect();
                    ids.into_iter().for_each(|id| self.turn_away(id));
                }
            }
            Command::Known(known) => self.network.known = known,
            Command::Closest(close) => {
                self.network.close = close;
                let ids: Vec<_> = self.peers.iter().map(|peer| peer.member.id).collect();
                ids.into_iter().for_each(|id| self.draw_near(id));
            }
            Command::Only(all, secret) => {
                self.network.only = Some(all);
                self.use_secret(secret);
            }
            Command::Plays(codecs) => {
                self.broadcast(&Control::Plays(codecs.clone()));
                self.video.plays = codecs;
            }
            Command::Share(feed, stream, bitrate) => self.share(feed, stream, bitrate),
            Command::Watch(feed, person, on) => self.watch(feed, person, on),
            Command::WatchAgain(feed, person) => self.watch_again(feed, person),
            Command::Say(number, to, text) => self.say(number, to, &text),
            Command::Preview(number, to, preview) => self.show_preview(number, to, &preview),
            Command::OfferFile(file) => self.offer_file(file),
            Command::TakeFile(id, target, replaces) => self.take_file(id, target, replaces),
            Command::StopFile(id) => self.stop_file(id),
            Command::HoldFile(id, on) => self.hold_file(id, on),
            Command::Stored(from, number, progress) => self.stored(from, number, progress),
            Command::Hashed(number, result) => self.hashed(number, result),
            Command::Returned(returned) => self.returned(*returned),
            Command::Call(invite, room) if self.network.pair => {
                self.broadcast(&Control::Call { invite, room });
            }
            Command::Presence(presence) => {
                self.network.presence = presence;
                if self.network.pair {
                    let presence = self.presence();
                    self.broadcast(&presence);
                }
            }
            Command::Typing(None) => self.broadcast(&Control::Typing),
            Command::Typing(Some(to)) => self.send(to, &Control::Typing),
            Command::Clipped(of) => self.broadcast(&Control::Clipped(of)),
            Command::Phrase(phrase) => {
                self.broadcast(&Control::Phrase(phrase.clone()));
                self.network.phrase = phrase;
            }
            Command::Link(linked, rosters) => {
                (self.network.linked, self.network.rosters) = (linked, rosters);
                let ids: Vec<_> = self.peers.iter().map(|peer| peer.member.id).collect();
                ids.into_iter().for_each(|id| self.show_badge(id));
                self.review_all();
            }
            Command::Decline if self.network.pair => self.broadcast(&Control::Declined),
            Command::CallOff if self.network.pair => self.broadcast(&Control::CallOff),
            Command::Unplug(out) => self.sockets.unplugged = out,
            Command::Knock(_) if self.sockets.unplugged => {}
            Command::Claim if !self.is_host() => self.send(self.host, &Control::Claim),
            command if self.is_host() => self.manage(command),
            _ => {}
        }
    }

    fn deliver(&mut self, from: SocketAddr, to: SocketAddr, data: &[u8]) {
        let now = Instant::now();
        let path = if number_of(from).is_some() {
            Path::Relayed
        } else if self.sockets.is_near(from.ip()) {
            Path::Local
        } else {
            Path::Internet
        };
        let _ = self.peers.iter_mut().any(|peer| peer.receive((from, to), path, data, now));
    }

    fn peer(&mut self, id: PeerId) -> Option<&mut Peer> {
        self.peers.iter_mut().find(|peer| peer.member.id == id)
    }

    fn is_connected(&self, id: PeerId) -> bool {
        self.peers.iter().any(|peer| peer.member.id == id && peer.connected)
    }

    fn send(&mut self, to: PeerId, message: &Control) {
        if let Some(peer) = self.peer(to) {
            peer.send(message);
        }
    }

    pub fn publish(&self) {
        let person = |member: &Member| {
            let peer = self.peers.iter().find(|peer| peer.member.id == member.id);
            Person {
                id: member.id,
                name: member.name.clone(),
                is_host: member.id == self.host,
                connected: peer.is_some_and(|peer| peer.connected),
                returning: self.continuity.is_missing(member.id),
                mic_muted: peer.is_some_and(|peer| peer.mic_muted),
                deafened: peer.is_some_and(|peer| peer.deafened),
                reduced: peer.map_or(0, |peer| peer.reduced),
                round_trip: peer.map_or(Duration::ZERO, |peer| peer.round_trip),
                path: peer.and_then(|peer| peer.path),
                voice_received: peer.map_or(0, |peer| peer.voice_received),
                voice_lost: peer.map_or(0, |peer| peer.voice_lost),
                stream: peer.map_or_else(Each::default, |peer| peer.stream),
                watched: Each {
                    screen: self.video.watching.screen.contains(&member.id),
                    camera: self.video.watching.camera.contains(&member.id),
                },
                watches_me: peer.map_or_else(Each::default, |peer| peer.watches_me),
                watchers: peer.map_or_else(Vec::new, |peer| {
                    let mine = self.me.id;
                    peer.watchers.iter().map(|id| Some(*id).filter(|id| *id != mine)).collect()
                }),
                plays: peer.map_or_else(Vec::new, |peer| peer.plays.clone()),
                identity: peer.and_then(|peer| peer.identity),
                unproven: peer.is_some_and(|peer| {
                    peer.identity.is_none()
                        && peer.since.is_some_and(|since| since.elapsed() > PROOF_LIMIT)
                }),
                // Pelo repasse não se conhece o endereço de ninguém, e o número não é um.
                address: peer.and_then(|peer| peer.address).filter(|it| number_of(*it).is_none()),
                photo: peer.and_then(|peer| peer.photo.clone()),
                motion: peer.and_then(|peer| peer.motion.clone()),
                banner: peer.map_or_else(Look::default, |peer| peer.banner.clone()),
                effect: peer.map_or_else(Look::default, |peer| peer.effect.clone()),
                mood: peer.map_or_else(Mood::default, |peer| peer.mood),
                playing: peer.and_then(|peer| peer.playing.clone()),
                listening: peer.and_then(|peer| peer.listening.clone()),
                phrase: peer.map_or_else(String::new, |peer| peer.phrase.clone()),
            }
        };
        let others = self.members.iter().filter(|member| member.id != self.me.id);
        let people = others.map(person).collect();
        let video_limit =
            Each { screen: self.video_limit(Feed::Screen), camera: self.video_limit(Feed::Camera) };
        self.board.update(|snapshot| {
            snapshot.phase = match (self.entered, self.continuity.is_orphan()) {
                (false, _) => Phase::Entering,
                (true, false) => Phase::InRoom,
                (true, true) => Phase::Reconnecting,
            };
            snapshot.room.clone_from(&self.about.name);
            snapshot.owner = self.about.owner;
            snapshot.keeping = self.about.keeping;
            snapshot.is_host = self.is_host();
            snapshot.people = people;
            snapshot.video_limit = video_limit;
            snapshot.undelivered = self.chat.undelivered();
            snapshot.transfers = self.files.shown();
            snapshot.arrivals.clear();
            if let Some(hosting) = &self.hosting {
                snapshot.invite = hosting.ready_invite();
                snapshot.reach = hosting.reach();
                snapshot.approval = hosting.approval;
                let arrival = |(id, knock): (PeerId, &Knock)| Arrival {
                    id,
                    name: knock.request.name.clone(),
                    key: hosting::proven_key(&knock.request),
                };
                snapshot.arrivals = hosting.waiting().map(arrival).collect();
            }
            let lasting = snapshot.invite.as_ref().filter(|it| self.entered && it.server.is_some());
            snapshot.key =
                lasting.map(|invite| Key { invite: invite.clone(), pass: self.pass.clone() });
        });
    }

    /// Avisa que saiu, espera o aviso chegar e desliga.
    fn say_goodbye(mut self, commands: &Receiver<Command>) {
        self.broadcast(&Control::Bye);
        let until = Instant::now() + FAREWELL;
        while !self.peers.is_empty() && Instant::now() < until {
            let now = Instant::now();
            for peer in &mut self.peers {
                let mut said = Vec::new();
                peer.poll(&mut self.sockets, now, &mut said);
                // Desistiu antes de a conexão ficar pronta.
                if said.iter().any(|notice| matches!(notice, Notice::Connected)) {
                    peer.send(&Control::Bye);
                }
            }
            if let Ok(command @ Command::Datagram { .. }) =
                commands.recv_timeout(Duration::from_millis(10))
            {
                self.handle(command);
            }
        }
        for peer in &mut self.peers {
            peer.close(&mut self.sockets);
        }
    }
}
