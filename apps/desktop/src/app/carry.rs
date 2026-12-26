//! Leva o perfil para outro computador: ID, nome, foto, amigos, bloqueios e salas.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use iced::{Task, clipboard};
use nekoyobu_network::{Identity, PublicKey, Roster, clean_name, code, pack, unpack};
use nekoyobu_storage::pin::{self, Carried};
use nekoyobu_storage::{
    Folder, Friend, KnownPerson, Links, SavedRoom, SavedServer, Settings, Stamp, Store, place,
    profiles,
};
use serde::{Deserialize, Serialize};

use super::alerts::Topic;
use super::looks::{self, Looks};
use super::{App, Message, Stage, blocked, dialog, in_background};
use crate::portraits::Made;
use crate::stickers;

/// Como termina o nome do arquivo. O outro nome também abre.
const KIND: &str = brand::NOW.file;
/// Muito acima de qualquer perfil, com a foto animada.
const MOST: u64 = 32 * 1024 * 1024;
/// Quanto vai da coleção de stickers.
const STICKERS: usize = 10 * 1024 * 1024;

#[derive(Debug, Clone)]
pub enum CarryMessage {
    Export,
    /// Dá um nome ao computador que vai ser vinculado.
    Link,
    Name(String),
    /// Salva o arquivo que o vincula.
    Make,
    /// Pergunta antes de desvincular este, ou desiste.
    AskUnlink(Option<PublicKey>),
    Unlink(PublicKey),
    /// Salvo, com o código que o abre. `None` se não deu.
    Saved(Option<String>),
    Copy,
    Import,
    /// O arquivo escolhido. `None` se não deu para ler.
    Read(Option<Arc<Vec<u8>>>),
    Code(String),
    Open,
    Close,
}

/// Em que pé está.
#[derive(Debug, Clone, Default)]
pub enum Carry {
    #[default]
    Idle,
    Naming(String),
    Saved {
        code: String,
        copied: Option<Instant>,
        /// Vincula um computador. Senão, é uma cópia da conta.
        links: bool,
    },
    Opening {
        file: Arc<Vec<u8>>,
        code: String,
        is_wrong: bool,
    },
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Luggage {
    /// O segredo da identidade, em hexadecimal.
    secret: String,
    nickname: String,
    phrase: String,
    mood: String,
    mood_until: Option<u64>,
    /// `None` nas versões até a 0.18.0.
    show_game: Option<bool>,
    /// `None` nas versões até a 0.20.0.
    show_music: Option<bool>,
    /// De quando é cada parte do perfil.
    looks: BTreeMap<String, Stamp>,
    photo: Option<Vec<u8>>,
    motion: Option<Vec<u8>>,
    banner: Option<Vec<u8>>,
    moving_banner: Option<Vec<u8>>,
    #[serde(default)]
    effect: Option<Vec<u8>>,
    #[serde(default)]
    moving_effect: Option<Vec<u8>>,
    friends: Vec<Friend>,
    people: Vec<KnownPerson>,
    rooms: Vec<SavedRoom>,
    servers: Vec<SavedServer>,
    /// Os computadores da conta. As versões até a 0.16.1 a ignoram.
    links: Option<Links>,
    /// Em que pasta fica cada amigo já vai com ele.
    folders: Vec<Folder>,
    /// O nome e o conteúdo, em base64.
    stickers: Vec<(String, String)>,
    /// As versões até a 0.18.0 o ignoram, e não o mandam.
    pin: Option<Carried>,
}

impl Luggage {
    /// `None` com o código errado, ou um arquivo que não é um perfil.
    pub fn open(file: &[u8], code: &str) -> Option<Self> {
        serde_json::from_slice(&unpack(file, code)?).ok()
    }

    fn identity(&self) -> Option<(PublicKey, Identity)> {
        let secret = self.secret.parse::<PublicKey>().ok()?;
        Some((secret, Identity::from_seed(&secret.0)?))
    }

    /// Veio do computador principal, para vincular este.
    pub fn is_link(&self) -> bool {
        self.links.as_ref().is_some_and(|links| links.keeper.is_none())
    }
}

/// Pergunta qual é o arquivo, e o lê. `None` se não deu. Desistir não responde nada.
pub fn choose(main: Option<iced::window::Id>) -> Task<Option<Arc<Vec<u8>>>> {
    let chosen = dialog(main, |dialog| {
        dialog.add_filter(brand::NOW.name, &brand::ALL.map(|it| it.file)).pick_file()
    });
    chosen.and_then(|chosen| {
        let path = PathBuf::from(chosen.path());
        in_background(move || {
            let is_small = std::fs::metadata(&path).ok()?.len() <= MOST;
            is_small.then(|| std::fs::read(path).ok()).flatten().map(Arc::new)
        })
        .map(Option::flatten)
    })
}

/// Junta o que veio ao que já havia aqui. Repetido, vale o que veio.
fn merge<T: Clone, K: PartialEq>(here: &mut Vec<T>, came: Vec<T>, key: impl Fn(&T) -> K) {
    here.retain(|old| came.iter().all(|new| key(new) != key(old)));
    here.splice(0..0, came);
}

fn unpack_into(settings: &mut Settings, luggage: &mut Luggage) {
    merge(&mut settings.friends, std::mem::take(&mut luggage.friends), |it| it.code.clone());
    settings.friends.truncate(Friend::MOST);
    merge(&mut settings.folders, std::mem::take(&mut luggage.folders), |it| it.name.clone());
    settings.folders.truncate(Folder::MOST);
    merge(&mut settings.people, std::mem::take(&mut luggage.people), |it| it.key.clone());
    merge(&mut settings.rooms, std::mem::take(&mut luggage.rooms), |it| it.key.clone());
    settings.sort_rooms();
    merge(&mut settings.servers, std::mem::take(&mut luggage.servers), |it| {
        (it.address.clone(), it.key.clone())
    });
    settings.servers.truncate(SavedServer::MOST);
}

/// O que é deste computador fica nele.
fn away(server: SavedServer) -> SavedServer {
    SavedServer { here: false, folder: None, ..server }
}

impl App {
    /// Vincular, exportar ou importar, no meio do caminho.
    pub(super) const fn is_carrying(&self) -> bool {
        !matches!(self.carrying, Carry::Idle)
    }

    pub(super) fn stop_carrying(&mut self) -> bool {
        !matches!(std::mem::take(&mut self.carrying), Carry::Idle)
    }

    pub(super) fn carry(&mut self, message: CarryMessage) -> Task<Message> {
        match message {
            CarryMessage::Export => {
                self.new_links = None;
                let luggage = self.luggage();
                return self.save_luggage(luggage);
            }
            CarryMessage::Link if self.computers.is_full() => {
                let words = (self.t().settings.link_full)(&Roster::MOST.to_string());
                self.news = Topic::Trouble.tell(words);
            }
            CarryMessage::Link => self.carrying = Carry::Naming(String::new()),
            CarryMessage::Name(typed) => {
                if let Carry::Naming(name) = &mut self.carrying {
                    *name = typed.chars().take(32).collect();
                }
            }
            CarryMessage::Make => {
                let Carry::Naming(name) = &self.carrying else { return Task::none() };
                let (name, here) = (clean_name(name), self.t().settings.link_here);
                let both = self.seed.and_then(|seed| self.computers.with(seed, &name, here));
                let (mine, theirs) = both.unzip();
                self.new_links = mine;
                let luggage = theirs.and_then(|theirs| self.luggage_with(Some(theirs)));
                return self.save_luggage(luggage);
            }
            CarryMessage::AskUnlink(key) => self.unlinking = key,
            CarryMessage::Unlink(key) => {
                self.unlinking = None;
                self.unlink(key);
            }
            // Só vale depois de o arquivo existir: antes, a lista teria um computador que ninguém usa.
            CarryMessage::Saved(Some(code)) => {
                let links = self.new_links.take();
                let is_link = links.is_some();
                if links.is_some_and(|links| !self.set_links(Some(links))) {
                    return self.carry(CarryMessage::Saved(None));
                }
                self.carrying = Carry::Saved { code, copied: None, links: is_link };
            }
            CarryMessage::Saved(None) | CarryMessage::Read(None) => {
                self.news = Topic::Trouble.tell(self.t().settings.carry_failed);
            }
            CarryMessage::Copy => {
                if let Carry::Saved { code, copied, .. } = &mut self.carrying {
                    *copied = Some(Instant::now());
                    return clipboard::write(code.clone());
                }
            }
            CarryMessage::Import => {
                return choose(self.main).map(|file| Message::Carry(CarryMessage::Read(file)));
            }
            CarryMessage::Read(Some(file)) => {
                self.carrying = Carry::Opening { file, code: String::new(), is_wrong: false };
            }
            CarryMessage::Code(typed) => {
                if let Carry::Opening { code, is_wrong, .. } = &mut self.carrying {
                    (*code, *is_wrong) = (typed, false);
                }
            }
            CarryMessage::Open => {
                let Carry::Opening { file, code, .. } = &self.carrying else {
                    return Task::none();
                };
                let Some(luggage) = Luggage::open(file, code) else {
                    if let Carry::Opening { is_wrong, .. } = &mut self.carrying {
                        *is_wrong = true;
                    }
                    return Task::none();
                };
                return self.receive(luggage);
            }
            CarryMessage::Close => self.carrying = Carry::Idle,
        }
        Task::none()
    }

    /// O arquivo e o código. `None` quando a identidade não está guardada.
    pub(super) fn luggage(&self) -> Option<(Vec<u8>, String)> {
        self.luggage_with(self.computers.links.clone())
    }

    fn save_luggage(&mut self, luggage: Option<(Vec<u8>, String)>) -> Task<Message> {
        let Some((file, code)) = luggage else {
            return self.carry(CarryMessage::Saved(None));
        };
        let (file, code) = (Arc::new(file), Arc::new(code));
        let chosen = dialog(self.main, |dialog| {
            dialog
                .set_file_name(format!("perfil.{KIND}"))
                .add_filter(brand::NOW.name, &[KIND])
                .save_file()
        });
        chosen.and_then(move |chosen| {
            let (path, file) = (PathBuf::from(chosen.path()), file.clone());
            let code = code.clone();
            in_background(move || std::fs::write(path, &*file).ok().map(|()| code.to_string()))
                .map(|code| Message::Carry(CarryMessage::Saved(code.flatten())))
        })
    }

    pub(super) fn luggage_with(&self, links: Option<Links>) -> Option<(Vec<u8>, String)> {
        let store = self.store.as_ref()?;
        let (banner, moving_banner) = store.banner();
        let (effect, moving_effect) = store.effect();
        let stickers = store.folder().map(|data| stickers::pack(&data, STICKERS));
        let stickers = stickers.unwrap_or_default().into_iter();
        let luggage = Luggage {
            secret: store.secret()?,
            nickname: self.settings.interface.nickname.clone(),
            phrase: self.settings.interface.phrase.clone(),
            mood: self.settings.interface.mood.clone(),
            mood_until: self.settings.interface.mood_until,
            show_game: Some(self.settings.interface.show_game),
            show_music: Some(self.settings.interface.show_music),
            looks: self.settings.interface.looks.clone(),
            photo: store.photo(),
            motion: store.motion(),
            banner,
            moving_banner,
            effect,
            moving_effect,
            friends: self.settings.friends.clone(),
            people: self.settings.people.clone(),
            rooms: self.settings.rooms.clone(),
            // O que fica aqui continua aqui. De lá, chega-se pelo código.
            servers: self.settings.servers.iter().cloned().map(away).collect(),
            links,
            folders: self.settings.folders.clone(),
            stickers: stickers.map(|(name, it)| (name, STANDARD.encode(it))).collect(),
            pin: store.folder().as_deref().and_then(pin::pack),
        };
        pack(&serde_json::to_vec(&luggage).ok()?).ok()
    }

    /// Um arquivo aberto com um perfil em uso. Só a mesma conta se junta a ele: outra vira outro
    /// perfil, e o de agora fica inteiro.
    fn receive(&mut self, luggage: Luggage) -> Task<Message> {
        // Em uma chamada, os outros me conhecem por quem eu sou agora.
        let came = luggage.identity().filter(|_| !matches!(self.stage, Stage::Call(_)));
        let Some((_, came)) = came else {
            return self.carry(CarryMessage::Read(None));
        };
        if self.identity.as_ref().is_some_and(|mine| mine.key() == came.key()) {
            let is_link = luggage.is_link();
            let done = self.adopt(luggage);
            self.carrying = Carry::Idle;
            self.tell_carried(done, is_link);
            return self.recall();
        }
        let Some(id) = place::root().and_then(|root| profiles::create(&root).ok()) else {
            return self.carry(CarryMessage::Read(None));
        };
        let left = self.leave_profile();
        Task::batch([left, self.arrive_with(&id, luggage)])
    }

    /// Entra no perfil recém-criado `id`, que passa a ser o que veio no arquivo, com o PIN dele.
    pub(super) fn arrive_with(&mut self, id: &str, mut luggage: Luggage) -> Task<Message> {
        let entered = self.enter_profile(id);
        let (carried, is_link) = (luggage.pin.take(), luggage.is_link());
        let mut done = self.adopt(luggage);
        if let Some(carried) = carried.filter(|_| done) {
            let data = self.store.as_ref().and_then(Store::folder);
            done = data.is_some_and(|data| pin::unpack(&data, carried).is_ok());
        }
        self.tell_carried(done, is_link);
        Task::batch([entered, self.recall()])
    }

    fn tell_carried(&mut self, done: bool, is_link: bool) {
        let t = &self.t().settings;
        let words = match (done, is_link) {
            (false, _) => t.carry_failed,
            (true, true) => t.link_done,
            (true, false) => t.carry_done,
        };
        self.news = Topic::done(done).tell(words);
    }

    /// Aparece como no arquivo, no que ele não for mais velho que o daqui.
    fn wear_luggage(&mut self, luggage: &mut Luggage) {
        let mine = std::mem::take(&mut self.settings.interface.looks);
        let theirs = std::mem::take(&mut luggage.looks);
        let at = |all: &BTreeMap<String, Stamp>, part| all.get(part).map_or(0, |it| it.at);
        let wins = |part| at(&theirs, part) >= at(&mine, part);
        let it = &mut self.settings.interface;
        if wins(looks::NAME) && !luggage.nickname.trim().is_empty() {
            it.nickname = std::mem::take(&mut luggage.nickname);
        }
        if wins(looks::PHRASE) {
            it.phrase = std::mem::take(&mut luggage.phrase);
        }
        if wins(looks::MOOD) {
            it.mood = std::mem::take(&mut luggage.mood);
            it.mood_until = luggage.mood_until;
        }
        if let Some(shows) = luggage.show_game.filter(|_| wins(looks::GAME)) {
            it.show_game = shows;
        }
        if let Some(shows) = luggage.show_music.filter(|_| wins(looks::MUSIC)) {
            it.show_music = shows;
        }
        if let Some(photo) = luggage.photo.take().filter(|_| wins(looks::PHOTO)) {
            self.change_photo(Some(Made { photo, motion: luggage.motion.take() }));
        }
        if let Some(photo) = luggage.banner.take().filter(|_| wins(looks::BANNER)) {
            self.change_banner(Some(Made { photo, motion: luggage.moving_banner.take() }));
        }
        if let Some(photo) = luggage.effect.take().filter(|_| wins(looks::EFFECT)) {
            self.change_effect(Some(Made { photo, motion: luggage.moving_effect.take() }));
        }
        let mut all = mine;
        for (part, stamp) in theirs {
            if all.get(&part).is_none_or(|it| it.at <= stamp.at) {
                all.insert(part, stamp);
            }
        }
        self.settings.interface.looks = all;
    }

    /// O perfil aberto passa a ser quem veio no arquivo. Falso, e nada muda, se ele não servir.
    pub(super) fn adopt(&mut self, mut luggage: Luggage) -> bool {
        // Em uma chamada, os outros me conhecem por quem eu era.
        if matches!(self.stage, Stage::Call(_)) {
            return false;
        }
        let Some((secret, identity)) = luggage.identity() else {
            return false;
        };
        if self.store.as_ref().is_none_or(|store| store.adopt(&luggage.secret).is_err()) {
            return false;
        }
        for thread in self.circle.close() {
            let _ = thread.join();
        }
        // De outra conta, tudo vem do arquivo. Da mesma, só o que lá for mais novo.
        let known = self.identity.as_ref().is_some_and(|mine| mine.key() == identity.key());
        if !known {
            self.settings.interface.looks.clear();
            self.settings.interface.look_at = 0;
        }
        self.looks = Looks::default();
        self.seed = Some(secret.0);
        self.reopen_hubs();
        self.code = Some(code(identity.key()));
        self.identity = Some(Arc::new(identity));
        self.circle.erased.clear();
        // A lista que valia aqui era a da outra conta.
        self.set_links(luggage.links.take());
        self.wear_luggage(&mut luggage);
        unpack_into(&mut self.settings, &mut luggage);
        self.blocked = blocked(&self.settings.people);
        if let Some(data) = self.store.as_ref().and_then(Store::folder) {
            let open = |(name, it): (String, String)| Some((name, STANDARD.decode(it).ok()?));
            let all: Vec<_> = luggage.stickers.into_iter().filter_map(open).collect();
            stickers::unpack(&data, &all);
            self.stickers = None;
        }
        self.persist();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::app;
    use super::*;

    #[test]
    fn a_profile_moves_to_another_computer() {
        let place = |name: &str| {
            let name = format!("turma-leva-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&folder);
            folder
        };
        let (old, new) = (place("velho"), place("novo"));
        let mut open = Vec::new();
        for (folder, name) in [(&old, "Ana"), (&new, "Outra")] {
            let mut app = app(name);
            let store = nekoyobu_storage::Store::at(folder);
            app.identity = super::super::identity(Some(&store)).map(|(it, _)| Arc::new(it));
            app.code = app.identity.as_ref().map(|it| code(it.key()));
            app.store = Some(store);
            open.push(app);
        }
        let [ana, other] = &mut open[..] else { unreachable!() };
        let friend = |code: &str, name: &str| Friend {
            code: code.into(),
            name: name.into(),
            ..Friend::default()
        };
        ana.settings.friends = vec![friend("AAAA", "Leo"), friend("BBBB", "Bia")];
        ana.settings.people = vec![KnownPerson {
            key: PublicKey([3; 32]).to_string(),
            blocked: true,
            ..KnownPerson::default()
        }];
        ana.settings.rooms = vec![SavedRoom { key: "sala".into(), ..SavedRoom::default() }];
        other.settings.friends = vec![friend("BBBB", "nome velho"), friend("CCCC", "Zé")];
        ana.settings.interface.phrase = "Já volto".into();
        ana.settings.interface.mood = "ocupado".into();
        ana.settings.interface.show_game = false;
        assert_ne!(ana.code, other.code);

        let (file, code) = ana.luggage().unwrap();
        let _ = other.carry(CarryMessage::Read(Some(Arc::new(file.clone()))));
        let _ = other.carry(CarryMessage::Code("errado".into()));
        let _ = other.carry(CarryMessage::Open);
        assert!(matches!(&other.carrying, Carry::Opening { is_wrong: true, .. }));
        assert_ne!(ana.code, other.code);
        // Abrir daqui criaria um perfil na pasta de verdade: isso é provado em `gate`.
        assert!(other.adopt(Luggage::open(&file, &code.to_lowercase()).unwrap()));
        assert_eq!(ana.code, other.code);
        assert_eq!(other.settings.interface.nickname, "Ana");
        let it = &other.settings.interface;
        assert_eq!(
            (it.phrase.as_str(), it.mood.as_str(), it.show_game),
            ("Já volto", "ocupado", false)
        );
        let names: Vec<_> = other.settings.friends.iter().map(|it| it.name.as_str()).collect();
        assert_eq!(names, ["Leo", "Bia", "Zé"]);
        assert!(other.settings.rooms.len() == 1 && other.blocked.len() == 1);
        // Ao abrir de novo, continua sendo a mesma pessoa.
        let (again, _) = super::super::identity(other.store.as_ref()).unwrap();
        assert_eq!(Some(nekoyobu_network::code(again.key())), ana.code);
        for folder in [old, new] {
            std::fs::remove_dir_all(folder).unwrap();
        }
    }
}
