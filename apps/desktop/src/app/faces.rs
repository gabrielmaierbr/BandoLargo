//! As fotos de perfil nos servidores: manda a minha e busca as dos outros.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use iced::Task;
use nekoyobu_hub::{Ask, Face, Key, Member, Phase, Sign, fetch, sha256, upload_bytes};
use nekoyobu_network::{Look, Photo, PublicKey};

use super::{App, HubMessage, Message, in_background, looks};
use crate::portraits::Made;
use crate::ui::hubs::{EFFECTS, has_banners, has_faces, has_signs, version};

/// Espera para tentar de novo o que não deu certo.
const AGAIN: Duration = Duration::from_secs(60);

/// As imagens de um perfil.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    Photo,
    /// A larga. Só vem quando alguém abre o perfil.
    Banner,
    /// O efeito em volta da foto. Também só com o perfil aberto: na chamada, ele vem de cada um.
    Effect,
    /// A larga de um servidor ou de um canal dele.
    Sign(Sign),
}

type Of = (Kind, PublicKey);
type Arrived = (Of, Face, Look);

#[derive(Debug, Default)]
pub struct Faces {
    /// As minhas, e os resumos delas.
    mine: HashMap<Kind, (Look, Option<Face>)>,
    /// O que já tenho de cada pessoa.
    shown: HashMap<Of, Face>,
    asked: HashMap<Of, (Face, Instant)>,
    /// Para cada servidor, quando mandei a minha.
    sent: HashMap<Of, Instant>,
    arrived: Arc<Mutex<Vec<Arrived>>>,
    /// A minha já está neste servidor: falta dizer que é ela.
    ready: Arc<Mutex<Vec<(Of, Face)>>>,
    /// As largas que já vieram, ainda fechadas.
    banners: HashMap<PublicKey, Look>,
    effects: HashMap<PublicKey, Look>,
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

impl Kind {
    /// As de uma pessoa.
    const ALL: [Self; 3] = [Self::Photo, Self::Banner, Self::Effect];

    const fn part(self) -> &'static str {
        match self {
            Self::Banner => looks::BANNER,
            Self::Effect => looks::EFFECT,
            Self::Photo | Self::Sign(_) => looks::PHOTO,
        }
    }

    const fn ask(self, face: Option<Face>) -> Ask {
        match self {
            Self::Photo => Ask::Face(face),
            Self::Banner => Ask::Banner(face),
            Self::Effect => Ask::Effect(face),
            Self::Sign(of) => Ask::Sign { of, picture: face },
        }
    }

    const fn of(self, member: &Member) -> Option<&Face> {
        match self {
            Self::Photo => member.face.as_ref(),
            Self::Banner => member.banner.as_ref(),
            Self::Effect => member.effect.as_ref(),
            Self::Sign(_) => None,
        }
    }

    fn is_known_by(self, running: &str) -> bool {
        match self {
            Self::Photo => has_faces(running),
            Self::Banner => has_banners(running),
            Self::Effect => version(running) >= EFFECTS,
            Self::Sign(_) => has_signs(running),
        }
    }
}

impl Faces {
    pub fn banner(&self, key: PublicKey) -> Option<&Look> {
        self.banners.get(&key)
    }

    pub fn effect(&self, key: PublicKey) -> Option<&Look> {
        self.effects.get(&key)
    }

    /// Os resumos da minha foto, da minha imagem larga e do meu efeito.
    pub fn my_faces(&mut self, photo: Look, banner: Look, effect: Look) -> [Option<Face>; 3] {
        [
            self.mine(Kind::Photo, photo),
            self.mine(Kind::Banner, banner),
            self.mine(Kind::Effect, effect),
        ]
    }

    fn mine(&mut self, kind: Kind, look: Look) -> Option<Face> {
        let known = self.mine.get(&kind).map(|(known, _)| known);
        let is_old = known.is_none_or(|known| {
            !is_same(&known.still, &look.still) || !is_same(&known.motion, &look.motion)
        });
        if is_old {
            let face = look.still.as_ref().map(|still| Face {
                still: sha256(still),
                motion: look.motion.as_ref().map(|motion| sha256(motion)),
            });
            self.mine.insert(kind, (look, face));
            self.sent.retain(|(sent, _), _| *sent != kind);
        }
        self.mine.get(&kind)?.1.clone()
    }
}

impl App {
    /// Manda a imagem escolhida para este servidor. Sem `of`, a que o representa.
    pub(super) fn send_image(&self, key: PublicKey, of: Option<Sign>, made: Made) -> Task<Message> {
        let Some((_, address, me)) = self.hub_place(key) else { return Task::none() };
        in_background(move || {
            let place = (&address, &me, key);
            let still = upload_bytes(place, &made.photo).ok()?;
            let motion = made.motion.map(|motion| upload_bytes(place, &motion)).transpose().ok()?;
            Some(Face { still, motion })
        })
        .map(move |face| Message::Hub(HubMessage::Imaged(key, of, face.flatten())))
    }

    pub(super) fn follow_faces(&mut self) {
        let Some(seed) = self.seed else { return };
        for ((kind, key), face, look) in take(&self.hub_faces.arrived) {
            match kind {
                Kind::Photo => self.portraits.set_member(key, look.still, look.motion),
                Kind::Banner => _ = self.hub_faces.banners.insert(key, look),
                Kind::Effect => _ = self.hub_faces.effects.insert(key, look),
                Kind::Sign(of) => self.portraits.set_sign((key, of), look),
            }
            self.hub_faces.shown.insert((kind, key), face);
        }
        let me = self.identity.as_ref().map(|identity| identity.key());
        let (still, motion) = self.portraits.mine();
        let mine = [
            (Kind::Photo, self.hub_faces.mine(Kind::Photo, Look { still, motion })),
            (Kind::Banner, self.hub_faces.mine(Kind::Banner, self.portraits.my_banner())),
            (Kind::Effect, self.hub_faces.mine(Kind::Effect, self.portraits.my_effect())),
        ];
        let ready = take(&self.hub_faces.ready);
        let mut wanted: HashMap<Of, Face> = HashMap::new();
        for (index, live) in self.hubs.lives.iter().enumerate() {
            let state = &live.state;
            let (Some(server), Some(address)) = (state.key, self.place_of(index)) else {
                continue;
            };
            let is_open = state.phase == Phase::Open;
            if is_open {
                for ((kind, _), face) in ready.iter().filter(|((_, to), _)| *to == server) {
                    live.ask(kind.ask(Some(face.clone())));
                }
            }
            let mut missing = Vec::new();
            let mut others = Vec::new();
            // A imagem do servidor vem como a de um membro, pela chave dele.
            others.extend(state.image.as_ref().map(|image| ((Kind::Photo, server), image)));
            others.extend(state.signs.iter().map(|(of, face)| ((Kind::Sign(*of), server), face)));
            for member in &state.members {
                if Some(member.key) == me {
                    for (kind, face) in &mine {
                        // A nova está vindo de outro computador meu: a daqui não a desfaz.
                        if self.looks.is_waiting(kind.part()) {
                            continue;
                        }
                        let of = (*kind, server);
                        let sent = self.hub_faces.sent.get(&of);
                        let is_due = sent.is_none_or(|at| at.elapsed() > AGAIN);
                        let can_know = is_open && kind.is_known_by(&state.running);
                        if !can_know || kind.of(member) == face.as_ref() || !is_due {
                            continue;
                        }
                        self.hub_faces.sent.insert(of, Instant::now());
                        let known = self.hub_faces.mine.get(kind);
                        let (Some(face), Some((look, _))) = (face, known) else {
                            live.ask(kind.ask(None));
                            continue;
                        };
                        let (look, face) = (look.clone(), face.clone());
                        let (list, address) = (self.hub_faces.ready.clone(), address.clone());
                        let device = self.device.clone();
                        std::thread::spawn(move || {
                            let me = Key::from_seed(seed)?.on_device(&device);
                            for part in [look.still, look.motion].into_iter().flatten() {
                                upload_bytes((&address, &me, server), &part).ok()?;
                            }
                            list.lock().ok()?.push((of, face));
                            Some(())
                        });
                    }
                    continue;
                }
                // De quem está bloqueado, nem isso aparece.
                if self.blocked.iter().any(|(key, _)| *key == member.key) {
                    continue;
                }
                let all = Kind::ALL.into_iter();
                others.extend(all.filter_map(|it| Some(((it, member.key), it.of(member)?))));
            }
            for (of, face) in others {
                if wanted.contains_key(&of) {
                    continue;
                }
                wanted.insert(of, face.clone());
                let is_apart = matches!(of.0, Kind::Banner | Kind::Effect);
                let is_seen = !is_apart || self.faced() == Some(of.1);
                let asked = self.hub_faces.asked.get(&of);
                let is_waiting = asked.is_some_and(|(it, at)| it == face && at.elapsed() < AGAIN);
                let is_known = self.hub_faces.shown.get(&of) == Some(face);
                if is_open && is_seen && !is_known && !is_waiting {
                    self.hub_faces.asked.insert(of, (face.clone(), Instant::now()));
                    missing.push((of, face.clone()));
                }
            }
            if missing.is_empty() {
                continue;
            }
            // Uma de cada vez: as fotos não têm pressa.
            let list = self.hub_faces.arrived.clone();
            let device = self.device.clone();
            std::thread::spawn(move || {
                let me = Key::from_seed(seed)?.on_device(&device);
                let get = |hash: &str, most| {
                    fetch((&address, &me, server), hash, most).ok().map(Arc::<[u8]>::from)
                };
                for (of, face) in missing {
                    let Some(still) = get(&face.still, Face::MOST_STILL) else { continue };
                    let motion = face.motion.as_ref().and_then(|it| get(it, Face::MOST_MOTION));
                    list.lock().ok()?.push((of, face, Look { still: Some(still), motion }));
                }
                Some(())
            });
        }
        self.hub_faces.shown.retain(|of, _| wanted.contains_key(of));
        self.hub_faces.banners.retain(|key, _| wanted.contains_key(&(Kind::Banner, *key)));
        self.hub_faces.effects.retain(|key, _| wanted.contains_key(&(Kind::Effect, *key)));
        self.portraits.keep_signs(|(key, of)| wanted.contains_key(&(Kind::Sign(*of), *key)));
        self.portraits.keep_members(|key| wanted.contains_key(&(Kind::Photo, *key)));
    }
}
