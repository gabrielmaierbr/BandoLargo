//! Leva o perfil para outro computador: ID, nome, foto, amigos, bloqueios e salas.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use bandolargo_network::{Identity, PublicKey, code, pack, unpack};
use bandolargo_storage::{Friend, KnownPerson, SavedRoom, SavedServer, Settings};
use iced::{Task, clipboard};
use serde::{Deserialize, Serialize};

use super::{App, Message, Stage, blocked, dialog, in_background};
use crate::portraits::Made;

const FILE: &str = "perfil.bandolargo";
const KIND: &str = "bandolargo";
/// Muito acima de qualquer perfil, com a foto animada.
const MOST: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone)]
pub enum CarryMessage {
    Export,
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
    Saved {
        code: String,
        copied: bool,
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
    photo: Option<Vec<u8>>,
    motion: Option<Vec<u8>>,
    banner: Option<Vec<u8>>,
    moving_banner: Option<Vec<u8>>,
    friends: Vec<Friend>,
    people: Vec<KnownPerson>,
    rooms: Vec<SavedRoom>,
    servers: Vec<SavedServer>,
}

impl Luggage {
    /// `None` com o código errado, ou um arquivo que não é um perfil.
    pub fn open(file: &[u8], code: &str) -> Option<Self> {
        serde_json::from_slice(&unpack(file, code)?).ok()
    }
}

/// Pergunta qual é o arquivo, e o lê. `None` se não deu. Desistir não responde nada.
pub fn choose(main: Option<iced::window::Id>) -> Task<Option<Arc<Vec<u8>>>> {
    let chosen = dialog(main, |dialog| dialog.add_filter("BandoLargo", &[KIND]).pick_file());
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
    if !luggage.nickname.trim().is_empty() {
        settings.interface.nickname = std::mem::take(&mut luggage.nickname);
    }
    if !luggage.phrase.is_empty() {
        settings.interface.phrase = std::mem::take(&mut luggage.phrase);
    }
    merge(&mut settings.friends, std::mem::take(&mut luggage.friends), |it| it.code.clone());
    settings.friends.truncate(Friend::MOST);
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
    pub(super) fn carry(&mut self, message: CarryMessage) -> Task<Message> {
        match message {
            CarryMessage::Export => {
                let Some((file, code)) = self.luggage() else {
                    return self.carry(CarryMessage::Saved(None));
                };
                let (file, code) = (Arc::new(file), Arc::new(code));
                let chosen = dialog(self.main, |dialog| {
                    dialog.set_file_name(FILE).add_filter("BandoLargo", &[KIND]).save_file()
                });
                return chosen.and_then(move |chosen| {
                    let (path, file) = (PathBuf::from(chosen.path()), file.clone());
                    let code = code.clone();
                    in_background(move || {
                        std::fs::write(path, &*file).ok().map(|()| code.to_string())
                    })
                    .map(|code| Message::Carry(CarryMessage::Saved(code.flatten())))
                });
            }
            CarryMessage::Saved(Some(code)) => self.carrying = Carry::Saved { code, copied: false },
            CarryMessage::Saved(None) | CarryMessage::Read(None) => {
                self.news = Some((self.t().settings.carry_failed.to_owned(), Instant::now()));
            }
            CarryMessage::Copy => {
                if let Carry::Saved { code, copied } = &mut self.carrying {
                    *copied = true;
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
                let luggage = Luggage::open(file, code);
                let done = luggage.is_some_and(|luggage| self.adopt(luggage));
                if let Carry::Opening { is_wrong, .. } = &mut self.carrying {
                    *is_wrong = !done;
                }
                if done {
                    self.carrying = Carry::Idle;
                    let words = self.t().settings.carry_done;
                    self.news = Some((words.to_owned(), Instant::now()));
                    return self.recall();
                }
            }
            CarryMessage::Close => self.carrying = Carry::Idle,
        }
        Task::none()
    }

    /// O arquivo e o código. `None` quando a identidade não está guardada.
    pub(super) fn luggage(&self) -> Option<(Vec<u8>, String)> {
        let store = self.store.as_ref()?;
        let (banner, moving_banner) = store.banner();
        let luggage = Luggage {
            secret: store.secret()?,
            nickname: self.settings.interface.nickname.clone(),
            phrase: self.settings.interface.phrase.clone(),
            photo: store.photo(),
            motion: store.motion(),
            banner,
            moving_banner,
            friends: self.settings.friends.clone(),
            people: self.settings.people.clone(),
            rooms: self.settings.rooms.clone(),
            // O que fica aqui continua aqui. De lá, chega-se pelo código.
            servers: self.settings.servers.iter().cloned().map(away).collect(),
        };
        pack(&serde_json::to_vec(&luggage).ok()?).ok()
    }

    /// Este computador passa a ser quem veio no arquivo. Falso, e nada muda, se ele não servir.
    pub(super) fn adopt(&mut self, mut luggage: Luggage) -> bool {
        // Em uma chamada, os outros me conhecem por quem eu era.
        if matches!(self.stage, Stage::Call(_)) {
            return false;
        }
        let secret = luggage.secret.parse::<PublicKey>().ok();
        let Some(identity) = secret.and_then(|secret| Identity::from_seed(&secret.0)) else {
            return false;
        };
        if self.store.as_ref().is_none_or(|store| store.adopt(&luggage.secret).is_err()) {
            return false;
        }
        for thread in self.circle.close() {
            let _ = thread.join();
        }
        self.seed = secret.map(|secret| secret.0);
        self.reopen_hubs();
        self.code = Some(code(identity.key()));
        self.identity = Some(Arc::new(identity));
        self.circle.erased.clear();
        unpack_into(&mut self.settings, &mut luggage);
        self.blocked = blocked(&self.settings.people);
        if let Some(photo) = luggage.photo {
            self.change_photo(Some(Made { photo, motion: luggage.motion }));
        }
        if let Some(photo) = luggage.banner {
            self.change_banner(Some(Made { photo, motion: luggage.moving_banner }));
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
            let name = format!("bando-leva-{name}-{}", std::process::id());
            let folder = std::env::temp_dir().join(name);
            let _ = std::fs::remove_dir_all(&folder);
            folder
        };
        let (old, new) = (place("velho"), place("novo"));
        let mut open = Vec::new();
        for (folder, name) in [(&old, "Ana"), (&new, "Outra")] {
            let mut app = app(name);
            let store = bandolargo_storage::Store::at(folder);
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
        assert_ne!(ana.code, other.code);

        let (file, code) = ana.luggage().unwrap();
        let _ = other.carry(CarryMessage::Read(Some(Arc::new(file))));
        let _ = other.carry(CarryMessage::Code("errado".into()));
        let _ = other.carry(CarryMessage::Open);
        assert!(matches!(&other.carrying, Carry::Opening { is_wrong: true, .. }));
        assert_ne!(ana.code, other.code);
        let _ = other.carry(CarryMessage::Code(code.to_lowercase()));
        let _ = other.carry(CarryMessage::Open);
        assert!(matches!(other.carrying, Carry::Idle));
        assert_eq!(ana.code, other.code);
        assert_eq!(other.settings.interface.nickname, "Ana");
        let names: Vec<_> = other.settings.friends.iter().map(|it| it.name.as_str()).collect();
        assert_eq!(names, ["Leo", "Bia", "Zé"]);
        assert!(other.settings.rooms.len() == 1 && other.blocked.len() == 1);
        // Ao abrir de novo, continua sendo a mesma pessoa.
        let (again, _) = super::super::identity(other.store.as_ref()).unwrap();
        assert_eq!(Some(bandolargo_network::code(again.key())), ana.code);
        for folder in [old, new] {
            std::fs::remove_dir_all(folder).unwrap();
        }
    }
}
