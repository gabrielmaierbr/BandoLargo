//! O que a 0.20.0 trouxe aos servidores: convites, apelidos, bots e a música deles, o canal de quem
//! está ausente e quem está escrevendo. E os lembretes, que são só meus.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use iced::Task;
use nekoyobu_audio::{Music as Playing, Volume, note};
use nekoyobu_hub::{Ask, BotKey, Invitation, Key, Music, Phase, Rest, Stream, fetch};
use nekoyobu_network::{Mood, PublicKey, clean_name};
use nekoyobu_storage::Reminder;

use super::alerts::Topic;
use super::hosting::local_port;
use super::hubs::{HubDialog, HubMessage, HubPage};
use super::{App, Message, Stage};
use crate::friends::Other;
use crate::journal::now;
use crate::marks;
use crate::ui::friends::FriendsMessage;
use crate::ui::widgets::shorten;

/// Quanto a música pode estar fora do ponto certo antes de pular para ele.
const APART: u64 = 1200;
/// Depois de abrir, o tempo de encontrar quem já estava online.
const SETTLING: Duration = Duration::from_secs(30);
/// Letras de uma mensagem que um lembrete repete.
const REMINDED: usize = 200;

#[derive(Debug, Clone)]
pub enum MoreMessage {
    /// Por quantas horas vale o convite novo, quantas pessoas, e com que cargo.
    Hours(Option<u32>),
    Uses(Option<u32>),
    Grade(Option<i64>),
    Invite,
    /// Copia o endereço com o convite.
    Copy(String),
    DropInvite(String),
    /// Abre o apelido desta pessoa, neste servidor da lista.
    Nick(usize, PublicKey),
    NickName(String),
    NickColor(Option<u8>),
    SaveNick,
    BotName(String),
    BotGrade(i64),
    MakeBot,
    CopyBot,
    BotHelp,
    DropBot(PublicKey),
    /// Para onde vai quem fica parado, no servidor à vista.
    Rest(Option<Rest>),
    StopMusic,
    MusicVolume(u8),
    /// Lembra de uma mensagem daqui a tantos segundos.
    Remind(Which, u64),
    /// Vai aonde está a mensagem de um lembrete.
    Remember(usize),
    Forget(usize),
}

/// A mensagem que se quer lembrar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    /// No servidor à vista.
    Post(i64),
    /// Na conversa com este amigo, pelo lugar dela.
    Line(PublicKey, usize),
}

/// O que se escolhe nos quadros.
#[derive(Default)]
pub struct More {
    pub hours: Option<u32>,
    pub uses: Option<u32>,
    pub grade: Option<i64>,
    pub nick: String,
    pub color: Option<u8>,
    pub bot: String,
    pub bot_grades: Vec<i64>,
    /// A chave do bot que acabou de ser criado. Some ao fechar o quadro.
    pub made: Option<BotKey>,
    pub copied: Option<Instant>,
    /// Quando falei pela última vez, para saber se estou parado.
    spoke: Option<Instant>,
    jukebox: Jukebox,
    /// O lembrete que já tocou.
    reminded: Option<u64>,
}

type Arrived = Arc<Mutex<Option<(String, Option<Arc<Vec<u8>>>)>>>;

/// A música do canal de voz em que estou.
#[derive(Default)]
struct Jukebox {
    /// O arquivo que já está aqui, pelo resumo.
    kept: Option<(String, Arc<Vec<u8>>)>,
    loading: Option<String>,
    arrived: Arrived,
    playing: Option<(String, Playing)>,
    /// O que toca ao vivo, e de onde vem o som.
    live: Option<(Stream, Playing)>,
    volume: Volume,
}

impl App {
    pub(super) fn more(&mut self, message: MoreMessage) -> Task<Message> {
        let index = self.shown();
        let ask = |app: &Self, ask| {
            if let Some(live) = index.and_then(|index| app.hubs.lives.get(index)) {
                live.ask(ask);
            }
        };
        match message {
            MoreMessage::Hours(hours) => self.hubs.more.hours = hours,
            MoreMessage::Uses(uses) => self.hubs.more.uses = uses,
            MoreMessage::Grade(grade) => self.hubs.more.grade = grade,
            MoreMessage::Invite => {
                let More { hours, uses, grade, .. } = self.hubs.more;
                ask(self, Ask::Invite { hours, uses, grade });
                return self.hub(HubMessage::Open(None));
            }
            MoreMessage::Copy(code) => {
                let saved = index.and_then(|index| self.settings.servers.get(index));
                let Some(address) = saved.and_then(|saved| {
                    if saved.here {
                        super::hosting::code_of(saved)
                    } else {
                        Some(saved.address.clone())
                    }
                }) else {
                    return Task::none();
                };
                self.news = Topic::Done.tell(self.t().hub.invite_copied);
                return iced::clipboard::write(format!("{address}#{code}"));
            }
            MoreMessage::DropInvite(code) => ask(self, Ask::DropInvite { code }),
            MoreMessage::Nick(index, key) => {
                let live = self.hubs.lives.get(index);
                let member =
                    live.and_then(|live| live.state.members.iter().find(|it| it.key == key));
                let Some(member) = member else { return Task::none() };
                let nick = member.real.is_some().then(|| member.name.clone());
                let color = member.color;
                let open = self.hub(HubMessage::Open(Some(HubDialog::Nick(index, key))));
                (self.hubs.more.nick, self.hubs.more.color) = (nick.unwrap_or_default(), color);
                return open;
            }
            MoreMessage::NickName(name) => self.hubs.more.nick = name,
            MoreMessage::NickColor(color) => self.hubs.more.color = color,
            MoreMessage::SaveNick => {
                let Some(HubDialog::Nick(index, key)) = self.hubs.dialog else {
                    return Task::none();
                };
                let name = Some(clean_name(&self.hubs.more.nick)).filter(|name| !name.is_empty());
                if let Some(live) = self.hubs.lives.get(index) {
                    live.ask(Ask::Nick { key, name, color: self.hubs.more.color });
                }
                return self.hub(HubMessage::Open(None));
            }
            MoreMessage::BotName(name) => self.hubs.more.bot = name,
            MoreMessage::BotGrade(id) => {
                let grades = &mut self.hubs.more.bot_grades;
                if grades.contains(&id) {
                    grades.retain(|it| *it != id);
                } else {
                    grades.push(id);
                }
            }
            MoreMessage::MakeBot => self.make_bot(index),
            MoreMessage::CopyBot => {
                if let Some(bot) = &self.hubs.more.made {
                    let text = bot.to_string();
                    self.hubs.more.copied = Some(Instant::now());
                    return iced::clipboard::write(text);
                }
            }
            MoreMessage::BotHelp => {
                nekoyobu_window::open_link(crate::ui::preferences::BOTS);
            }
            MoreMessage::DropBot(key) => ask(self, Ask::DropBot { key }),
            MoreMessage::Rest(rest) => ask(self, Ask::Rest(rest)),
            MoreMessage::StopMusic => {
                if let Some((index, voice)) = self.voice_place() {
                    self.hubs.lives[index].ask(Ask::Stop { voice });
                }
            }
            MoreMessage::MusicVolume(volume) => {
                self.settings.sounds.music = volume.min(100);
                self.hubs.more.jukebox.volume.set_percent(volume.into());
            }
            MoreMessage::Remind(about, seconds) => self.remind(about, seconds),
            MoreMessage::Remember(at) => return self.remember(at),
            MoreMessage::Forget(at) => {
                if at < self.settings.reminders.len() {
                    self.settings.reminders.remove(at);
                    self.persist();
                }
            }
        }
        Task::none()
    }

    /// O segredo nasce aqui: o servidor só recebe a parte pública da chave.
    fn make_bot(&mut self, index: Option<usize>) {
        let name = clean_name(&self.hubs.more.bot);
        let live = index.and_then(|index| self.hubs.lives.get(index));
        let saved = index.and_then(|index| self.settings.servers.get(index));
        let (Some(live), Some(saved)) = (live, saved) else { return };
        let (Some(server), Ok(seed)) = (live.state.key, Key::random_seed()) else { return };
        // De um servidor que fica no computador de alguém, o bot só se liga nesse mesmo computador.
        let is_inside = saved.here || saved.address.parse::<nekoyobu_hub::Address>().is_err();
        let address = if is_inside {
            format!("127.0.0.1:{}", local_port(server))
        } else {
            saved.address.clone()
        };
        let bot = BotKey { address, server, seed };
        let Some(key) = bot.key().filter(|_| !name.is_empty()) else { return };
        let grades = std::mem::take(&mut self.hubs.more.bot_grades);
        live.ask(Ask::NewBot { key: key.public(), name, grades });
        self.hubs.more.bot.clear();
        self.hubs.more.made = Some(bot);
    }

    /// Conta que estou escrevendo a quem vai ler. Invisível, ninguém fica sabendo.
    pub(super) fn tell_writing(&mut self) {
        if !self.mood().is_visible() || !self.talk.chat.tells_writing() {
            return;
        }
        if let Some(Other::Hub(key)) = self.talking {
            let live = self.hubs.lives.iter().find(|live| live.state.key == Some(key));
            let Some(live) = live.filter(|live| live.rewriting.is_none()) else { return };
            if let Some(channel) = live.channel.filter(|_| live.state.is_newest) {
                live.ask(Ask::Typing { channel });
            }
            return;
        }
        let to = self.talk.chat.to.as_ref().and_then(|to| to.id);
        self.with_line(|room| room.typing(to));
    }

    /// Toca o que toca no canal de voz em que estou, no ponto em que está para todos.
    pub(super) fn follow_music(&mut self) {
        let place = self.voice_place();
        let music = place.and_then(|(index, voice)| {
            let (music, at) = self.hubs.lives[index].state.music(voice)?;
            let stream = self.hubs.lives[index].state.streams.get(&voice).cloned();
            Some((music.clone(), at, stream.filter(|_| music.live)))
        });
        let volume = self.settings.sounds.music;
        let is_quiet = |by: PublicKey| self.blocked.iter().any(|(key, _)| *key == by);
        let music = music.filter(|(music, ..)| !is_quiet(music.by));
        let hub = place.and_then(|(index, _)| {
            self.hubs.lives[index].state.key.and_then(|key| Some((key, self.hub_place(key)?)))
        });
        let Stage::Call(call) = &self.stage else {
            let box_ = &mut self.hubs.more.jukebox;
            (box_.playing, box_.live) = (None, None);
            return;
        };
        let box_ = &mut self.hubs.more.jukebox;
        let Some((music, at, stream)) = music else {
            (box_.playing, box_.live) = (None, None);
            return;
        };
        if music.live {
            box_.playing = None;
            let is_same = |stream: &Stream| {
                box_.live.as_ref().is_some_and(|(known, _)| Arc::ptr_eq(known, stream))
            };
            if let Some(stream) = stream.filter(|it| !is_same(it)) {
                box_.volume.set_percent(volume.into());
                let speakers = call.engine().speakers();
                let playing = speakers.play_live(stream.clone(), box_.volume.clone());
                box_.live = Some((stream, playing));
            }
            return;
        }
        box_.live = None;
        let arrived = box_.arrived.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some((sha256, Some(data))) = arrived {
            box_.kept = Some((sha256, data));
        }
        if let Some((sha256, playing)) = &box_.playing
            && *sha256 == music.sha256
        {
            let here = u64::try_from(playing.position().as_millis()).unwrap_or(0);
            // No começo ela ainda está enchendo: um instante de atraso é normal.
            if here == 0 || here.abs_diff(at) < APART {
                return;
            }
        }
        box_.playing = None;
        if let Some((_, data)) = box_.kept.as_ref().filter(|(sha256, _)| *sha256 == music.sha256) {
            if let Some(sound) = note::Sound::read(data) {
                box_.volume.set_percent(volume.into());
                let speakers = call.engine().speakers();
                let from = Duration::from_millis(at);
                let playing = speakers.play_music(sound, box_.volume.clone(), from);
                box_.playing = Some((music.sha256, playing));
            }
            return;
        }
        // Uma tentativa por música: se não veio, fica sem ela.
        if box_.loading.as_ref() == Some(&music.sha256) {
            return;
        }
        let Some((server, (_, address, me))) = hub else { return };
        box_.loading = Some(music.sha256.clone());
        let arrived = box_.arrived.clone();
        std::thread::spawn(move || {
            let data = fetch((&address, &me, server), &music.sha256, Music::BIGGEST).ok();
            let found = Some((music.sha256, data.map(Arc::new)));
            *arrived.lock().unwrap_or_else(PoisonError::into_inner) = found;
        });
    }

    /// O que toca onde estou, para a tela, e se posso pará-la.
    pub fn my_music(&self) -> Option<(&Music, u64, bool)> {
        let (index, voice) = self.voice_place()?;
        let state = &self.hubs.lives[index].state;
        let (music, at) = state.music(voice)?;
        let me = self.identity.as_ref().map(|identity| identity.key());
        Some((music, at, state.can(me, nekoyobu_hub::Power::People)))
    }

    /// Parado há tempo na voz, vou para o canal de quem está ausente, com o microfone fechado.
    pub(super) fn follow_rest(&mut self, idle: Option<Duration>) {
        let Some((index, voice)) = self.voice_place() else {
            self.hubs.more.spoke = None;
            return;
        };
        let Stage::Call(call) = &self.stage else { return };
        let spoke = self.hubs.more.spoke.get_or_insert_with(Instant::now).elapsed();
        // Quem mostra algo, ou joga com um controle, não está ausente.
        let is_busy = call.sharing().is_some() || call.camera().is_some_and(|it| it.on_air);
        let is_busy = is_busy || self.suggested_game().is_some();
        let state = &self.hubs.lives[index].state;
        let Some(rest) = state.rest.filter(|rest| rest.voice != voice && !is_busy) else { return };
        let limit = Duration::from_secs(u64::from(rest.minutes) * 60);
        if idle.is_none_or(|idle| idle < limit) || spoke < limit {
            return;
        }
        let me = self.identity.as_ref().map(|identity| identity.key());
        let place = state.voices.iter().find(|it| it.id == rest.voice);
        let place = place.filter(|it| it.locked != Some(true));
        let may = |it: &nekoyobu_hub::VoiceChannel| me.is_some_and(|me| it.allowed.contains(&me));
        let Some(name) = place.filter(|it| may(it)).map(|it| it.name.clone()) else { return };
        self.move_to(index, rest.voice, false);
        if self.voice_place() != Some((index, rest.voice)) {
            return;
        }
        if let Stage::Call(call) = &mut self.stage
            && !call.mute().is_mic_muted()
        {
            call.toggle_mic();
        }
        self.news = Topic::Server.tell((self.t().hub.rested)(&name));
    }

    /// Anota que estou falando.
    pub(super) fn follow_speech(&mut self) {
        if matches!(&self.stage, Stage::Call(call) if call.am_speaking()) {
            self.hubs.more.spoke = Some(Instant::now());
        }
    }

    fn remind(&mut self, about: Which, seconds: u64) {
        let reminder = match about {
            Which::Post(id) => self.shown().and_then(|index| {
                let live = self.hubs.lives.get(index)?;
                let said = live.said(id)?;
                let member = live.state.members.iter().find(|it| it.key == said.author);
                Some(Reminder {
                    name: member.map_or(&said.name, |it| &it.name).clone(),
                    text: said.text().to_owned(),
                    server: live.state.key?.to_string(),
                    channel: said.post.channel,
                    ..Reminder::default()
                })
            }),
            Which::Line(key, at) => self.circle.talk(key).and_then(|talk| {
                let line = talk.chat.lines.get(at)?;
                let friend = key.to_string();
                let (name, text) = (line.name.clone(), line.text.clone());
                Some(Reminder { name, text, friend, ..Reminder::default() })
            }),
        };
        let Some(reminder) = reminder else { return };
        let text = shorten(&marks::plain(&reminder.text), REMINDED);
        let at = now() / 1000 + seconds;
        let all = &mut self.settings.reminders;
        all.push(Reminder { at, text, ..reminder });
        all.sort_by_key(|it| it.at);
        all.truncate(Reminder::MOST);
        self.persist();
        let words = (self.t().chat.remind_set)(&crate::ui::staff::span(seconds));
        self.news = Topic::Reminder.tell(words);
    }

    /// O mais antigo dos que já chegaram à hora.
    pub(super) fn due(&self) -> Option<(usize, &Reminder)> {
        let now = now() / 1000;
        self.settings.reminders.iter().enumerate().find(|(_, it)| it.at <= now)
    }

    /// Um lembrete chegou à hora: avisa uma vez.
    pub(super) fn follow_reminders(&mut self) {
        let due = self.due().map(|(_, it)| it.at);
        if due.is_some() && self.hubs.more.reminded != due {
            self.is_calling |= !self.focused;
            self.play(nekoyobu_audio::Cue::MessagePrivate);
        }
        self.hubs.more.reminded = due;
    }

    fn remember(&mut self, at: usize) -> Task<Message> {
        if at >= self.settings.reminders.len() {
            return Task::none();
        }
        let reminder = self.settings.reminders.remove(at);
        self.persist();
        if let Ok(key) = reminder.friend.parse() {
            return self.update(Message::Friends(FriendsMessage::Open(key)));
        }
        let index = self.settings.servers.iter().position(|it| it.key == reminder.server);
        let Some(index) = index else { return Task::none() };
        let is_open =
            self.hubs.lives.get(index).is_some_and(|live| live.state.phase == Phase::Open);
        if is_open {
            return self.update(Message::Hub(HubMessage::OpenChannel(index, reminder.channel)));
        }
        self.hub(HubMessage::Go(Some(HubPage::Talk(index))))
    }

    /// Este amigo acabou de ficar online, e eu pedi para saber.
    pub(super) fn tell_online(&mut self, key: PublicKey, was: bool) {
        let live = self.circle.lives.get(&key);
        let is_here =
            live.is_some_and(|live| live.is_online() && live.mood().is_some_and(Mood::is_visible));
        // Ao abrir o programa, quem já estava aqui não acabou de chegar.
        let has_just_opened = !cfg!(test) && super::mood::open_for() < SETTLING;
        if was || !is_here || has_just_opened {
            return;
        }
        let hex = key.to_string();
        let friend = self.settings.friends.iter().find(|it| it.key == hex && it.tells);
        let Some(name) = friend.map(|friend| shorten(&friend.name, 24)) else { return };
        if self.is_busy() {
            return;
        }
        self.news = Topic::Friend.tell((self.t().friends.came_online)(&name));
        self.is_calling |= !self.focused;
        self.play(nekoyobu_audio::Cue::FriendRequest);
    }
}

/// Ao abrir ou fechar um quadro, o que se escolhia nele recomeça.
pub fn open(app: &mut App, dialog: Option<HubDialog>) {
    let more = &mut app.hubs.more;
    (more.made, more.copied) = (None, None);
    match dialog {
        Some(HubDialog::Invite) => {
            (more.hours, more.uses, more.grade) = (Some(24), None, None);
        }
        Some(HubDialog::Bot) => {
            more.bot.clear();
            more.bot_grades.clear();
        }
        _ => {}
    }
}

/// Por quanto tempo vale um convite, em horas, e quantas pessoas ele deixa entrar.
pub const HOURS: [Option<u32>; 5] = [Some(1), Some(24), Some(7 * 24), Some(30 * 24), None];
pub const USES: [Option<u32>; 5] = [Some(1), Some(5), Some(10), Some(50), None];

/// Quanto falta para um convite vencer, em segundos.
pub fn left(invite: &Invitation) -> Option<u64> {
    Some(invite.until?.saturating_sub(now()) / 1000)
}

#[cfg(test)]
impl App {
    pub(super) fn is_music_playing(&self) -> bool {
        let box_ = &self.hubs.more.jukebox;
        box_.playing.is_some() || box_.live.is_some()
    }

    /// Como se eu não falasse há este tempo.
    pub(super) fn silent_since(&mut self, time: Duration) {
        self.hubs.more.spoke = Instant::now().checked_sub(time);
    }
}
