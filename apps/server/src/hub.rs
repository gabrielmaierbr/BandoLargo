//! Quem está ligado agora, e o que cada um pode pedir.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use bandolargo_hub::{
    Ask, Bell, Channel, Face, Limits, LinkPreview, Post, Result, Role, Setup, Switch, Tell,
    Trouble, clean_title,
};
use bandolargo_protocol::{PublicKey, clean_name, clean_text, group_letters, random_secret};

use crate::Flag;
use crate::files::{Files, is_hash};
use crate::store::{Standing, Store};

/// Um arquivo mandado e ainda não citado espera por este tempo.
const PATIENCE: u64 = 3600 * 1000;
const MOST_CHANNELS: usize = 50;
/// Quantos podem esperar ao mesmo tempo. Sem limite, um estranho encheria o banco.
const MOST_WAITING: usize = 100;
/// Diferença aceita entre o relógio de quem escreve e o do servidor.
const CLOCKS: u64 = 24 * 3600 * 1000;

const NAME: &str = "nome";
const CODE: &str = "codigo";

const MOST_VOICES: usize = 20;
/// Os canais de voz do começo já foram criados. Apagados todos, não voltam.
const VOICES: &str = "voz";

/// Alguém ligado, em um programa.
pub struct Seat {
    pub key: PublicKey,
    pub out: SyncSender<Tell>,
    pub bell: Bell,
    /// Entende os canais de voz.
    pub knows_voice: bool,
    /// O canal de voz em que está.
    pub voice: Option<i64>,
}

/// De onde vem um pacote do repasse: a porta daqui em que chegou, e o endereço.
pub type Origin = (usize, SocketAddr);

pub struct Hub {
    pub store: Mutex<Store>,
    pub files: Files,
    pub key: PublicKey,
    pub limits: Limits,
    /// O que ainda está chegando, para dois arquivos não passarem juntos do limite.
    pub arriving: Mutex<u64>,
    pub is_closed: Flag,
    approval: bool,
    /// `None` quando quem hospeda não quer.
    pub switch: Option<Mutex<Switch<Origin>>>,
    seats: Mutex<HashMap<u64, Seat>>,
}

pub fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Milésimos desde 1970.
pub fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    u64::try_from(now.as_millis()).unwrap_or_default()
}

/// A resposta a um pedido: o motivo da recusa, ou nada.
type Answer = std::result::Result<(), Trouble>;

fn broken(error: rusqlite::Error) -> Trouble {
    use rusqlite::ErrorCode::ConstraintViolation;
    if error.sqlite_error_code() == Some(ConstraintViolation) {
        // Um canal ou arquivo que sumiu enquanto a pessoa escrevia.
        return Trouble::Gone;
    }
    eprintln!("banco de dados: {error}");
    Trouble::Broken
}

impl Hub {
    pub fn open(folder: &Path, setup: &Setup) -> Result<Self> {
        let store = Store::open(&folder.join("servidor.db"))?;
        if store.fact(NAME)?.is_none() {
            store.set_fact(NAME, &setup.name)?;
        }
        if store.channels()?.is_empty() {
            store.add_channel("geral")?;
        }
        if store.fact(VOICES)?.is_none() {
            store.add_voice("voz", &random_secret()?, &random_secret()?)?;
            store.set_fact(VOICES, "1")?;
        }
        // Só na primeira vez: depois, a posse pode ter passado a outra pessoa.
        if let Some(owner) = setup.owner.filter(|_| !store.has_owner().unwrap_or(true)) {
            store.place(owner, "", Standing::In(Role::Owner), now())?;
        }
        if setup.owner.is_some() || store.has_owner()? {
            store.set_fact(CODE, "")?;
        } else if store.fact(CODE)?.is_none_or(|code| code.is_empty()) {
            store.set_fact(CODE, &group_letters(&bandolargo_hub::Key::random_seed()?, 4))?;
        }
        Ok(Self {
            store: Mutex::new(store),
            files: Files::open(folder)?,
            key: setup.key().ok_or("sem chave")?.public(),
            limits: setup.limits(),
            arriving: Mutex::new(0),
            is_closed: Flag::new(false),
            approval: setup.approval,
            switch: setup.relay.then(Mutex::default),
            seats: Mutex::default(),
        })
    }

    /// O código que faz de alguém o dono, enquanto não há um.
    pub fn code(&self) -> Option<String> {
        lock(&self.store).fact(CODE).ok().flatten().filter(|code| !code.is_empty())
    }

    pub fn name(&self) -> String {
        lock(&self.store).fact(NAME).ok().flatten().unwrap_or_default()
    }

    /// Alguém chegou. Diz em que pé está, já contando com o código.
    pub fn greet(
        &self,
        key: PublicKey,
        name: &str,
        code: Option<&str>,
    ) -> std::result::Result<Standing, Trouble> {
        let name = clean_name(name);
        let store = lock(&self.store);
        let known = store.standing(key).map_err(broken)?;
        let plain = |code: &str| {
            let letters = code.chars().filter(char::is_ascii_alphanumeric);
            letters.collect::<String>().to_ascii_uppercase()
        };
        let right = store.fact(CODE).map_err(broken)?.filter(|code| !code.is_empty());
        let has_code = right.is_some_and(|right| code.is_some_and(|it| plain(it) == plain(&right)));
        let standing = if has_code {
            Standing::In(Role::Owner)
        } else if let Some(known) = known {
            known
        } else if !self.approval && store.has_owner().map_err(broken)? {
            Standing::In(Role::Member)
        } else if store.members(true).map_err(broken)?.len() >= MOST_WAITING {
            return Err(Trouble::Full);
        } else {
            Standing::Waiting
        };
        store.place(key, &name, standing, now()).map_err(broken)?;
        if has_code {
            store.set_fact(CODE, "").map_err(broken)?;
        }
        Ok(standing)
    }

    pub fn role(&self, key: PublicKey) -> Option<Role> {
        match lock(&self.store).standing(key) {
            Ok(Some(Standing::In(role))) => Some(role),
            _ => None,
        }
    }

    pub fn sit(&self, id: u64, seat: Seat) {
        let key = seat.key;
        lock(&self.seats).insert(id, seat);
        self.show_members();
        self.show_voices(|other| other == key);
    }

    pub fn stand(&self, id: u64) {
        let seat = lock(&self.seats).remove(&id);
        if let Some(seat) = seat {
            self.show_members();
            // A conversa dele pode continuar sem o servidor, e o repasse também, por um tempo.
            if seat.voice.is_some() {
                self.show_voices(|_| true);
            }
        }
    }

    /// Manda a quem `wants`. Quem não acompanha é desligado, e volta sozinho.
    fn tell(&self, tell: &Tell, wants: impl Fn(PublicKey) -> bool) {
        lock(&self.seats).retain(|_, seat| {
            let is_new = matches!(tell, Tell::Voices { .. } | Tell::Previewed { .. });
            let is_known = seat.knows_voice || !is_new;
            if !is_known || !wants(seat.key) {
                return true;
            }
            let is_full = matches!(seat.out.try_send(tell.clone()), Err(TrySendError::Full(_)));
            seat.bell.ring();
            !is_full
        });
    }

    fn tell_all(&self, tell: &Tell) {
        let inside: Vec<_> = self.inside().into_iter().map(|(key, _)| key).collect();
        self.tell(tell, |key| inside.contains(&key));
    }

    fn inside(&self) -> Vec<(PublicKey, Role)> {
        let members = lock(&self.store).members(false).unwrap_or_default();
        members.into_iter().map(|member| (member.key, member.role)).collect()
    }

    pub fn show_members(&self) {
        let (mut members, waiting) = {
            let store = lock(&self.store);
            let read = |waiting| store.members(waiting).unwrap_or_default();
            (read(false), read(true))
        };
        let online: Vec<_> = lock(&self.seats).values().map(|seat| seat.key).collect();
        for member in &mut members {
            member.online = online.contains(&member.key);
        }
        // Só quem pode aceitar fica sabendo de quem espera.
        let role = |key| members.iter().find(|it| it.key == key).map(|it| it.role);
        let full = Tell::Members { members: members.clone(), waiting };
        self.tell(&full, |key| role(key) >= Some(Role::Admin));
        let usual = Tell::Members { members: members.clone(), waiting: Vec::new() };
        self.tell(&usual, |key| role(key) == Some(Role::Member));
    }

    pub fn welcome(&self, role: Role) -> std::result::Result<Tell, Trouble> {
        let server = self.name();
        let store = lock(&self.store);
        let limits = Limits { used: store.used().map_err(broken)?, ..self.limits };
        let channels = store.channels().map_err(broken)?;
        let version = env!("CARGO_PKG_VERSION").to_owned();
        Ok(Tell::Welcome { server, role, limits, channels, version })
    }

    fn show_channels(&self) -> Answer {
        let channels = lock(&self.store).channels().map_err(broken)?;
        self.tell_all(&Tell::Channels(channels));
        Ok(())
    }

    /// Os canais de voz e quem está neles, a quem está dentro e `wants`.
    fn show_voices(&self, wants: impl Fn(PublicKey) -> bool) {
        let mut all = lock(&self.store).voices().unwrap_or_default();
        for seat in lock(&self.seats).values() {
            let voice = all.iter_mut().find(|voice| Some(voice.id) == seat.voice);
            if let Some(voice) = voice.filter(|voice| !voice.people.contains(&seat.key)) {
                voice.people.push(seat.key);
            }
        }
        // A ordem não muda a cada aviso.
        all.iter_mut().for_each(|voice| voice.people.sort_unstable_by_key(|key| key.0));
        let inside: Vec<_> = self.inside().into_iter().map(|(key, _)| key).collect();
        let tell = Tell::Voices { all, relay: self.switch.is_some() };
        self.tell(&tell, |key| wants(key) && inside.contains(&key));
    }

    /// Alguém deixou de ser membro: o que ele sabia dos canais de voz não serve mais.
    fn shut_out(&self, key: PublicKey) {
        if let Some(switch) = &self.switch {
            lock(switch).dismiss_all(key);
        }
        let store = lock(&self.store);
        let _ = store.set_face(key, None);
        for voice in store.voices().unwrap_or_default() {
            if let Ok(secret) = random_secret() {
                let _ = store.set_voice_secret(voice.id, &secret);
            }
        }
        drop(store);
        self.show_voices(|other| other != key);
    }

    fn voice(&self, (id, key): (u64, PublicKey), channel: Option<i64>, ticket: &str) -> Answer {
        let known = lock(&self.store).voices().map_err(broken)?;
        if channel.is_some_and(|id| known.iter().all(|voice| voice.id != id)) {
            return Err(Trouble::Gone);
        }
        if let (Some(switch), Ok(ticket)) = (&self.switch, ticket.parse()) {
            match channel {
                Some(room) => lock(switch).admit(ticket, key, room, Instant::now()),
                None => lock(switch).dismiss(ticket),
            }
        }
        if let Some(seat) = lock(&self.seats).get_mut(&id) {
            seat.voice = channel;
        }
        self.show_voices(|_| true);
        Ok(())
    }

    fn face(&self, key: PublicKey, face: Option<Face>) -> Answer {
        let store = lock(&self.store);
        if let Some(Face { still, motion }) = &face {
            let parts = [(Some(still), Face::MOST_STILL), (motion.as_ref(), Face::MOST_MOTION)];
            for (hash, most) in parts.into_iter().filter_map(|(hash, most)| Some((hash?, most))) {
                match store.has_file(hash).map_err(broken)? {
                    Some(size) if size <= most => {}
                    Some(_) => return Err(Trouble::TooBig),
                    None => return Err(Trouble::Gone),
                }
            }
        }
        store.set_face(key, face.as_ref()).map_err(broken)?;
        drop(store);
        self.show_members();
        self.drop_loose();
        Ok(())
    }

    fn preview(&self, key: PublicKey, of: &str, preview: LinkPreview) -> Answer {
        let store = lock(&self.store);
        // Apagada enquanto a página abria.
        let Some((id, channel, text)) = store.signed_by(key, of).map_err(broken)? else {
            return Ok(());
        };
        let is_right = text.contains(&preview.link)
            && !preview.link.is_empty()
            && preview.title.chars().count() <= LinkPreview::MOST_TITLE
            && preview.is_from(key, self.key, of);
        if !is_right {
            return Err(Trouble::NotAllowed);
        }
        if let Some(picture) = &preview.picture {
            match store.has_file(picture).map_err(broken)? {
                Some(size) if size <= LinkPreview::MOST_PICTURE => {}
                Some(_) => return Err(Trouble::TooBig),
                None => return Err(Trouble::Gone),
            }
        }
        let is_first = store.set_preview(id, &preview).map_err(broken)?;
        drop(store);
        if is_first {
            self.tell_all(&Tell::Previewed { id, channel, preview });
        }
        Ok(())
    }

    /// Desliga todos os programas desta pessoa, para ela chegar de novo em outra situação.
    fn reseat(&self, key: PublicKey) {
        lock(&self.seats).retain(|_, seat| {
            seat.bell.ring();
            seat.key != key
        });
    }

    /// Depois de apagar mensagens, some com os arquivos que só elas citavam.
    fn drop_loose(&self) {
        let loose = lock(&self.store).drop_loose_files(now(), PATIENCE).unwrap_or_default();
        loose.iter().for_each(|sha256| self.files.delete(sha256));
    }

    fn tell_deleted(&self, all: Vec<(i64, i64)>) {
        for (id, channel) in all {
            self.tell_all(&Tell::Deleted { id, channel });
        }
        self.drop_loose();
    }

    pub fn sweep(&self) {
        let expired = lock(&self.store).expire(now()).unwrap_or_default();
        self.tell_deleted(expired);
        self.files.sweep();
    }

    /// Atende quem está dentro. `reply` vai só para quem pediu.
    pub fn answer(
        &self,
        (id, key): (u64, PublicKey),
        ask: Ask,
        reply: &mut dyn FnMut(Tell),
    ) -> Answer {
        let seat = id;
        let role = self.role(key).ok_or(Trouble::NotAllowed)?;
        let needs = |least: Role| if role >= least { Ok(()) } else { Err(Trouble::NotAllowed) };
        match ask {
            Ask::Say { ticket, post } => self.say(key, ticket, post, reply)?,
            Ask::History { channel, before } => {
                let page = lock(&self.store).page(channel, before);
                let (all, more) = page.map_err(broken)?;
                reply(Tell::Page { channel, all, more });
            }
            Ask::Search { text } => {
                let all = lock(&self.store).search(&text).map_err(broken)?;
                reply(Tell::Found { text, all });
            }
            Ask::Delete { id } => {
                let whose = lock(&self.store).whose(id).map_err(broken)?;
                let (author, channel) = whose.ok_or(Trouble::Gone)?;
                if author != key {
                    needs(Role::Admin)?;
                }
                lock(&self.store).delete(id).map_err(broken)?;
                self.tell_deleted(vec![(id, channel)]);
            }
            Ask::Admit { key, yes } => {
                needs(Role::Admin)?;
                let store = lock(&self.store);
                if store.standing(key).map_err(broken)? != Some(Standing::Waiting) {
                    return Err(Trouble::Gone);
                }
                if yes {
                    store.place(key, "", Standing::In(Role::Member), now()).map_err(broken)?;
                } else {
                    store.forget_member(key).map_err(broken)?;
                }
                drop(store);
                if yes {
                    let welcome = self.welcome(Role::Member)?;
                    self.tell(&welcome, |other| other == key);
                    self.show_voices(|other| other == key);
                } else {
                    let no = Tell::Refused(bandolargo_hub::Refusal::No);
                    self.tell(&no, |other| other == key);
                    self.reseat(key);
                }
                self.show_members();
            }
            Ask::SetRole { key: other, role } => {
                needs(Role::Owner)?;
                if other == key || self.role(other).is_none() {
                    return Err(Trouble::NotAllowed);
                }
                let mut store = lock(&self.store);
                if role == Role::Owner {
                    // Há sempre um só. Quem passa a posse continua na administração.
                    store.give(key, other).map_err(broken)?;
                } else {
                    store.place(other, "", Standing::In(role), now()).map_err(broken)?;
                }
                drop(store);
                self.tell(&Tell::YourRole(role), |it| it == other);
                if role == Role::Owner {
                    self.tell(&Tell::YourRole(Role::Admin), |it| it == key);
                }
                self.show_members();
            }
            Ask::Ban { key: other, on } => {
                needs(Role::Admin)?;
                // Ninguém tira quem manda tanto quanto ele.
                if self.role(other).is_some_and(|theirs| theirs >= role) || other == key {
                    return Err(Trouble::NotAllowed);
                }
                if on {
                    let store = lock(&self.store);
                    store.place(other, "", Standing::Banned, now()).map_err(broken)?;
                    drop(store);
                    let out = Tell::Refused(bandolargo_hub::Refusal::Banned);
                    self.tell(&out, |key| key == other);
                    self.reseat(other);
                    self.shut_out(other);
                } else {
                    lock(&self.store).forget_member(other).map_err(broken)?;
                }
                self.show_members();
            }
            Ask::NewChannel { name } => {
                needs(Role::Admin)?;
                let name = title(&name)?;
                let store = lock(&self.store);
                if store.channels().map_err(broken)?.len() >= MOST_CHANNELS {
                    return Err(Trouble::Full);
                }
                store.add_channel(&name).map_err(broken)?;
                drop(store);
                self.show_channels()?;
            }
            Ask::ChangeChannel(channel) => {
                needs(Role::Admin)?;
                let keep_days = channel.keep_days.map(|days| days.clamp(1, 3650));
                let channel = Channel { name: title(&channel.name)?, keep_days, ..channel };
                if !lock(&self.store).change_channel(&channel).map_err(broken)? {
                    return Err(Trouble::Gone);
                }
                self.show_channels()?;
                self.sweep();
            }
            Ask::DropChannel { id } => {
                needs(Role::Admin)?;
                let store = lock(&self.store);
                // Sem nenhum, não haveria onde conversar.
                if store.channels().map_err(broken)?.len() < 2 {
                    return Err(Trouble::NotAllowed);
                }
                store.drop_channel(id).map_err(broken)?;
                drop(store);
                self.show_channels()?;
                self.drop_loose();
            }
            Ask::RenameServer { name } => {
                needs(Role::Owner)?;
                let server = title(&name)?;
                lock(&self.store).set_fact(NAME, &server).map_err(broken)?;
                self.tell_all(&Tell::Renamed { server });
            }
            Ask::Leave { erase } => {
                // O dono sair deixaria o servidor sem ninguém para cuidar dele.
                if role == Role::Owner {
                    return Err(Trouble::NotAllowed);
                }
                let store = lock(&self.store);
                let gone = if erase { store.erase(key).map_err(broken)? } else { Vec::new() };
                store.forget_member(key).map_err(broken)?;
                drop(store);
                self.tell_deleted(gone);
                self.reseat(key);
                self.shut_out(key);
                self.show_members();
            }
            Ask::NewVoice { name } => {
                needs(Role::Admin)?;
                let name = title(&name)?;
                let store = lock(&self.store);
                if store.voices().map_err(broken)?.len() >= MOST_VOICES {
                    return Err(Trouble::Full);
                }
                let secret = || random_secret().map_err(|_| Trouble::Broken);
                store.add_voice(&name, &secret()?, &secret()?).map_err(broken)?;
                drop(store);
                self.show_voices(|_| true);
            }
            Ask::DropVoice { id } => {
                needs(Role::Admin)?;
                if !lock(&self.store).drop_voice(id).map_err(broken)? {
                    return Err(Trouble::Gone);
                }
                self.show_voices(|_| true);
            }
            Ask::Voice { channel, ticket } => self.voice((seat, key), channel, &ticket)?,
            Ask::Face(face) => self.face(key, face)?,
            Ask::Preview { of, preview } => self.preview(key, &of, preview)?,
            Ask::Ping => reply(Tell::Pong),
        }
        Ok(())
    }

    fn say(&self, key: PublicKey, ticket: u64, post: Post, reply: &mut dyn FnMut(Tell)) -> Answer {
        let now = now();
        let is_clean = clean_text(&post.text) == post.text;
        let is_empty = post.text.is_empty() && post.files.is_empty();
        let has_files = post.files.len() <= Post::MOST_FILES
            && post.files.iter().all(|file| is_hash(&file.sha256) && file.name.len() < 512);
        let is_now = post.at.abs_diff(now) < CLOCKS;
        if !is_clean || is_empty || !has_files || !is_now || !post.is_from(key, self.key) {
            return Err(Trouble::NotAllowed);
        }
        let mut store = lock(&self.store);
        for file in &post.files {
            // O tamanho também foi assinado: precisa ser o de verdade.
            if store.has_file(&file.sha256).map_err(broken)? != Some(file.size) {
                return Err(Trouble::Gone);
            }
        }
        let members = store.members(false).map_err(broken)?;
        let name = members.into_iter().find(|it| it.key == key).map(|it| it.name);
        let (said, is_new) =
            store.say(key, &name.unwrap_or_default(), &post, now).map_err(broken)?;
        drop(store);
        reply(Tell::Said { said: said.clone(), ticket: Some(ticket) });
        if is_new {
            // Quem escreveu recebe de novo, sem o bilhete: vale para os outros programas dele.
            self.tell_all(&Tell::Said { said, ticket: None });
        }
        Ok(())
    }

    /// Desliga todos, e quem chegar.
    pub fn close(&self) {
        self.is_closed.store(true, Ordering::Relaxed);
        lock(&self.seats).values().for_each(|seat| seat.bell.ring());
    }

    pub fn closing(&self) -> bool {
        self.is_closed.load(Ordering::Relaxed)
    }
}

fn title(name: &str) -> std::result::Result<String, Trouble> {
    Some(clean_title(name)).filter(|name| !name.is_empty()).ok_or(Trouble::NotAllowed)
}
