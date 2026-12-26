//! O meu perfil igual em todos os computadores da conta: nome, frase, status, foto e banner. Cada
//! parte leva a hora em que mudou, e a mais nova vale. Quem leva de um a outro são os servidores de
//! grupo em que estou, sem saber o que há dentro.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use nekoyobu_hub::{Face, Key, Likeness, Member, Phase, fetch, sha256};
use nekoyobu_network::{Look, Mood, PublicKey, clean_name, clean_phrase, open_own, seal_own};
use nekoyobu_storage::Stamp;

use super::{App, now};
use crate::portraits::Made;

pub const NAME: &str = "nome";
pub const PHRASE: &str = "frase";
pub const MOOD: &str = "status";
pub const GAME: &str = "jogo";
pub const MUSIC: &str = "musica";
pub const PHOTO: &str = "foto";
pub const BANNER: &str = "banner";
pub const EFFECT: &str = "efeito";
const ALL: [&str; 8] = [NAME, PHRASE, MOOD, GAME, MUSIC, PHOTO, BANNER, EFFECT];

/// Quem ainda está escrevendo não conta letra por letra.
const WRITING: Duration = Duration::from_millis(1500);
/// Espera para pedir de novo uma imagem que não veio.
const AGAIN: Duration = Duration::from_secs(20);

/// Cada parte, de quando é e o valor dela em JSON.
type Known = BTreeMap<String, (u64, String)>;

/// Uma imagem que chegou: de que parte, o valor pedido e ela.
type Arrived = (&'static str, String, Made);

#[derive(Default)]
pub struct Looks {
    /// O que mudou e ainda não foi contado, e desde quando está assim.
    writing: Option<(String, Instant)>,
    /// O que cada servidor tem, já aberto.
    theirs: HashMap<PublicKey, (u64, Known)>,
    /// Imagens mais novas que as daqui, que ainda não chegaram.
    wanted: BTreeMap<&'static str, (u64, String)>,
    asked: HashMap<&'static str, (String, Instant)>,
    arrived: Arc<Mutex<Vec<Arrived>>>,
}

impl Looks {
    /// Falta trazer a minha imagem: a daqui é velha, e não deve ser mandada a ninguém.
    pub fn is_waiting(&self, part: &str) -> bool {
        self.wanted.contains_key(part)
    }
}

fn face_of<'a>(part: &str, member: &'a Member) -> Option<&'a Face> {
    match part {
        PHOTO => member.face.as_ref(),
        EFFECT => member.effect.as_ref(),
        _ => member.banner.as_ref(),
    }
}

fn json(value: &impl serde::Serialize) -> String {
    serde_json::to_string(value).unwrap_or_default()
}

fn is_picture(part: &str) -> bool {
    matches!(part, PHOTO | BANNER | EFFECT)
}

fn read(seed: &[u8; 32], likeness: &Likeness) -> Option<Known> {
    let open = open_own(seed, &STANDARD.decode(&likeness.sealed).ok()?)?;
    serde_json::from_slice(&open).ok()
}

impl App {
    fn save_look(&mut self) {
        if self.store.is_some() {
            self.persist();
        }
    }

    fn my_look(&mut self) -> BTreeMap<&'static str, String> {
        let it = &self.settings.interface;
        let words = [
            (NAME, json(&clean_name(&it.nickname))),
            (PHRASE, json(&clean_phrase(&it.phrase))),
            (MOOD, json(&(self.chosen_mood().code(), it.mood_until))),
            (GAME, json(&it.show_game)),
            (MUSIC, json(&it.show_music)),
        ];
        let (still, motion) = self.portraits.mine();
        let (banner, effect) = (self.portraits.my_banner(), self.portraits.my_effect());
        let [photo, banner, effect] =
            self.hub_faces.my_faces(Look { still, motion }, banner, effect);
        let pictures = [(PHOTO, photo), (BANNER, banner), (EFFECT, effect)];
        let pictures = pictures.map(|(part, face)| (part, json(&face)));
        words.into_iter().chain(pictures).collect()
    }

    /// De quando é esta parte aqui, contando a imagem que ainda está para chegar.
    fn look_at(&self, part: &str) -> u64 {
        let stamp = self.settings.interface.looks.get(part).map_or(0, |stamp| stamp.at);
        stamp.max(self.looks.wanted.get(part).map_or(0, |(at, _)| *at))
    }

    fn is_noted(&self, part: &str, value: &str) -> bool {
        let stamp = self.settings.interface.looks.get(part);
        stamp.is_some_and(|stamp| stamp.is == sha256(value.as_bytes()))
    }

    fn stamp(&mut self, part: &str, at: u64, value: &str) {
        let stamp = Stamp { at, is: sha256(value.as_bytes()) };
        self.settings.interface.looks.insert(part.to_owned(), stamp);
    }

    /// Muda o status sem que isso conte como uma escolha da pessoa: o prazo dele acabou.
    pub(super) fn end_mood(&mut self) {
        let was_noted = self.my_look().get(MOOD).is_some_and(|value| self.is_noted(MOOD, value));
        self.set_mood(Mood::Online);
        if was_noted {
            let (at, value) = (self.look_at(MOOD), self.my_look().remove(MOOD));
            self.stamp(MOOD, at, &value.unwrap_or_default());
            self.save_look();
        }
    }

    pub(super) fn follow_looks(&mut self) {
        let Some(seed) = self.seed else { return };
        self.take_pictures();
        self.note_mine();
        for index in 0..self.hubs.lives.len() {
            let state = &self.hubs.lives[index].state;
            let Some(server) = state.key.filter(|_| state.keeps && state.phase == Phase::Open)
            else {
                continue;
            };
            let kept = state.kept.clone();
            let at = kept.as_ref().map_or(0, |kept| kept.at);
            if self.looks.theirs.get(&server).is_none_or(|(known, _)| *known != at) {
                let known = kept.and_then(|kept| read(&seed, &kept)).unwrap_or_default();
                self.wear(&known);
                self.looks.theirs.insert(server, (at, known));
                self.remember_look(at);
            }
            if self.looks.writing.is_none() {
                let live = &self.hubs.lives[index];
                live.set_name(&clean_name(&self.settings.interface.nickname));
                live.set_phrase(&clean_phrase(&self.settings.interface.phrase));
                live.set_mood(self.mood());
                live.catch_up(at);
            }
            self.send_look(&seed, index, server);
        }
        self.ask_pictures(seed);
    }

    /// Vê o que mudou aqui.
    fn note_mine(&mut self) {
        let mine = self.my_look();
        let changed: Vec<_> =
            mine.iter().filter(|(part, value)| !self.is_noted(part, value)).collect();
        if changed.is_empty() {
            self.looks.writing = None;
            return;
        }
        let is_new = |app: &Self, part: &str| !app.settings.interface.looks.contains_key(part);
        let now_is = json(&changed);
        let has_edits = changed.iter().any(|(part, _)| !is_new(self, part));
        if has_edits {
            match &self.looks.writing {
                Some((known, since)) if *known == now_is && since.elapsed() >= WRITING => {}
                Some((known, _)) if *known == now_is => return,
                _ => {
                    self.looks.writing = Some((now_is, Instant::now()));
                    return;
                }
            }
        }
        // Na primeira vez, o do computador principal é o que vale para os outros.
        let first = u64::from(self.computers.shown.is_main);
        for (part, value) in changed {
            let at = if is_new(self, part) { first } else { now().max(self.look_at(part) + 1) };
            self.looks.wanted.remove(part);
            self.stamp(part, at, value);
        }
        self.looks.writing = None;
        self.save_look();
    }

    /// Passa a aparecer como em outro computador, no que lá for mais novo.
    fn wear(&mut self, known: &Known) {
        let before = self.my_look();
        let mut worn = Vec::new();
        for part in ALL {
            let Some((at, value)) = known.get(part) else { continue };
            // O que a pessoa está mudando agora é ainda mais novo.
            let is_writing = self.settings.interface.looks.contains_key(part)
                && !self.is_noted(part, &before[part]);
            if *at <= self.look_at(part) || is_writing {
                continue;
            }
            self.looks.wanted.remove(part);
            if is_picture(part) && *value != before[part] {
                match serde_json::from_str::<Option<Face>>(value) {
                    Ok(Some(_)) => {
                        self.looks.wanted.insert(part, (*at, value.clone()));
                        continue;
                    }
                    Ok(None) => self.change_picture(part, None),
                    Err(_) => {}
                }
            }
            self.wear_words(part, value);
            worn.push((part, *at));
        }
        if worn.is_empty() {
            return;
        }
        let mine = self.my_look();
        for (part, at) in worn {
            self.stamp(part, at, &mine[part]);
        }
        self.save_look();
    }

    fn wear_words(&mut self, part: &str, value: &str) {
        let it = &mut self.settings.interface;
        match part {
            NAME => {
                let name = serde_json::from_str::<String>(value).unwrap_or_default();
                let name = clean_name(&name);
                if !name.is_empty() {
                    it.nickname = name;
                }
            }
            PHRASE => {
                if let Ok(phrase) = serde_json::from_str::<String>(value) {
                    it.phrase = clean_phrase(&phrase);
                }
            }
            MOOD => {
                if let Ok((mood, until)) = serde_json::from_str::<(String, Option<u64>)>(value) {
                    let is_over = until.is_some_and(|until| until <= now());
                    let mood = if is_over { Mood::Online } else { Mood::from_code(&mood) };
                    mood.code().clone_into(&mut it.mood);
                    it.mood_until = until.filter(|_| !is_over);
                }
            }
            GAME => it.show_game = serde_json::from_str(value).unwrap_or(it.show_game),
            MUSIC => it.show_music = serde_json::from_str(value).unwrap_or(it.show_music),
            _ => {}
        }
    }

    fn change_picture(&mut self, part: &str, made: Option<Made>) {
        match part {
            PHOTO => self.change_photo(made),
            EFFECT => self.change_effect(made),
            _ => self.change_banner(made),
        }
    }

    /// Se há algo aqui mais novo que o que este servidor tem, manda.
    fn send_look(&mut self, seed: &[u8; 32], index: usize, server: PublicKey) {
        let mine = self.my_look();
        let me = self.identity.as_ref().map(|identity| identity.key());
        let Some((at, theirs)) = self.looks.theirs.get(&server) else { return };
        let (mut all, mut has_news) = (theirs.clone(), false);
        for (part, value) in &mine {
            let stamp = self.settings.interface.looks.get(*part);
            let Some(stamp) = stamp.filter(|_| self.is_noted(part, value)) else { continue };
            if stamp.at <= theirs.get(*part).map_or(0, |(at, _)| *at) {
                continue;
            }
            // Uma imagem só se anuncia depois de estar lá, para o outro poder buscá-la.
            let mut members = self.hubs.lives[index].state.members.iter();
            let is_there = members
                .find(|member| Some(member.key) == me)
                .is_some_and(|member| json(&face_of(part, member)) == *value);
            if is_picture(part) && !is_there {
                continue;
            }
            all.insert((*part).to_owned(), (stamp.at, value.clone()));
            has_news = true;
        }
        if !has_news {
            return;
        }
        let at = now().max(at + 1);
        let sealed = seal_own(seed, json(&all).as_bytes()).map(|it| STANDARD.encode(it));
        let Some(sealed) = sealed.filter(|sealed| sealed.len() <= Likeness::MOST) else { return };
        self.hubs.lives[index].keep(Likeness { at, sealed });
        self.looks.theirs.insert(server, (at, all));
        self.remember_look(at);
    }

    /// Para o próximo servidor saber se o que trago é velho.
    fn remember_look(&mut self, at: u64) {
        if at > self.settings.interface.look_at {
            self.settings.interface.look_at = at;
            self.save_look();
        }
    }

    /// Busca as imagens que mudaram em outro computador, em um servidor que já as tenha.
    fn ask_pictures(&mut self, seed: [u8; 32]) {
        let me = self.identity.as_ref().map(|identity| identity.key());
        for (part, (_, value)) in &self.looks.wanted {
            let part = *part;
            let is_asked = self.looks.asked.get(part);
            if is_asked.is_some_and(|(it, at)| it == value && at.elapsed() < AGAIN) {
                continue;
            }
            let Ok(Some(face)) = serde_json::from_str::<Option<Face>>(value) else { continue };
            let found = self.hubs.lives.iter().enumerate().find_map(|(index, live)| {
                let state = &live.state;
                let mut mine = state.members.iter().filter(|it| Some(it.key) == me);
                let is_there = state.phase == Phase::Open
                    && mine.any(|member| face_of(part, member) == Some(&face));
                Some((state.key.filter(|_| is_there)?, self.place_of(index)?))
            });
            let Some((server, address)) = found else { continue };
            self.looks.asked.insert(part, (value.clone(), Instant::now()));
            let (list, value) = (self.looks.arrived.clone(), value.clone());
            let device = self.device.clone();
            std::thread::spawn(move || {
                let me = Key::from_seed(seed)?.on_device(&device);
                let get = |hash: &str, most| fetch((&address, &me, server), hash, most).ok();
                let photo = get(&face.still, Face::MOST_STILL)?;
                let motion = match &face.motion {
                    Some(motion) => Some(get(motion, Face::MOST_MOTION)?),
                    None => None,
                };
                let mut list = list.lock().unwrap_or_else(PoisonError::into_inner);
                list.push((part, value, Made { photo, motion }));
                Some(())
            });
        }
    }

    fn take_pictures(&mut self) {
        let arrived = {
            let mut list = self.looks.arrived.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::take(&mut *list)
        };
        for (part, value, made) in arrived {
            // Pode ter mudado de novo enquanto ela vinha.
            let wanted = self.looks.wanted.get(part).filter(|(_, it)| *it == value);
            let Some((at, _)) = wanted.cloned() else { continue };
            self.looks.wanted.remove(part);
            self.change_picture(part, Some(made));
            let mine = self.my_look();
            self.stamp(part, at, &mine[part]);
            self.save_look();
        }
    }
}
