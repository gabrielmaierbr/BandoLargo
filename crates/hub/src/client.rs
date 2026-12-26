//! O lado de quem entra: mantém a ligação, junta o que chega e insiste quando ela cai.

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use aws_lc_rs::digest::{Context, SHA256};
use nekoyobu_protocol::{Linked, Mood, PublicKey, Roster};

use crate::doors::{Circles, Proposal};
use crate::extra::Category;
use crate::line::Packet;
use crate::{
    Address, Ask, Attached, Bell, Channel, Doing, Edit, Face, Grade, Hello, Invitation, Key,
    Likeness, Limits, Line, Member, Music, Piece, Post, Power, Purpose, Record, Refusal, Report,
    Rest, Result, Role, Rules, Said, Sign, Sound, Stream, Tell, Trouble, VERSION, VoiceChannel,
    connect, sha256,
};

/// Espera antes de cada nova tentativa.
const RETRY: [u64; 5] = [1, 2, 5, 10, 30];
/// De quanto em quanto tempo confere os prazos, sem nada para fazer.
const TURN: Duration = Duration::from_secs(5);
const PING: Duration = Duration::from_secs(20);
/// Sem ouvir nada por este tempo, a ligação caiu sem avisar.
const SILENCE: Duration = Duration::from_secs(50);
const ANSWER: Duration = Duration::from_secs(20);
/// Quem parou de escrever some depois disto. O programa dela avisa de novo a cada [`TYPING`] / 2.
pub const TYPING: Duration = Duration::from_secs(6);
/// Pacotes de som ao vivo à espera de quem os toque: oito segundos.
const MOST_HEARD: usize = 800;
/// Pedaço de um arquivo.
const PIECE: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Connecting,
    /// Falta um administrador aceitar.
    Waiting,
    /// Este computador é novo para o servidor: falta o código da segunda verificação.
    Guarded,
    Open,
    /// Caiu, e está tentando voltar.
    Lost,
    Refused(Refusal),
    /// A minha conta não pode mais ser usada neste computador.
    Unlinked,
    /// Ela entrou em outro computador depois deste.
    Elsewhere,
    /// Neste endereço há agora outro servidor, com outra chave.
    Changed,
}

impl Phase {
    /// Não adianta tentar de novo.
    pub const fn is_over(self) -> bool {
        matches!(self, Self::Refused(_) | Self::Unlinked | Self::Elsewhere | Self::Changed)
    }
}

/// Um canal já aberto aqui.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Pages {
    /// Da mais antiga à mais nova.
    pub all: Vec<Said>,
    /// Há outras antes destas.
    pub more: bool,
    pub ready: bool,
}

impl Pages {
    /// Entre a última que li e a mais antiga daqui, se faltam algumas.
    pub fn unread_before(&self, seen: i64) -> Option<(i64, i64)> {
        let first = self.all.first().filter(|first| self.more && first.id > seen)?;
        Some((seen, first.id))
    }
}

#[derive(Debug, Clone, Default)]
pub struct State {
    /// Ver [`Phase::Unlinked`]. Quem recebe confere se foi mesmo a conta que a fez.
    pub unlinked: Option<Roster>,
    /// Muda junto com qualquer outra coisa aqui, para quem desenha saber quando copiar.
    pub version: u64,
    pub phase: Phase,
    /// Da última vez, nada respondeu neste endereço.
    pub is_silent: bool,
    pub server: String,
    /// Versão do programa que hospeda.
    pub running: String,
    pub key: Option<PublicKey>,
    pub role: Role,
    pub limits: Option<Limits>,
    pub channels: Vec<Channel>,
    /// Vazio também em um servidor de antes deles.
    pub voices: Vec<VoiceChannel>,
    pub grades: Vec<Grade>,
    /// A imagem do servidor.
    pub image: Option<Face>,
    /// As largas, dele e dos canais.
    pub signs: Vec<(Sign, Face)>,
    /// Só a quem pode desbloquear.
    pub banned: Vec<Member>,
    /// Se quem chega precisa ser aceito. `None` em um servidor de antes da 0.14.2.
    pub approval: Option<bool>,
    /// O servidor repassa a voz quando a ligação direta não se forma.
    pub relay: bool,
    /// `None` em um servidor de antes da 0.16.0.
    pub rules: Option<Rules>,
    /// As senhas de reserva, logo depois de ligar a segunda verificação.
    pub spare: Vec<String>,
    /// O registro da administração, do mais novo ao mais antigo, e se há outros. `None` até pedir.
    pub log: Option<(Vec<Record>, bool)>,
    /// O canal de voz em que estou, e o meu bilhete. Conta de novo quando a ligação volta.
    pub voice: Option<(i64, String, Doing)>,
    pub members: Vec<Member>,
    pub waiting: Vec<Member>,
    pub pages: HashMap<i64, Pages>,
    /// De cada canal, quantas mensagens de outras pessoas há entre estas duas, sem contá-las.
    pub counted: HashMap<i64, (i64, i64, u32)>,
    pub found: Option<(String, Vec<Said>)>,
    /// Os textos que esta mensagem já teve, da última que se quis ver.
    pub edits: Option<(i64, Vec<Edit>)>,
    /// As fixadas de cada canal que se quis ver.
    pub pins: HashMap<i64, Vec<Said>>,
    /// Os sons do grupo.
    pub sounds: Vec<Sound>,
    /// Os grupos de canais, na ordem.
    pub categories: Vec<Category>,
    /// As denúncias em aberto, a quem cuida das mensagens.
    pub reports: Vec<Report>,
    /// Os pedidos para separar canais, e os que não vejo. Só para a administração.
    pub circles: Circles,
    /// O servidor é de nível 5: tem convites, apelidos, bots, e o resto da 0.20.0.
    pub is_newest: bool,
    /// Os que valem, a quem cuida das pessoas.
    pub invites: Vec<Invitation>,
    /// Para onde vai quem fica parado na voz.
    pub rest: Option<Rest>,
    /// O que toca em cada canal de voz, e quando fiquei sabendo.
    pub musics: Vec<(Music, Instant)>,
    /// O som que chega ao vivo em cada canal de voz.
    pub streams: HashMap<i64, Stream>,
    /// Quem está escrevendo em cada canal, e desde quando não diz de novo.
    pub typing: Vec<(i64, PublicKey, Instant)>,
    /// O que escrevi e ainda não chegou.
    pub unsent: Vec<(u64, Post)>,
    /// O servidor sabe levar o meu perfil aos meus outros computadores.
    pub keeps: bool,
    /// O último que ele tem.
    pub kept: Option<Likeness>,
    /// O dele é mais novo que o que eu tinha ao chegar. Até eu dizer como apareço, ninguém me vê.
    pub is_behind: bool,
}

impl State {
    /// Quantas pessoas estão aqui. Um bot não é uma.
    pub fn online(&self) -> usize {
        self.members.iter().filter(|member| member.online && !member.bot).count()
    }

    /// Esta conta está aqui, e aqui ela é um bot.
    pub fn is_bot(&self, key: PublicKey) -> bool {
        self.members.iter().any(|member| member.key == key && member.bot)
    }

    /// A imagem larga deste lugar, se houver.
    pub fn sign(&self, of: Sign) -> Option<&Face> {
        self.signs.iter().find(|(known, _)| *known == of).map(|(_, face)| face)
    }

    /// Um canal de texto, ou a conversa de um canal de voz.
    pub fn channel(&self, id: i64) -> Option<&Channel> {
        let talks = self.voices.iter().filter_map(|voice| voice.talk.as_ref());
        self.channels.iter().chain(talks).find(|channel| channel.id == id)
    }

    /// A conversa de qual canal de voz.
    pub fn voice_of(&self, channel: i64) -> Option<&VoiceChannel> {
        let is_it = |voice: &&VoiceChannel| voice.talk.as_ref().is_some_and(|it| it.id == channel);
        self.voices.iter().find(is_it)
    }

    /// Quem está escrevendo neste canal agora.
    pub fn writers(&self, channel: i64) -> impl Iterator<Item = &Member> {
        let is_now = move |(at, _, since): &&(i64, PublicKey, Instant)| {
            *at == channel && since.elapsed() < TYPING
        };
        let all = self.typing.iter().filter(is_now);
        all.filter_map(|(_, who, _)| self.members.iter().find(|member| member.key == *who))
    }

    /// O que toca neste canal de voz, e em que ponto está, em milésimos.
    pub fn music(&self, voice: i64) -> Option<(&Music, u64)> {
        let (music, since) = self.musics.iter().find(|(music, _)| music.voice == voice)?;
        let at = music.at + u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX);
        (music.live || at < music.lasts).then_some((music, at))
    }

    /// Uma conversa que deixou de estar à vista não fica na memória.
    fn forget_closed(&mut self) {
        let mut pages = std::mem::take(&mut self.pages);
        // Nem a de um canal em que falta digitar o PIN.
        let is_open = |id| self.channel(id).is_some_and(|it| it.locked != Some(true));
        pages.retain(|id, _| is_open(*id));
        self.pages = pages;
    }

    /// Esta mensagem, na conversa e no que a busca achou.
    fn copies(&mut self, id: i64, channel: i64) -> impl Iterator<Item = &mut Said> {
        let pages = self.pages.get_mut(&channel).into_iter().flat_map(|pages| &mut pages.all);
        let found = self.found.iter_mut().flat_map(|(_, found)| found);
        let pins = self.pins.get_mut(&channel).into_iter().flatten();
        pages.chain(found).chain(pins).filter(move |said| said.id == id)
    }

    /// Se `me` pode fazer isto: a administração, ou alguém com um cargo que deixa.
    pub fn can(&self, me: Option<PublicKey>, power: Power) -> bool {
        let mine = self.members.iter().find(|member| Some(member.key) == me);
        let has = |grade: &Grade| {
            grade.powers.contains(&power) && mine.is_some_and(|it| it.grades.contains(&grade.id))
        };
        self.role >= Role::Admin || self.grades.iter().any(has)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Uma mensagem nova, de outra pessoa.
    Said(Box<Said>),
    /// Alguém espera para entrar.
    Knocked(String),
    /// Levado a este canal de voz, por esta pessoa, e se o que mostro continua no ar.
    Carried(i64, String, bool),
    /// Tirado do canal de voz, por esta pessoa.
    Expelled(String),
    /// Alguém tocou este som do grupo, no canal de voz em que estou.
    Played(i64, PublicKey),
    /// Uma denúncia nova, de alguém sobre alguém.
    Reported(Box<Report>),
    /// Alguém quer separar um canal, e falta a minha resposta ou a de outro.
    Proposed(Box<Proposal>),
    Trouble(Trouble),
}

/// A ligação com um servidor. Descartar a encerra.
#[derive(Debug)]
pub struct Client {
    asks: Sender<Ask>,
    events: Mutex<Receiver<Event>>,
    state: Arc<Mutex<State>>,
    closed: Arc<AtomicBool>,
    bell: Arc<Mutex<Option<Bell>>>,
    mood: Arc<Mutex<Mood>>,
    phrase: Arc<Mutex<String>>,
    linked: Arc<Mutex<Option<Arc<Linked>>>>,
    look: Arc<AtomicU64>,
    name: Arc<Mutex<String>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Drop for Client {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
        self.ring();
    }
}

impl Client {
    /// `known` é a chave deste servidor na última visita. `code`, o que ele mostra a quem o ligou.
    pub fn open(
        address: Address,
        me: Key,
        name: String,
        known: Option<PublicKey>,
        code: Option<String>,
    ) -> Self {
        let (asks, asked) = channel();
        let (tells, events) = channel();
        let state = Arc::new(Mutex::new(State { key: known, ..State::default() }));
        let closed = Arc::new(AtomicBool::new(false));
        let bell = Arc::<Mutex<Option<Bell>>>::default();
        let (mood, phrase, linked) = (me.mood().clone(), me.phrase().clone(), me.linked().clone());
        let (look, name) = (me.look().clone(), Arc::new(Mutex::new(name)));
        let mine = name.clone();
        let mut worker = Worker {
            address,
            me,
            name,
            code,
            told: String::new(),
            asked,
            tells,
            state: state.clone(),
            closed: closed.clone(),
            bell: bell.clone(),
        };
        thread::spawn(move || worker.run());
        Self {
            asks,
            events: Mutex::new(events),
            state,
            closed,
            bell,
            mood,
            phrase,
            linked,
            look,
            name: mine,
        }
    }

    fn ring(&self) {
        if let Some(bell) = &*lock(&self.bell) {
            bell.ring();
        }
    }

    /// Como apareço agora, e depois de uma queda.
    pub fn set_mood(&self, mood: Mood) {
        if std::mem::replace(&mut *lock(&self.mood), mood) != mood {
            self.ask(Ask::Mood(mood));
        }
    }

    /// A lista dos computadores da minha conta mudou.
    pub fn set_linked(&self, linked: Option<Arc<Linked>>) {
        let badge = lock(&self.state).key.and_then(|key| Some(linked.as_ref()?.badge(&key.0)));
        *lock(&self.linked) = linked;
        if let Some(badge) = badge {
            self.ask(Ask::Badge(badge));
        }
    }

    /// A frase do meu perfil agora, e depois de uma queda.
    pub fn set_phrase(&self, phrase: &str) {
        let mut mine = lock(&self.phrase);
        if *mine != phrase {
            phrase.clone_into(&mut mine);
            drop(mine);
            self.ask(Ask::Phrase(phrase.to_owned()));
        }
    }

    /// O meu nome agora, e depois de uma queda. Um servidor antigo só o vê quando a ligação volta.
    pub fn set_name(&self, name: &str) {
        let mut mine = lock(&self.name);
        if *mine != name {
            name.clone_into(&mut mine);
            drop(mine);
            if self.with(|state| state.keeps && state.phase == Phase::Open) {
                self.ask(Ask::Name(name.to_owned()));
            }
        }
    }

    /// Manda o meu perfil aos meus outros computadores.
    pub fn keep(&self, likeness: Likeness) {
        self.look.fetch_max(likeness.at, Ordering::Relaxed);
        lock(&self.state).kept = Some(likeness.clone());
        self.ask(Ask::Keep(likeness));
    }

    /// Já apareço como no perfil mais novo, de `at`. Se o servidor esperava por isso, conto como é.
    pub fn catch_up(&self, at: u64) {
        self.look.fetch_max(at, Ordering::Relaxed);
        if std::mem::take(&mut lock(&self.state).is_behind) {
            let (name, phrase, mood) =
                (lock(&self.name).clone(), lock(&self.phrase).clone(), *lock(&self.mood));
            self.ask(Ask::Name(name));
            self.ask(Ask::Phrase(phrase));
            self.ask(Ask::Mood(mood));
        }
    }

    pub fn ask(&self, ask: Ask) {
        if let Ask::Say { ticket, post } = &ask {
            let mut state = lock(&self.state);
            state.version += 1;
            state.unsent.push((*ticket, post.clone()));
        }
        if let Ask::Voice { channel, ticket, doing } = &ask {
            lock(&self.state).voice = channel.map(|channel| (channel, ticket.clone(), *doing));
        }
        let _ = self.asks.send(ask);
        self.ring();
    }

    /// A pessoa saiu da busca: o que ela achou não volta com a próxima novidade.
    pub fn forget_found(&self) {
        let mut state = lock(&self.state);
        if state.found.take().is_some() {
            state.version += 1;
        }
    }

    /// A pessoa já guardou as senhas de reserva.
    pub fn forget_spare(&self) {
        let mut state = lock(&self.state);
        state.spare.clear();
        state.version += 1;
    }

    pub fn state(&self) -> State {
        lock(&self.state).clone()
    }

    /// Copia só se algo mudou desde `old`.
    pub fn refresh(&self, old: &mut State) {
        let state = lock(&self.state);
        if state.version != old.version {
            *old = state.clone();
        }
    }

    /// Lê sem copiar o histórico.
    pub fn with<T>(&self, read: impl FnOnce(&State) -> T) -> T {
        read(&lock(&self.state))
    }

    pub fn poll(&self) -> Option<Event> {
        lock(&self.events).try_recv().ok()
    }
}

struct Worker {
    address: Address,
    me: Key,
    name: Arc<Mutex<String>>,
    /// O nome com que me apresentei.
    told: String,
    code: Option<String>,
    asked: Receiver<Ask>,
    tells: Sender<Event>,
    state: Arc<Mutex<State>>,
    closed: Arc<AtomicBool>,
    bell: Arc<Mutex<Option<Bell>>>,
}

impl Worker {
    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Relaxed)
    }

    fn run(&mut self) {
        let mut tries = 0;
        while !self.is_closed() {
            let was_open = self.visit().unwrap_or_else(|_| self.was_open());
            if lock(&self.state).phase.is_over() {
                return;
            }
            tries = if was_open { 0 } else { tries + 1 };
            {
                let mut state = lock(&self.state);
                state.version += 1;
                state.phase = if state.server.is_empty() { Phase::Connecting } else { Phase::Lost };
                state.members.iter_mut().for_each(|member| member.online = false);
                state.voices.iter_mut().for_each(|voice| voice.people.clear());
                // Ao vivo, sem o servidor não chega mais nada.
                state.musics.retain(|(music, _)| !music.live);
                state.streams.clear();
            }
            let until = Instant::now() + Duration::from_secs(RETRY[tries.min(RETRY.len() - 1)]);
            while Instant::now() < until && !self.is_closed() {
                thread::sleep(Duration::from_millis(100));
            }
        }
    }

    fn was_open(&self) -> bool {
        lock(&self.state).phase == Phase::Open
    }

    fn visit(&mut self) -> Result<bool> {
        let known = lock(&self.state).key;
        let mut line = match connect(&self.address, &self.me, known) {
            Ok(line) => line,
            Err(error) => {
                let tls = error.downcast_ref::<io::Error>().and_then(io::Error::get_ref);
                let tls = tls.and_then(|error| error.downcast_ref::<rustls::Error>());
                if matches!(tls, Some(rustls::Error::InvalidCertificate(_))) && known.is_some() {
                    let mut state = lock(&self.state);
                    (state.phase, state.version) = (Phase::Changed, state.version + 1);
                }
                let mut state = lock(&self.state);
                (state.is_silent, state.version) = (true, state.version + 1);
                drop(state);
                return Err(error);
            }
        };
        {
            let mut state = lock(&self.state);
            (state.key, state.is_silent) = (Some(line.other), false);
        }
        *lock(&self.bell) = Some(line.bell());
        let purpose = Purpose::Talk { code: self.code.clone() };
        self.told = lock(&self.name).clone();
        let hello = hello(&self.me, line.other, self.told.clone(), purpose);
        {
            let mut state = lock(&self.state);
            (state.keeps, state.kept, state.is_behind) = (false, None, false);
            state.is_newest = false;
            state.musics.clear();
        }
        line.send(&hello)?;
        let (mut heard, mut pinged) = (Instant::now(), Instant::now());
        // Como apareço, se mudou depois da apresentação e antes de o servidor responder.
        let mut later = Vec::new();
        while !self.is_closed() {
            if self.was_open() {
                for ask in later.drain(..) {
                    line.send(&ask)?;
                }
            }
            loop {
                match self.asked.try_recv() {
                    // O que se escreve fora do ar espera em `unsent`.
                    Ok(ask) if self.was_open() || matches!(ask, Ask::Code(_)) => line.send(&ask)?,
                    Ok(ask @ (Ask::Mood(_) | Ask::Phrase(_) | Ask::Badge(_))) => later.push(ask),
                    Ok(_) => {}
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return Ok(true),
                }
            }
            match line.receive::<Tell>(TURN)? {
                Some(Packet::Message(tell)) => {
                    heard = Instant::now();
                    self.hear(tell, &mut line)?;
                    if lock(&self.state).phase.is_over() {
                        break;
                    }
                }
                Some(Packet::Data(_)) => {}
                None if heard.elapsed() > SILENCE => return Err("o servidor sumiu".into()),
                None => {}
            }
            if pinged.elapsed() > PING {
                pinged = Instant::now();
                line.send(&Ask::Ping)?;
            }
        }
        line.close();
        Ok(true)
    }

    fn hear(&mut self, tell: Tell, line: &mut Line) -> io::Result<()> {
        let mut state = lock(&self.state);
        // Chega duas vezes por segundo e não muda a tela: ninguém precisa copiar tudo de novo.
        if let Tell::Heard { voice, piece } = tell {
            if let (Some(stream), Some(piece)) = (state.streams.get(&voice), Piece::read(&piece)) {
                let mut stream = lock(stream);
                stream.extend(piece.0);
                let extra = stream.len().saturating_sub(MOST_HEARD);
                stream.drain(..extra);
            }
            return Ok(());
        }
        state.version += 1;
        match tell {
            Tell::Welcome { server, role, limits, channels, version } => {
                state.running = version;
                // Já serviu.
                self.code = None;
                (state.phase, state.server, state.role) = (Phase::Open, server, role);
                (state.limits, state.channels) = (Some(limits), channels);
                let name = lock(&self.name).clone();
                if state.keeps && !state.is_behind && name != self.told {
                    line.send(&Ask::Name(name))?;
                }
                // Do que estava aberto, pede de novo: algo pode ter mudado enquanto isso.
                let opened: Vec<_> = state.pages.keys().copied().collect();
                state.pages.clear();
                for channel in opened {
                    line.send(&Ask::History { channel, before: None })?;
                }
                for (ticket, post) in state.unsent.clone() {
                    line.send(&Ask::Say { ticket, post })?;
                }
                if let Some((channel, ticket, doing)) = state.voice.clone() {
                    line.send(&Ask::Voice { channel: Some(channel), ticket, doing })?;
                }
            }
            Tell::Kept(kept) => {
                if state.phase != Phase::Open {
                    let look = self.me.look().load(Ordering::Relaxed);
                    state.is_behind = kept.as_ref().is_some_and(|it| it.at > look);
                }
                (state.keeps, state.kept) = (true, kept);
            }
            Tell::Waiting { server } => (state.phase, state.server) = (Phase::Waiting, server),
            Tell::Refused(why) => state.phase = Phase::Refused(why),
            Tell::Elsewhere => state.phase = Phase::Elsewhere,
            Tell::Unlinked(roster) => {
                (state.phase, state.unlinked) = (Phase::Unlinked, Some(roster));
            }
            Tell::Members { members, waiting } => {
                let known = |key| state.waiting.iter().any(|it| it.key == key);
                for new in waiting.iter().filter(|it| !known(it.key)) {
                    let _ = self.tells.send(Event::Knocked(new.name.clone()));
                }
                (state.members, state.waiting) = (members, waiting);
            }
            Tell::Channels(channels) => {
                state.channels = channels;
                state.forget_closed();
            }
            Tell::Voices { all, relay } => {
                (state.voices, state.relay) = (all, relay);
                state.forget_closed();
            }
            Tell::Grades(grades) => state.grades = grades,
            Tell::Image(image) => state.image = image,
            Tell::Signs(signs) => state.signs = signs,
            Tell::Banned(banned) => state.banned = banned,
            Tell::Approval(on) => state.approval = Some(on),
            Tell::Rules(rules) => state.rules = Some(rules),
            Tell::Guarded { server } => (state.phase, state.server) = (Phase::Guarded, server),
            Tell::Spare(spare) => state.spare = spare,
            Tell::Log { all, more } => {
                let (known, has_more) = state.log.get_or_insert_default();
                known.retain(|old| all.iter().all(|new| new.id != old.id));
                known.extend(all);
                known.sort_by_key(|record| std::cmp::Reverse(record.id));
                // Pedir de novo os últimos não esconde que há outros antes.
                *has_more = more;
            }
            Tell::Carried { channel, by, keep } => {
                let _ = self.tells.send(Event::Carried(channel, by, keep));
            }
            Tell::Expelled { by } => {
                let _ = self.tells.send(Event::Expelled(by));
            }
            Tell::Pinned { id, channel, on } => {
                state.copies(id, channel).for_each(|said| said.pinned = on);
                // Quem está vendo a lista a recebe de novo.
                if state.pins.contains_key(&channel) {
                    line.send(&Ask::Pins { channel })?;
                }
            }
            Tell::Pins { channel, all } => {
                let all = all.into_iter().filter_map(|said| said.proven(line.other));
                state.pins.insert(channel, all.collect());
            }
            Tell::Reacted { id, channel, all } => {
                state.copies(id, channel).for_each(|said| said.reactions.clone_from(&all));
            }
            Tell::Tallied { id, channel, tally } => {
                state.copies(id, channel).for_each(|said| said.tally = Some(tally.clone()));
            }
            Tell::Sounds(all) => state.sounds = all,
            Tell::Categories(all) => state.categories = all,
            Tell::Played { id, by } => {
                let _ = self.tells.send(Event::Played(id, by));
            }
            Tell::Circles(all) => {
                let is_new =
                    |new: &&Proposal| state.circles.proposals.iter().all(|old| old.id != new.id);
                for new in all.proposals.iter().filter(is_new) {
                    let _ = self.tells.send(Event::Proposed(Box::new(new.clone())));
                }
                state.circles = all;
            }
            Tell::Reports(all) => {
                let newest = state.reports.iter().map(|it| it.id).max();
                for new in all.iter().filter(|it| newest.is_some_and(|newest| it.id > newest)) {
                    let _ = self.tells.send(Event::Reported(Box::new(new.clone())));
                }
                state.reports = all;
            }
            Tell::Invites(all) => state.invites = all,
            Tell::Rest(rest) => {
                // Vem logo depois das boas-vindas, e só de quem conhece tudo isto.
                (state.rest, state.is_newest) = (rest, true);
            }
            Tell::Musics(all) => {
                let now = Instant::now();
                state.musics = all.into_iter().map(|music| (music, now)).collect();
                let State { musics, streams, .. } = &mut *state;
                let lives = |voice: i64| musics.iter().any(|(it, _)| it.live && it.voice == voice);
                streams.retain(|voice, _| lives(*voice));
                for (music, _) in musics.iter().filter(|(it, _)| it.live) {
                    streams.entry(music.voice).or_default();
                }
            }
            // De outro computador meu.
            Tell::Typing { who, .. } if who == self.me.public() => {}
            Tell::Typing { channel, who } => {
                let now = Instant::now();
                state.typing.retain(|(at, key, since)| {
                    (*at, *key) != (channel, who) && since.elapsed() < TYPING
                });
                state.typing.push((channel, who, now));
            }
            Tell::Renamed { server } => state.server = server,
            Tell::YourRole(role) => state.role = role,
            Tell::Said { said, ticket } => {
                state.unsent.retain(|(waiting, _)| Some(*waiting) != ticket);
                // O que não tem a assinatura de quem diz ter escrito não aparece.
                let Some(said) = said.proven(line.other) else { return Ok(()) };
                let channel = said.post.channel;
                state.typing.retain(|(at, key, _)| (*at, *key) != (channel, said.author));
                let talks = state.voices.iter_mut().filter_map(|voice| voice.talk.as_mut());
                let mut talks: Vec<_> = talks.filter(|it| it.id == channel).collect();
                if let Some(channel) = talks.pop() {
                    channel.last = channel.last.max(said.id);
                } else if let Some(channel) = state.channels.iter_mut().find(|it| it.id == channel)
                {
                    channel.last = channel.last.max(said.id);
                }
                if let Some(limits) = &mut state.limits {
                    limits.used += said.post.files.iter().map(|file| file.size).sum::<u64>();
                }
                if said.author != self.me.public() {
                    let _ = self.tells.send(Event::Said(Box::new(said.clone())));
                }
                if let Some(pages) = state.pages.get_mut(&channel).filter(|it| it.ready)
                    && pages.all.iter().all(|old| old.id != said.id)
                {
                    pages.all.push(said);
                }
            }
            Tell::Page { channel, all, more } => {
                let all = all.into_iter().filter_map(|said| said.proven(line.other));
                let mut all: Vec<_> = all.collect();
                let pages = state.pages.entry(channel).or_default();
                all.retain(|new| pages.all.iter().all(|old| old.id != new.id));
                pages.all.splice(0..0, all);
                pages.all.sort_by_key(|said| said.id);
                (pages.more, pages.ready) = (more, true);
            }
            Tell::Counted { channel, after, before, count } => {
                state.counted.insert(channel, (after, before, count));
            }
            Tell::Found { text, all } => {
                let all = all.into_iter().filter_map(|said| said.proven(line.other));
                state.found = Some((text, all.collect()));
            }
            Tell::Previewed { id, channel, preview } => {
                let pages = state.pages.get_mut(&channel);
                let said = pages.and_then(|it| it.all.iter_mut().find(|said| said.id == id));
                if let Some(said) = said {
                    let of = said.post.signature.as_str();
                    said.preview =
                        Some(preview).filter(|it| it.is_from(said.author, line.other, of));
                }
            }
            Tell::Edited { id, channel, edit } => {
                for said in state.copies(id, channel) {
                    said.change(&edit, line.other);
                }
                if state.edits.as_ref().is_some_and(|(of, _)| *of == id) {
                    line.send(&Ask::Edits { id })?;
                }
            }
            Tell::Edits { id, all } => state.edits = Some((id, all)),
            Tell::Deleted { id, channel } => {
                if let Some(pages) = state.pages.get_mut(&channel) {
                    pages.all.retain(|said| said.id != id);
                }
                if let Some((_, found)) = &mut state.found {
                    found.retain(|said| said.id != id);
                }
                if let Some(pins) = state.pins.get_mut(&channel) {
                    pins.retain(|said| said.id != id);
                }
                // Quem a respondia fica sem ela.
                let all = state.pages.get_mut(&channel).into_iter().flat_map(|it| &mut it.all);
                for said in all.filter(|said| said.quoted.as_ref().is_some_and(|it| it.id == id)) {
                    said.quoted = None;
                }
            }
            Tell::Sorry { why, ticket } => {
                state.unsent.retain(|(waiting, _)| Some(*waiting) != ticket);
                // Até a 0.13.0, o servidor respondia assim ao sinal de vida de quem ainda espera.
                if matches!(state.phase, Phase::Open | Phase::Guarded) {
                    let _ = self.tells.send(Event::Trouble(why));
                }
            }
            Tell::Heard { .. } | Tell::Ready { .. } | Tell::Done | Tell::Pong => {}
        }
        Ok(())
    }
}

fn hex(hash: &[u8]) -> String {
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Lê até encher `buffer`, ou até o arquivo acabar.
fn fill(file: &mut impl Read, buffer: &mut [u8]) -> io::Result<usize> {
    let mut len = 0;
    while len < buffer.len() {
        match file.read(&mut buffer[len..]) {
            Ok(0) => break,
            Ok(more) => len += more,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
    Ok(len)
}

fn hello(me: &Key, server: PublicKey, name: String, purpose: Purpose) -> Hello {
    let (level, device) = (Hello::LEVEL, me.device().to_owned());
    let (mood, phrase) = (*lock(me.mood()), lock(me.phrase()).clone());
    let badge = lock(me.linked()).as_ref().map(|linked| linked.badge(&server.0));
    Hello {
        version: VERSION,
        name,
        purpose,
        voice: true,
        moves: true,
        level,
        device,
        mood,
        phrase,
        badge,
        look: me.look().load(Ordering::Relaxed),
        session: me.session().to_owned(),
    }
}

fn begin(
    (address, me, known): (&Address, &Key, PublicKey),
    purpose: Purpose,
) -> Result<(Line, u64)> {
    let mut line = connect(address, me, Some(known))?;
    line.send(&hello(me, line.other, String::new(), purpose))?;
    match line.wait::<Tell>(ANSWER)? {
        Packet::Message(Tell::Ready { from }) => Ok((line, from)),
        Packet::Message(Tell::Sorry { why, .. }) => Err(format!("{why:?}").into()),
        _ => Err("o servidor não aceitou o arquivo".into()),
    }
}

/// Manda um arquivo, para depois citá-lo em uma mensagem. Roda na thread de quem chama. `on_step`
/// recebe quanto já foi, de 0 a 1, e devolve falso para desistir.
///
/// # Errors
/// Quando o arquivo não abre, o servidor não aceita ou a ligação cai.
pub fn upload(
    place: (&Address, &Key, PublicKey),
    path: &Path,
    name: String,
    mut on_step: impl FnMut(f32) -> bool,
) -> Result<Attached> {
    let mut file = File::open(path)?;
    let mut buffer = vec![0; PIECE];
    let (mut context, mut size) = (Context::new(&SHA256), 0_u64);
    loop {
        let len = fill(&mut file, &mut buffer)?;
        if len == 0 {
            break;
        }
        context.update(&buffer[..len]);
        size += len as u64;
    }
    let sha256 = hex(context.finish().as_ref());
    let purpose = Purpose::Upload { sha256: sha256.clone(), size };
    let (mut line, mut at) = begin(place, purpose)?;
    if at < size {
        file.seek(SeekFrom::Start(at))?;
        while at < size {
            let len = fill(&mut file, &mut buffer)?;
            if len == 0 {
                return Err("o arquivo mudou no caminho".into());
            }
            line.send_data(&buffer[..len])?;
            at += len as u64;
            #[allow(clippy::cast_precision_loss)]
            if !on_step(at as f32 / size as f32) {
                return Err("desistência".into());
            }
        }
        // Conferir e gravar um arquivo grande leva um tempo.
        match line.wait::<Tell>(6 * ANSWER)? {
            Packet::Message(Tell::Done) => {}
            _ => return Err("o arquivo não chegou inteiro".into()),
        }
    }
    line.close();
    Ok(Attached { sha256, name, size })
}

/// Manda algo pequeno, como uma foto de perfil. Devolve o resumo.
///
/// # Errors
/// Quando o servidor não aceita ou a ligação cai.
pub fn upload_bytes(place: (&Address, &Key, PublicKey), data: &[u8]) -> Result<String> {
    let (hash, size) = (sha256(data), data.len() as u64);
    let (mut line, at) = begin(place, Purpose::Upload { sha256: hash.clone(), size })?;
    if at < size {
        for piece in data[usize::try_from(at)?..].chunks(PIECE) {
            line.send_data(piece)?;
        }
        let Packet::Message(Tell::Done) = line.wait::<Tell>(ANSWER)? else {
            return Err("não chegou inteiro".into());
        };
    }
    line.close();
    Ok(hash)
}

/// Recebe algo pequeno, de até `most` bytes.
///
/// # Errors
/// Quando não existe mais, é grande demais ou não confere.
pub fn fetch(place: (&Address, &Key, PublicKey), hash: &str, most: u64) -> Result<Vec<u8>> {
    let (mut line, _) = begin(place, Purpose::Download { sha256: hash.to_owned(), from: 0 })?;
    let mut all = Vec::new();
    while sha256(&all) != hash {
        let Packet::Data(data) = line.wait::<Tell>(ANSWER)? else {
            return Err("não existe mais".into());
        };
        all.extend(data);
        if all.len() as u64 > most {
            return Err("grande demais".into());
        }
    }
    line.close();
    Ok(all)
}

/// Recebe um arquivo em `path`. O que já veio de outra vez não vem de novo.
///
/// # Errors
/// Quando não há onde gravar, a ligação cai ou o conteúdo não confere.
pub fn download(
    place: (&Address, &Key, PublicKey),
    file: &Attached,
    path: &Path,
    mut on_step: impl FnMut(f32) -> bool,
) -> Result<()> {
    let mut partial = path.as_os_str().to_owned();
    partial.push(".parte");
    let mut out =
        OpenOptions::new().create(true).truncate(false).read(true).write(true).open(&partial)?;
    let (mut context, mut at, mut buffer) = (Context::new(&SHA256), 0_u64, vec![0; PIECE]);
    loop {
        let len = fill(&mut out, &mut buffer)?;
        if len == 0 || at + len as u64 > file.size {
            break;
        }
        context.update(&buffer[..len]);
        at += len as u64;
    }
    out.set_len(at)?;
    out.seek(SeekFrom::Start(at))?;
    if at < file.size {
        let purpose = Purpose::Download { sha256: file.sha256.clone(), from: at };
        let (mut line, _) = begin(place, purpose)?;
        while at < file.size {
            let Packet::Data(data) = line.wait::<Tell>(ANSWER)? else {
                return Err("o arquivo não existe mais".into());
            };
            context.update(&data);
            out.write_all(&data)?;
            at += data.len() as u64;
            #[allow(clippy::cast_precision_loss)]
            if at > file.size || !on_step(at as f32 / file.size as f32) {
                return Err("desistência".into());
            }
        }
        line.close();
    }
    out.sync_all()?;
    drop(out);
    if hex(context.finish().as_ref()) != file.sha256 {
        std::fs::remove_file(&partial)?;
        return Err("o arquivo chegou estragado".into());
    }
    std::fs::rename(&partial, path)?;
    Ok(())
}
