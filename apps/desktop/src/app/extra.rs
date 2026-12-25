//! O que se faz com uma mensagem de um servidor além de ler: responder, fixar, votar e denunciar.
//! E os sons do grupo, que tocam para quem está no mesmo canal de voz.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use bandolargo_audio::jingle;
use bandolargo_hub::{Ask, Key, Mode, Poll, Post, Report, Sound, fetch, upload_bytes};
use bandolargo_network::{PublicKey, clean_name};
use iced::Task;
use iced::widget::operation::focus;

use super::hubs::{HubDialog, HubMessage, Live};
use super::{App, Message, SafetyMessage, Stage, dialog, in_background};
use crate::people::is_silenced;
use crate::ui::chat::FIELD;
use crate::ui::widgets::shorten;
use crate::{journal, report};

/// Sons tocando ao mesmo tempo, e de sobra: quem toca nunca é o último a soltar a memória.
const RECENT: usize = 12;

#[derive(Debug, Clone)]
pub enum ExtraMessage {
    /// A próxima que eu escrever responde a esta.
    Reply(i64),
    StopReply,
    /// Em um canal de atendimento, com quem falo. `None` é com todos.
    To(Option<PublicKey>),
    Pin(i64, bool),
    Question(String),
    Choice(usize, String),
    Many(bool),
    /// Manda a enquete.
    Poll,
    /// Marca esta opção, ou a desmarca.
    Vote(i64, u8),
    ClosePoll(i64),
    Reason(String),
    /// Avisa quem cuida do servidor.
    Report(i64),
    /// Salva a mensagem em um arquivo, para a polícia.
    Save(i64),
    CloseReport(i64),
    AddSound,
    /// O arquivo escolhido, já no servidor, ou por que não deu.
    SoundSent(PublicKey, String, Result<String, Failed>),
    DropSound(i64),
    PlaySound(i64),
    /// Só para mim, em Gerenciar.
    Hear(i64),
    SoundsVolume(u8),
}

/// Por que um som não foi para o servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failed {
    Unknown,
    Empty,
    Sending,
}

/// A mensagem que estou respondendo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replying {
    pub id: i64,
    pub channel: i64,
    pub name: String,
    pub text: String,
    of: String,
}

/// Uma enquete sendo escrita. Há sempre um campo vazio no fim, até o máximo.
#[derive(Debug, Clone)]
pub struct Draft {
    pub question: String,
    pub options: Vec<String>,
    pub many: bool,
}

impl Default for Draft {
    fn default() -> Self {
        Self { question: String::new(), options: vec![String::new(); 2], many: false }
    }
}

impl Draft {
    fn choose(&mut self, at: usize, text: String) {
        let Some(option) = self.options.get_mut(at) else { return };
        *option = text;
        if self.options.last().is_some_and(|it| !it.is_empty()) && self.options.len() < Poll::MOST {
            self.options.push(String::new());
        }
    }

    pub fn ready(&self) -> Option<Poll> {
        Poll::draft(&self.question, &self.options, self.many)
    }
}

type Samples = Arc<[f32]>;

/// Os sons do servidor em que estou falando.
#[derive(Default)]
pub struct Jingles {
    /// Como vieram, pelo resumo do arquivo.
    packed: Arc<Mutex<HashMap<String, Arc<Vec<u8>>>>>,
    loading: Arc<Mutex<HashSet<String>>>,
    /// Abertos, para tocar já.
    ready: Arc<Mutex<Vec<Samples>>>,
    recent: VecDeque<Samples>,
    /// O último, e quem o tocou.
    pub last: Option<(i64, PublicKey)>,
}

#[cfg(test)]
impl Jingles {
    pub fn heard(&self) -> usize {
        self.recent.len()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Live {
    fn reply_to(&mut self, id: i64) -> bool {
        self.stop_rewriting();
        let Some(said) = self.said(id) else { return false };
        self.replying = Some(Replying {
            id,
            channel: said.post.channel,
            name: said.name.clone(),
            text: said.text().to_owned(),
            of: said.post.signature.clone(),
        });
        true
    }

    /// A resposta em andamento, se for na conversa à vista.
    pub fn answering(&self) -> Option<&Replying> {
        self.replying.as_ref().filter(|it| Some(it.channel) == self.channel)
    }

    /// Com quem falo no canal de atendimento à vista.
    pub fn only(&self) -> Option<PublicKey> {
        self.channel.and_then(|channel| self.to_in(channel))
    }

    pub(super) fn to_in(&self, channel: i64) -> Option<PublicKey> {
        let is_desk = self.state.channel(channel)?.mode == Some(Mode::Tickets);
        self.to.filter(|(of, _)| is_desk && *of == channel).map(|(_, to)| to)
    }

    /// Prende à mensagem a que ela responde.
    pub(super) fn bind(&mut self, me: &Key, server: PublicKey, post: Post) -> Post {
        match self.replying.take_if(|it| it.channel == post.channel) {
            Some(reply) => post.replying(me, server, reply.id, reply.of),
            None => post,
        }
    }

    #[cfg(test)]
    pub fn reply_for_photo(&mut self, id: i64) {
        assert!(self.reply_to(id));
    }
}

impl App {
    pub(super) fn extra(&mut self, message: ExtraMessage) -> Task<Message> {
        // Isto não depende de que página está aberta.
        let message = match message {
            // Volta do servidor para todos, eu junto.
            ExtraMessage::PlaySound(id) => {
                if let Some((index, _)) = self.voice_place() {
                    self.hubs.lives[index].ask(Ask::PlaySound { id });
                }
                return Task::none();
            }
            ExtraMessage::SoundsVolume(volume) => {
                self.settings.sounds.group = volume;
                if let Some(cues) = &self.cues {
                    cues.set_jingles(volume);
                }
                return Task::none();
            }
            ExtraMessage::SoundSent(key, name, sent) => {
                self.sound_sent(key, name, sent);
                return Task::none();
            }
            message => message,
        };
        let Some(index) = self.shown() else { return Task::none() };
        let live = &mut self.hubs.lives[index];
        // Enquanto os arquivos sobem, a quem eles vão não muda.
        let is_to = matches!(
            message,
            ExtraMessage::Reply(_) | ExtraMessage::StopReply | ExtraMessage::To(_)
        );
        if is_to && live.sending.is_some() {
            return Task::none();
        }
        match message {
            ExtraMessage::To(to) => {
                live.to = live.channel.zip(to);
                return focus(FIELD);
            }
            ExtraMessage::Reply(id) => {
                if live.reply_to(id) {
                    return focus(FIELD);
                }
            }
            ExtraMessage::StopReply => live.replying = None,
            ExtraMessage::Pin(id, on) => live.ask(Ask::Pin { id, on }),
            ExtraMessage::Question(text) => self.hubs.poll.question = text,
            ExtraMessage::Choice(at, text) => self.hubs.poll.choose(at, text),
            ExtraMessage::Many(on) => self.hubs.poll.many = on,
            ExtraMessage::Poll => self.send_poll(index),
            ExtraMessage::Vote(id, option) => {
                let me = self.identity.as_ref().map(|identity| identity.key());
                let Some((me, said)) = me.zip(live.said(id)) else { return Task::none() };
                let Some(poll) = &said.post.poll else { return Task::none() };
                let mine = said.tally.as_ref().map_or(&[][..], |tally| tally.of(me));
                let mut options: Vec<_> = if poll.many { mine.to_vec() } else { Vec::new() };
                if mine.contains(&option) {
                    options.retain(|it| *it != option);
                } else {
                    options.push(option);
                }
                live.ask(Ask::Vote { id, options });
            }
            ExtraMessage::ClosePoll(id) => live.ask(Ask::ClosePoll { id }),
            ExtraMessage::Reason(text) => {
                self.hubs.reason = text.chars().take(Report::LONGEST).collect();
            }
            ExtraMessage::Report(id) => {
                let reason = std::mem::take(&mut self.hubs.reason);
                live.ask(Ask::Report { id, reason });
                self.hubs.dialog = None;
                self.news = Some((self.t().hub.report_sent.to_owned(), Instant::now()));
            }
            ExtraMessage::Save(id) => return self.save_said(index, id),
            ExtraMessage::CloseReport(id) => live.ask(Ask::CloseReport { id }),
            ExtraMessage::AddSound => return self.choose_sound(index),
            ExtraMessage::DropSound(id) => live.ask(Ask::DropSound { id }),
            ExtraMessage::Hear(id) => self.open_sound(index, id),
            // Já tratadas acima.
            ExtraMessage::PlaySound(_)
            | ExtraMessage::SoundsVolume(_)
            | ExtraMessage::SoundSent(..) => {}
        }
        Task::none()
    }

    fn sound_sent(&mut self, key: PublicKey, name: String, sent: Result<String, Failed>) {
        let t = &self.t().hub;
        let words = match sent {
            Ok(sha256) => {
                if let Some(index) = self.hub_index(key) {
                    self.hubs.lives[index].ask(Ask::AddSound { name, sha256 });
                }
                return;
            }
            Err(Failed::Unknown) => t.sound_unknown,
            Err(Failed::Empty) => t.sound_empty,
            Err(Failed::Sending) => t.send_failed,
        };
        self.news = Some((words.to_owned(), Instant::now()));
    }

    fn send_poll(&mut self, index: usize) {
        let live = &self.hubs.lives[index];
        let (Some(server), Some(channel)) = (live.state.key, live.channel) else { return };
        if self.is_too_soon(index, channel) {
            return;
        }
        let Some(poll) = self.hubs.poll.ready() else { return };
        let text = poll.text();
        self.post_in_hub(server, channel, text, Vec::new(), Some(poll));
        self.hubs.dialog = None;
    }

    /// A mensagem, com a assinatura de quem a escreveu, em uma página para levar às autoridades.
    fn save_said(&self, index: usize, id: i64) -> Task<Message> {
        let live = &self.hubs.lives[index];
        let Some((said, server)) = live.said(id).zip(live.state.key) else { return Task::none() };
        let place = live.channel_name(said.post.channel).unwrap_or_default();
        let place = format!("{} · {place}", live.state.server);
        let page = report::of_message(self.t(), (&place, server), said, journal::now());
        let chosen = dialog(self.main, |dialog| {
            let dialog = dialog.set_file_name("denuncia-bandolargo.html");
            dialog.add_filter("HTML", &["html"]).save_file()
        });
        chosen.then(move |file| {
            let Some(path) = file.map(|file| file.path().to_owned()) else { return Task::none() };
            let page = page.clone();
            in_background(move || {
                let done = std::fs::write(&path, page).is_ok();
                if done {
                    bandolargo_window::reveal(&path);
                }
                done
            })
            .map(|done| Message::Safety(SafetyMessage::Saved(Some(done == Some(true)))))
        })
    }

    fn choose_sound(&self, index: usize) -> Task<Message> {
        let Some(key) = self.hubs.lives[index].state.key else { return Task::none() };
        let Some((_, address, _)) = self.hub_place(key) else { return Task::none() };
        let Some(seed) = self.seed else { return Task::none() };
        let chosen = dialog(self.main, |dialog| {
            dialog.add_filter("MP3, WAV, OGG, FLAC", &["mp3", "wav", "ogg", "flac"]).pick_file()
        });
        chosen.then(move |file| {
            let Some(path) = file.map(|file| file.path().to_owned()) else { return Task::none() };
            let (address, name) = (address.clone(), name_of(&path));
            in_background(move || {
                let me = Key::from_seed(seed).ok_or(Failed::Sending)?;
                send_sound((&address, &me, key), &path)
            })
            .map(move |sent| {
                let sent = sent.unwrap_or(Err(Failed::Sending));
                let sent = ExtraMessage::SoundSent(key, name.clone(), sent);
                Message::Hub(HubMessage::Extra(sent))
            })
        })
    }

    /// Alguém tocou um som no canal em que estou.
    pub(super) fn hear_sound(&mut self, index: usize, id: i64, by: PublicKey) {
        self.hubs.jingles.last = Some((id, by));
        let deafened = matches!(&self.stage, Stage::Call(call) if call.mute().is_deafened());
        let is_hushed = self.blocked.iter().any(|(key, _)| *key == by)
            || is_silenced(&self.settings.people, by);
        if !deafened && !is_hushed && self.settings.sounds.group > 0 {
            self.open_sound(index, id);
        }
    }

    /// Abre este som, trazendo antes se ainda não veio, e o põe para tocar.
    fn open_sound(&self, index: usize, id: i64) {
        let live = &self.hubs.lives[index];
        let Some(sound) = live.state.sounds.iter().find(|it| it.id == id).cloned() else { return };
        let Some((_, address, me)) = live.state.key.and_then(|key| self.hub_place(key)) else {
            return;
        };
        let Some(server) = live.state.key else { return };
        let jingles = &self.hubs.jingles;
        let (packed, ready) = (jingles.packed.clone(), jingles.ready.clone());
        std::thread::spawn(move || {
            let known = lock(&packed).get(&sound.sha256).cloned();
            let start = Instant::now();
            let data = known.or_else(|| {
                let data = fetch((&address, &me, server), &sound.sha256, Sound::BIGGEST).ok()?;
                let data = Arc::new(data);
                lock(&packed).insert(sound.sha256.clone(), data.clone());
                Some(data)
            })?;
            let samples = jingle::unpack(&data)?;
            // Tarde demais, a graça já passou.
            if start.elapsed().as_secs() < 3 {
                lock(&ready).push(samples);
            }
            Some(())
        });
    }

    /// Toca o que ficou pronto, e traz antes da hora os sons do canal de voz em que estou.
    pub(super) fn follow_sounds(&mut self) {
        let ready = std::mem::take(&mut *lock(&self.hubs.jingles.ready));
        for samples in ready {
            if let Some(cues) = &mut self.cues {
                cues.play_jingle(&samples);
            }
            let recent = &mut self.hubs.jingles.recent;
            recent.push_back(samples);
            if recent.len() > RECENT {
                recent.pop_front();
            }
        }
        let Some((index, _)) = self.voice_place() else {
            self.hubs.jingles.last = None;
            return;
        };
        let state = &self.hubs.lives[index].state;
        let jingles = &self.hubs.jingles;
        let missing: Vec<_> = {
            let mut packed = lock(&jingles.packed);
            packed.retain(|hash, _| state.sounds.iter().any(|it| it.sha256 == *hash));
            let mut loading = lock(&jingles.loading);
            let all = state.sounds.iter().map(|it| &it.sha256);
            all.filter(|it| !packed.contains_key(*it) && loading.insert((*it).clone()))
                .cloned()
                .collect()
        };
        let Some(server) = state.key.filter(|_| !missing.is_empty()) else { return };
        let Some((_, address, me)) = self.hub_place(server) else { return };
        let (packed, loading) = (jingles.packed.clone(), jingles.loading.clone());
        std::thread::spawn(move || {
            for hash in missing {
                match fetch((&address, &me, server), &hash, Sound::BIGGEST) {
                    Ok(data) => _ = lock(&packed).insert(hash.clone(), Arc::new(data)),
                    // Não insiste sem parar: tenta de novo mais tarde.
                    Err(_) => std::thread::sleep(std::time::Duration::from_secs(20)),
                }
                lock(&loading).remove(&hash);
            }
        });
    }
}

/// O nome do arquivo, sem o tipo.
pub(super) fn name_of(path: &Path) -> String {
    let name = path.file_stem().map(|name| name.to_string_lossy().replace(['_', '-'], " "));
    let name = clean_name(&shorten(name.as_deref().unwrap_or("").trim(), 24));
    if name.is_empty() { "?".to_owned() } else { name }
}

pub(super) fn send_sound(
    place: (&bandolargo_hub::Address, &Key, PublicKey),
    path: &Path,
) -> Result<String, Failed> {
    let data = jingle::pack(path).map_err(|trouble| match trouble {
        jingle::Trouble::Unknown => Failed::Unknown,
        jingle::Trouble::Empty => Failed::Empty,
    })?;
    upload_bytes(place, &data).map_err(|_| Failed::Sending)
}

/// O que preparar ao abrir um destes quadros.
pub(super) fn open(app: &mut App, dialog: Option<HubDialog>) {
    match dialog {
        Some(HubDialog::Poll) => app.hubs.poll = Draft::default(),
        Some(HubDialog::Report(_)) => app.hubs.reason.clear(),
        Some(HubDialog::Pins) => {
            let live = app.shown().map(|index| &app.hubs.lives[index]);
            if let Some((live, channel)) = live.and_then(|live| Some((live, live.channel?))) {
                live.ask(Ask::Pins { channel });
            }
        }
        _ => {}
    }
}
