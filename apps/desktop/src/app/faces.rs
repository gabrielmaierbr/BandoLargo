//! As fotos de perfil nos servidores: manda a minha e busca as dos outros.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bandolargo_hub::{Address, Ask, Face, Key, Phase, fetch, sha256, upload_bytes};
use bandolargo_network::{Photo, PublicKey};
use iced::Task;

use super::{App, HubMessage, Message, in_background};
use crate::portraits::Made;
use crate::ui::hubs::has_faces;

/// Espera para tentar de novo o que não deu certo.
const AGAIN: Duration = Duration::from_secs(60);

type Arrived = (PublicKey, Face, Photo, Photo);

#[derive(Debug, Default)]
pub struct Faces {
    /// A minha, e os resumos dela.
    mine: Option<(Photo, Photo, Option<Face>)>,
    /// O que está à vista de cada pessoa.
    shown: HashMap<PublicKey, Face>,
    asked: HashMap<PublicKey, (Face, Instant)>,
    /// Para cada servidor, quando mandei a minha.
    sent: HashMap<PublicKey, Instant>,
    arrived: Arc<Mutex<Vec<Arrived>>>,
    /// A minha já está neste servidor: falta dizer que é ela.
    ready: Arc<Mutex<Vec<(PublicKey, Face)>>>,
}

fn take<T>(list: &Mutex<Vec<T>>) -> Vec<T> {
    std::mem::take(&mut list.lock().unwrap_or_else(PoisonError::into_inner))
}

fn is_same(one: &Photo, other: &Photo) -> bool {
    match (one, other) {
        (Some(one), Some(other)) => Arc::ptr_eq(one, other),
        (None, None) => true,
        _ => false,
    }
}

impl Faces {
    fn mine(&mut self, (photo, motion): (Photo, Photo)) -> Option<Face> {
        let known = self.mine.as_ref();
        if known.is_none_or(|known| !is_same(&known.0, &photo) || !is_same(&known.1, &motion)) {
            let face = photo.as_ref().map(|photo| Face {
                still: sha256(photo),
                motion: motion.as_ref().map(|motion| sha256(motion)),
            });
            self.mine = Some((photo, motion, face));
            self.sent.clear();
        }
        self.mine.as_ref()?.2.clone()
    }
}

impl App {
    /// Manda a imagem escolhida para este servidor.
    pub(super) fn send_image(&self, key: PublicKey, made: Made) -> Task<Message> {
        let Some((_, address, me)) = self.hub_place(key) else { return Task::none() };
        in_background(move || {
            let place = (&address, &me, key);
            let still = upload_bytes(place, &made.photo).ok()?;
            let motion = made.motion.map(|motion| upload_bytes(place, &motion)).transpose().ok()?;
            Some(Face { still, motion })
        })
        .map(move |face| Message::Hub(HubMessage::Imaged(key, face.flatten())))
    }

    pub(super) fn follow_faces(&mut self) {
        let Some(seed) = self.seed else { return };
        for (key, face, photo, motion) in take(&self.hub_faces.arrived) {
            self.portraits.set_member(key, photo, motion);
            self.hub_faces.shown.insert(key, face);
        }
        let me = self.identity.as_ref().map(|identity| identity.key());
        let mine = self.hub_faces.mine(self.portraits.mine());
        let ready = take(&self.hub_faces.ready);
        let mut wanted: HashMap<PublicKey, Face> = HashMap::new();
        for (live, saved) in self.hubs.lives.iter().zip(&self.settings.servers) {
            let state = &live.state;
            let (Some(server), Ok(address)) = (state.key, saved.address.parse::<Address>()) else {
                continue;
            };
            let is_open = state.phase == Phase::Open && has_faces(&state.running);
            if is_open {
                for (_, face) in ready.iter().filter(|(to, _)| *to == server) {
                    live.ask(Ask::Face(Some(face.clone())));
                }
            }
            let mut missing = Vec::new();
            let mut others = Vec::new();
            // A imagem do servidor vem como a de um membro, pela chave dele.
            others.extend(state.image.as_ref().map(|image| (server, image)));
            for member in &state.members {
                if Some(member.key) == me {
                    let is_due =
                        self.hub_faces.sent.get(&server).is_none_or(|at| at.elapsed() > AGAIN);
                    if is_open && member.face != mine && is_due {
                        self.hub_faces.sent.insert(server, Instant::now());
                        let (Some(face), Some((photo, motion, _))) = (&mine, &self.hub_faces.mine)
                        else {
                            live.ask(Ask::Face(None));
                            continue;
                        };
                        let (photo, motion) = (photo.clone(), motion.clone());
                        let (face, list) = (face.clone(), self.hub_faces.ready.clone());
                        let address = address.clone();
                        std::thread::spawn(move || {
                            let me = Key::from_seed(seed)?;
                            for part in [photo, motion].into_iter().flatten() {
                                upload_bytes((&address, &me, server), &part).ok()?;
                            }
                            list.lock().ok()?.push((server, face));
                            Some(())
                        });
                    }
                    continue;
                }
                // De quem está bloqueado, nem isso aparece.
                let is_blocked = self.blocked.iter().any(|(key, _)| *key == member.key);
                let face = member.face.as_ref().filter(|_| !is_blocked);
                others.extend(face.map(|face| (member.key, face)));
            }
            for (key, face) in others {
                if wanted.contains_key(&key) {
                    continue;
                }
                wanted.insert(key, face.clone());
                let asked = self.hub_faces.asked.get(&key);
                let is_waiting = asked.is_some_and(|(it, at)| it == face && at.elapsed() < AGAIN);
                if is_open && self.hub_faces.shown.get(&key) != Some(face) && !is_waiting {
                    self.hub_faces.asked.insert(key, (face.clone(), Instant::now()));
                    missing.push((key, face.clone()));
                }
            }
            if missing.is_empty() {
                continue;
            }
            // Uma de cada vez: as fotos não têm pressa.
            let list = self.hub_faces.arrived.clone();
            std::thread::spawn(move || {
                let me = Key::from_seed(seed)?;
                let get = |hash: &str, most| {
                    fetch((&address, &me, server), hash, most).ok().map(Arc::<[u8]>::from)
                };
                for (key, face) in missing {
                    let Some(photo) = get(&face.still, Face::MOST_STILL) else { continue };
                    let motion = face.motion.as_ref().and_then(|it| get(it, Face::MOST_MOTION));
                    list.lock().ok()?.push((key, face, Some(photo), motion));
                }
                Some(())
            });
        }
        self.hub_faces.shown.retain(|key, _| wanted.contains_key(key));
        self.portraits.keep_members(|key| wanted.contains_key(key));
    }
}
