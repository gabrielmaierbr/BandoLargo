//! Estado do aplicativo e o que cada comando faz.

use std::fmt;
use std::time::{Duration, Instant};

use bandolargo_audio::{Cue, Cues, Engine, Flow, devices};
use bandolargo_i18n::{Language, Texts};
use bandolargo_network::{
    End, Event, Invite, Network, Outcome, PeerId, Refusal, Turn, check_stun, clean_name,
};
use bandolargo_session::Change;
use bandolargo_storage::{Settings, Store, ThemeChoice};
use iced::keyboard::{self, Key, key};
use iced::{Element, Subscription, Task, Theme, clipboard, system, theme::Mode, window};

use crate::call::Call;
use crate::ui::call::CallView;
use crate::ui::home::Home;
use crate::ui::lobby::Lobby;
use crate::ui::preferences::{Preferences, Tab};
use crate::ui::theme;

/// Com microfone aberto a tela acompanha a voz.
const TICK: Duration = Duration::from_millis(50);
/// Quanto tempo o botão mostra “Copiado”.
const COPIED: Duration = Duration::from_secs(2);
/// Quanto tempo uma novidade da chamada fica à vista.
const NEWS: Duration = Duration::from_secs(8);

/// Aparelho no seletor. Sem `id` é o padrão do sistema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceChoice {
    pub id: Option<String>,
    pub name: String,
}

impl fmt::Display for DeviceChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    Nickname(String),
    Invite(String),
    Paste,
    Pasted(Option<String>),
    PrepareRoom,
    PrepareJoin,
    DismissNotice,
    Back,
    JoinMuted(bool),
    Enter,
    Input(DeviceChoice),
    Output(DeviceChoice),
    ToggleMic,
    ToggleDeafen,
    CopyInvite,
    RenewInvite,
    /// Sai. A sala fica com os outros.
    Leave,
    /// Abre ou fecha o menu ao lado de Sair.
    LeaveMenu,
    /// Pergunta antes de algo sem volta.
    Ask(Question),
    /// Desiste da pergunta.
    Never,
    /// Confirma a pergunta.
    Confirm,
    TogglePeople,
    Approval(bool),
    Decide(PeerId, bool),
    MakeHost(PeerId),
    Internet(bool),
    Stun(String),
    TurnServer(String),
    TurnUser(String),
    TurnPassword(String),
    TestStun,
    Tested(Outcome),
    OpenSettings,
    OpenVoice,
    CloseSettings,
    Tab(Tab),
    Language(Language),
    Theme(ThemeChoice),
    SystemTheme(Mode),
    SoundsEnabled(bool),
    SoundsVolume(u8),
    TryCue(Cue),
    Persist,
    Escape,
    Tick,
    CloseWindow(window::Id),
}

/// O que precisa de confirmação.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Question {
    EndRoom,
    Remove(PeerId),
}

enum Stage {
    Home,
    /// Com convite, para entrar. Sem ele, para criar.
    Lobby(Option<Invite>, Option<Engine>),
    Call(Box<Call>),
}

pub struct App {
    settings: Settings,
    /// `None` quando não há onde gravar.
    store: Option<Store>,
    not_saved: bool,
    language: Language,
    system_dark: bool,
    stage: Stage,
    tab: Option<Tab>,
    invite: String,
    bad_invite: bool,
    notice: Option<String>,
    inputs: Vec<DeviceChoice>,
    outputs: Vec<DeviceChoice>,
    copied: Option<Instant>,
    question: Option<Question>,
    leave_menu: bool,
    /// Painel de pessoas à vista.
    people_open: bool,
    /// Novidade da chamada, como a troca de anfitrião.
    news: Option<(String, Instant)>,
    /// Resultado do teste de conexão.
    test: Option<String>,
    speaking: Vec<PeerId>,
    cues: Option<Cues>,
    /// Ainda sem apelido gravado.
    welcome: bool,
}

impl App {
    pub fn open() -> (Self, Task<Message>) {
        let store = Store::beside_program().ok();
        let settings = store.as_ref().map(Store::load).unwrap_or_default();
        let cues = Cues::open(settings.audio.output.clone(), settings.sounds.volume);
        (Self::new(settings, store, Some(cues)), system::theme().map(Message::SystemTheme))
    }

    fn new(settings: Settings, store: Option<Store>, cues: Option<Cues>) -> Self {
        let chosen = settings.interface.language.as_deref().and_then(Language::from_locale);
        Self {
            language: chosen.unwrap_or_else(Language::detect),
            welcome: settings.interface.nickname.is_empty(),
            settings,
            store,
            not_saved: false,
            system_dark: true,
            stage: Stage::Home,
            tab: None,
            invite: String::new(),
            bad_invite: false,
            notice: None,
            inputs: Vec::new(),
            outputs: Vec::new(),
            copied: None,
            question: None,
            leave_menu: false,
            people_open: false,
            news: None,
            test: None,
            speaking: Vec::new(),
            cues,
        }
    }

    const fn t(&self) -> &'static Texts {
        self.language.texts()
    }

    pub fn title(&self) -> String {
        match &self.stage {
            Stage::Call(call) if !call.snapshot.room.is_empty() => {
                format!("{} · BandoLargo", call.snapshot.room)
            }
            _ => "BandoLargo".to_owned(),
        }
    }

    const fn is_dark(&self) -> bool {
        match self.settings.interface.theme {
            ThemeChoice::Dark => true,
            ThemeChoice::Light => false,
            ThemeChoice::System => self.system_dark,
        }
    }

    pub fn theme(&self) -> Theme {
        theme::new(self.is_dark())
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Nickname(name) => self.settings.interface.nickname = name,
            Message::Invite(text) => (self.invite, self.bad_invite) = (text, false),
            Message::Paste => return clipboard::read().map(Message::Pasted),
            Message::Pasted(text) => {
                if let Some(text) = text {
                    self.invite = text.trim().to_owned();
                    self.bad_invite = self.invite.parse::<Invite>().is_err();
                }
            }
            Message::PrepareRoom => self.prepare(None),
            Message::PrepareJoin => match self.invite.parse() {
                Ok(invite) => self.prepare(Some(invite)),
                Err(()) => self.bad_invite = true,
            },
            Message::DismissNotice => (self.notice, self.news) = (None, None),
            Message::Back => self.stage = Stage::Home,
            Message::JoinMuted(muted) => {
                self.settings.audio.join_muted = muted;
                self.persist();
            }
            Message::Enter => self.enter(),
            Message::Input(choice) => {
                if let Some(engine) = self.engine() {
                    engine.choose_input(choice.id.clone());
                }
                self.settings.audio.input = choice.id;
                self.persist();
            }
            Message::Output(choice) => {
                if let Some(engine) = self.engine() {
                    engine.choose_output(choice.id.clone());
                }
                if let Some(cues) = &self.cues {
                    cues.choose_output(choice.id.clone());
                }
                self.settings.audio.output = choice.id;
                self.persist();
            }
            Message::ToggleMic => {
                if let Stage::Call(call) = &mut self.stage
                    && let Some(change) = call.toggle_mic()
                {
                    self.play(cue_of(change));
                }
            }
            Message::ToggleDeafen => {
                if let Stage::Call(call) = &mut self.stage {
                    let change = call.toggle_deafen();
                    self.play(cue_of(change));
                }
            }
            Message::CopyInvite => {
                if let Stage::Call(call) = &self.stage
                    && let Some(invite) = &call.snapshot.invite
                {
                    self.copied = Some(Instant::now());
                    return clipboard::write(invite.to_string());
                }
            }
            Message::RenewInvite => {
                if let Stage::Call(call) = &self.stage {
                    call.room().renew_invite();
                    self.copied = None;
                }
            }
            Message::Leave => {
                self.play(Cue::CallLeaveSelf);
                self.close_call(false);
            }
            Message::LeaveMenu => self.leave_menu = !self.leave_menu,
            Message::Ask(question) => {
                self.leave_menu = false;
                self.question = Some(question);
            }
            Message::Never => self.question = None,
            Message::Confirm => match self.question.take() {
                Some(Question::EndRoom) => {
                    self.play(Cue::CallEnded);
                    self.close_call(true);
                }
                Some(Question::Remove(id)) => self.with_room(|room| room.remove(id)),
                None => {}
            },
            Message::TogglePeople => self.people_open = !self.people_open,
            Message::Approval(on) => self.with_room(|room| room.set_approval(on)),
            Message::Decide(id, yes) => self.with_room(|room| room.decide(id, yes)),
            Message::MakeHost(id) => self.with_room(|room| room.make_host(id)),
            Message::Internet(on) => {
                self.settings.network.internet = on;
                self.persist();
            }
            Message::Stun(server) => (self.settings.network.stun, self.test) = (server, None),
            Message::TurnServer(server) => self.settings.network.turn_server = server,
            Message::TurnUser(user) => self.settings.network.turn_user = user,
            Message::TurnPassword(password) => self.settings.network.turn_password = password,
            Message::TestStun => {
                self.test = Some(self.t().settings.testing.to_owned());
                let server = self.settings.network.stun.trim().to_owned();
                // Pode levar alguns segundos: roda fora da tela.
                return Task::future(async move {
                    let (sender, answer) = iced::futures::channel::oneshot::channel();
                    std::thread::spawn(move || sender.send(check_stun(&server)));
                    Message::Tested(answer.await.unwrap_or(Outcome::Silent))
                });
            }
            Message::Tested(outcome) => {
                let t = &self.t().settings;
                self.test = Some(match outcome {
                    Outcome::Answered(address) => (t.test_ok)(&address.ip().to_string()),
                    Outcome::Silent => t.test_silent.to_owned(),
                });
            }
            Message::OpenSettings => self.open_settings(Tab::Look),
            Message::OpenVoice => self.open_settings(Tab::Voice),
            Message::CloseSettings => self.close_settings(),
            Message::Tab(tab) => self.tab = Some(tab),
            Message::Language(language) => {
                self.language = language;
                self.settings.interface.language = Some(language.code().to_owned());
                self.list_devices();
                self.persist();
            }
            Message::Theme(theme) => {
                self.settings.interface.theme = theme;
                self.persist();
            }
            Message::SystemTheme(mode) => self.system_dark = mode != Mode::Light,
            Message::SoundsEnabled(on) => {
                self.settings.sounds.enabled = on;
                self.persist();
            }
            Message::SoundsVolume(volume) => {
                self.settings.sounds.volume = volume;
                if let Some(cues) = &self.cues {
                    cues.set_volume(volume);
                }
            }
            Message::TryCue(cue) => {
                if let Some(cues) = &mut self.cues {
                    cues.play(cue);
                }
            }
            Message::Persist => self.persist(),
            Message::Escape => self.escape(),
            Message::Tick => self.tick(),
            Message::CloseWindow(id) => {
                self.persist();
                if let Stage::Call(call) = std::mem::replace(&mut self.stage, Stage::Home) {
                    call.leave();
                }
                return window::close(id);
            }
        }
        Task::none()
    }

    fn escape(&mut self) {
        if self.question.take().is_some() || std::mem::take(&mut self.leave_menu) {
            return;
        }
        if self.tab.is_some() {
            self.close_settings();
        } else if matches!(self.stage, Stage::Lobby(..)) {
            self.stage = Stage::Home;
        }
    }

    /// Os campos de texto só são gravados aqui.
    fn close_settings(&mut self) {
        self.tab = None;
        self.test = None;
        self.persist();
    }

    fn with_room(&self, run: impl FnOnce(&bandolargo_network::Room)) {
        if let Stage::Call(call) = &self.stage {
            run(call.room());
        }
    }

    fn network(&self) -> Network {
        let net = &self.settings.network;
        let filled = |text: &str| Some(text.trim().to_owned()).filter(|text| !text.is_empty());
        Network {
            internet: net.internet,
            stun: filled(&net.stun),
            turn: filled(&net.turn_server).map(|server| Turn {
                server,
                user: net.turn_user.trim().to_owned(),
                password: net.turn_password.clone(),
            }),
            only_turn: false,
        }
    }

    const fn engine(&self) -> Option<&Engine> {
        match &self.stage {
            Stage::Home => None,
            Stage::Lobby(_, engine) => engine.as_ref(),
            Stage::Call(call) => Some(call.engine()),
        }
    }

    fn persist(&mut self) {
        let saved = self.store.as_ref().is_some_and(|store| store.save(&self.settings).is_ok());
        self.not_saved = !saved;
    }

    /// Com o áudio total desligado, só a confirmação dele toca.
    fn play(&mut self, cue: Cue) {
        let deafened = matches!(&self.stage, Stage::Call(call) if call.mute().is_deafened());
        if !self.settings.sounds.enabled || (deafened && cue != Cue::DeafenOn) {
            return;
        }
        if let Some(cues) = &mut self.cues {
            cues.play(cue);
        }
    }

    fn list_devices(&mut self) {
        let list = |flow, default: &str| {
            let default = DeviceChoice { id: None, name: default.to_owned() };
            let found = devices(flow).unwrap_or_default();
            let found = found.into_iter().map(|d| DeviceChoice { id: Some(d.id), name: d.name });
            std::iter::once(default).chain(found).collect()
        };
        let default = self.t().lobby.system_default;
        self.inputs = list(Flow::Input, default);
        self.outputs = list(Flow::Output, default);
    }

    fn open_settings(&mut self, tab: Tab) {
        self.list_devices();
        self.tab = Some(tab);
    }

    fn prepare(&mut self, invite: Option<Invite>) {
        self.settings.interface.nickname = clean_name(&self.settings.interface.nickname);
        if self.settings.interface.nickname.is_empty() {
            return;
        }
        self.persist();
        self.notice = None;
        self.list_devices();
        let audio = &self.settings.audio;
        match Engine::start(audio.input.clone(), audio.output.clone()) {
            Ok(engine) => self.stage = Stage::Lobby(invite, Some(engine)),
            Err(error) => self.notice = Some((self.t().end.failed)(&error.to_string())),
        }
    }

    fn enter(&mut self) {
        self.settings.interface.nickname = clean_name(&self.settings.interface.nickname);
        let name = self.settings.interface.nickname.clone();
        if name.is_empty() {
            return;
        }
        self.persist();
        self.welcome = false;
        let Stage::Lobby(invite, Some(engine)) = std::mem::replace(&mut self.stage, Stage::Home)
        else {
            return;
        };
        let muted = self.settings.audio.join_muted;
        let call = match invite {
            Some(invite) => Ok(Call::join(engine, invite, &name, muted, self.network())),
            None => {
                let room = (self.t().room.name)(&name);
                Call::host(engine, &name, &room, muted, self.network())
            }
        };
        match call {
            Ok(call) => self.stage = Stage::Call(Box::new(call)),
            Err(error) => self.notice = Some((self.t().end.failed)(&error)),
        }
    }

    /// Volta ao início. `for_all` encerra a sala dos outros também.
    fn close_call(&mut self, for_all: bool) {
        self.copied = None;
        self.question = None;
        self.leave_menu = false;
        self.people_open = false;
        self.news = None;
        self.speaking.clear();
        if let Stage::Call(call) = std::mem::replace(&mut self.stage, Stage::Home) {
            // A despedida leva um instante. A tela não espera.
            std::thread::spawn(move || if for_all { call.close() } else { call.leave() });
        }
    }

    fn tick(&mut self) {
        if self.copied.is_some_and(|at| at.elapsed() > COPIED) {
            self.copied = None;
        }
        if self.news.as_ref().is_some_and(|(_, at)| at.elapsed() > NEWS) {
            self.news = None;
        }
        let Stage::Call(call) = &mut self.stage else { return };
        let events = call.refresh();
        self.speaking.clear();
        let people = &call.snapshot.people;
        self.speaking.extend(people.iter().map(|p| p.id).filter(|id| call.is_speaking(*id)));
        for event in events {
            match event {
                Event::Entered => self.play(Cue::CallJoinSelf),
                Event::Joined(_) => self.play(Cue::CallJoinPeer),
                Event::Left(_) => self.play(Cue::CallLeavePeer),
                Event::Over(end) => {
                    self.play(Cue::CallEnded);
                    self.notice = self.explain(&end);
                    self.close_call(false);
                    return;
                }
                Event::Arrived => self.play(Cue::MessagePrivate),
                Event::HostChanged(id) => {
                    self.play(Cue::MessageGroup);
                    self.news = self.new_host(id).map(|text| (text, Instant::now()));
                }
            }
        }
    }

    fn new_host(&self, id: PeerId) -> Option<String> {
        let Stage::Call(call) = &self.stage else { return None };
        let t = &self.t().room;
        match call.snapshot.people.iter().find(|person| person.id == id) {
            Some(person) => Some((t.new_host)(&person.name)),
            None => Some(t.you_host.to_owned()),
        }
    }

    fn explain(&self, end: &End) -> Option<String> {
        let t = &self.t().end;
        Some(match end {
            End::Mine => return None,
            End::Closed => t.closed.to_owned(),
            End::Lost => t.lost.to_owned(),
            End::Refused(Refusal::WrongInvite) => t.wrong_invite.to_owned(),
            End::Refused(Refusal::Full) => t.full.to_owned(),
            End::Refused(Refusal::Denied) => t.denied.to_owned(),
            End::Removed => t.removed.to_owned(),
            End::Refused(Refusal::Version) => t.version.to_owned(),
            End::Unreachable => t.unreachable.to_owned(),
            End::NoDirectPath => t.no_path.to_owned(),
            End::Failed(reason) => (t.failed)(reason),
        })
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let keys = keyboard::listen().filter_map(|event| match event {
            keyboard::Event::KeyPressed { key, modifiers, repeat: false, .. } => {
                match key.as_ref() {
                    Key::Named(key::Named::Escape) => Some(Message::Escape),
                    Key::Character("m") if modifiers.command() => Some(Message::ToggleMic),
                    Key::Character("d") if modifiers.command() => Some(Message::ToggleDeafen),
                    _ => None,
                }
            }
            _ => None,
        });
        let mut all = vec![
            keys,
            window::close_requests().map(Message::CloseWindow),
            system::theme_changes().map(Message::SystemTheme),
        ];
        if !matches!(self.stage, Stage::Home) {
            all.push(iced::time::every(TICK).map(|_| Message::Tick));
        }
        Subscription::batch(all)
    }

    fn lobby(&self) -> Lobby<'_> {
        let creating = matches!(self.stage, Stage::Lobby(None, _));
        Lobby {
            t: self.t(),
            nickname: &self.settings.interface.nickname,
            creating,
            inputs: &self.inputs,
            outputs: &self.outputs,
            input: self.settings.audio.input.as_deref(),
            output: self.settings.audio.output.as_deref(),
            level: self.engine().map_or(0.0, |engine| engine.mic_level().fraction()),
            has_microphone: self.engine().is_none_or(Engine::has_microphone),
            muted: self.settings.audio.join_muted,
            internet: self.settings.network.internet,
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        let t = self.t();
        if let Some(tab) = self.tab {
            return Preferences {
                t,
                tab,
                language: self.language,
                theme: self.settings.interface.theme,
                sounds: &self.settings.sounds,
                not_saved: self.not_saved,
                devices: self.lobby(),
                network: &self.settings.network,
                test: self.test.as_deref(),
                show_level: self.engine().is_some(),
            }
            .view();
        }
        match &self.stage {
            Stage::Home => Home {
                t,
                dark: self.is_dark(),
                nickname: &self.settings.interface.nickname,
                invite: &self.invite,
                bad_invite: self.bad_invite,
                notice: self.notice.as_deref(),
                welcome: self.welcome,
            }
            .view(),
            Stage::Lobby(..) => self.lobby().view(),
            Stage::Call(call) => CallView {
                t,
                dark: self.is_dark(),
                nickname: &self.settings.interface.nickname,
                snapshot: &call.snapshot,
                mute: call.mute(),
                speaking: &self.speaking,
                am_speaking: call.am_speaking(),
                has_microphone: call.engine().has_microphone(),
                has_output: call.engine().has_output(),
                copied: self.copied.is_some(),
                question: self.question,
                leave_menu: self.leave_menu,
                people_open: self.people_open,
                news: self.news.as_ref().map(|(text, _)| text.as_str()),
            }
            .view(),
        }
    }
}

const fn cue_of(change: Change) -> Cue {
    match change {
        Change::MicOff => Cue::MicOff,
        Change::MicOn => Cue::MicOn,
        Change::DeafenOn => Cue::DeafenOn,
        Change::DeafenOff => Cue::DeafenOff,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(name: &str) -> App {
        let mut settings = Settings::default();
        settings.interface.nickname = name.to_owned();
        App::new(settings, None, None)
    }

    fn call(app: &App) -> &Call {
        match &app.stage {
            Stage::Call(call) => call,
            _ => panic!("fora da chamada: {:?}", app.notice),
        }
    }

    /// Anda com os dois até acontecer.
    fn until(apps: [&mut App; 2], what: &str, done: impl Fn(&App, &App) -> bool) {
        let limit = Instant::now() + Duration::from_secs(12);
        let [a, b] = apps;
        while !done(a, b) {
            assert!(Instant::now() < limit, "não aconteceu: {what}");
            std::thread::sleep(TICK);
            let _ = a.update(Message::Tick);
            let _ = b.update(Message::Tick);
        }
    }

    #[test]
    fn bad_invite_and_missing_name_stay_home() {
        let mut app = app(" ");
        let _ = app.update(Message::PrepareRoom);
        assert!(matches!(app.stage, Stage::Home));
        let _ = app.update(Message::Pasted(Some("qualquer coisa".into())));
        assert!(app.bad_invite);
        let _ = app.update(Message::PrepareJoin);
        assert!(app.bad_invite && matches!(app.stage, Stage::Home));
    }

    /// Dois programas completos, com microfone e rede de verdade. Quem escuta fica com o áudio
    /// total desligado, para não dar microfonia.
    #[test]
    #[ignore = "usa o microfone deste computador"]
    fn two_programs_talk() {
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        let _ = ana.update(Message::PrepareRoom);
        let _ = ana.update(Message::Enter);
        until([&mut ana, &mut leo], "convite", |ana, _| call(ana).snapshot.invite.is_some());
        let invite = call(&ana).snapshot.invite.clone().unwrap().to_string();
        let _ = leo.update(Message::Pasted(Some(invite)));
        let _ = leo.update(Message::PrepareJoin);
        let _ = leo.update(Message::Enter);
        let _ = leo.update(Message::ToggleDeafen);
        until([&mut ana, &mut leo], "conexão", |ana, leo| {
            let met = |app: &App| call(app).snapshot.people.iter().any(|p| p.connected);
            met(ana) && met(leo) && call(ana).snapshot.people[0].deafened
        });
        let start = Instant::now();
        until([&mut ana, &mut leo], "voz", |_, _| start.elapsed() > Duration::from_secs(5));
        let heard = &call(&leo).snapshot.people[0];
        let stats = call(&leo).engine().stats();
        println!("recebidos {} perdidos {} {stats:?}", heard.voice_received, heard.voice_lost);
        assert!(heard.voice_received > 400 && heard.voice_lost < 5);
        assert!(stats.latency < Duration::from_millis(120), "{stats:?}");
        assert_eq!(call(&ana).snapshot.people[0].voice_received, 0, "mudo não pode enviar");

        // Encerrar para todos pede confirmação.
        let _ = ana.update(Message::Ask(Question::EndRoom));
        assert!(matches!(ana.stage, Stage::Call(_)));
        let _ = ana.update(Message::Confirm);
        until([&mut ana, &mut leo], "aviso", |_, leo| leo.notice.is_some());
        assert_eq!(leo.notice.as_deref(), Some(leo.t().end.closed));
        assert!(matches!(leo.stage, Stage::Home));
    }
}
