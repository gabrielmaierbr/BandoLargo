//! Quem vai usar o programa: a escolha do perfil ao abrir, o PIN dele, e a troca sem fechar.

use std::path::PathBuf;
use std::sync::Arc;

use iced::widget::image::Handle;
use iced::widget::{Id, operation};
use iced::{Task, window};
use nekoyobu_audio::Cues;
use nekoyobu_hub::Phase;
use nekoyobu_storage::pin::{self, Trouble};
use nekoyobu_storage::profiles::{self, Profile};
use nekoyobu_storage::{Interface, Settings, Store, place};

use super::alerts::Told;
use super::alerts::Topic;
use super::carry::{self, Luggage};
use super::{App, Message, Stage};
use crate::pictures::Film;
use crate::portraits;
use crate::ui::friends::FriendsMessage;
use crate::ui::gate::PIN_FIELD;

/// Um perfil na tela de escolha.
#[derive(Debug, Clone)]
pub struct Shown {
    pub profile: Profile,
    pub photo: Option<Handle>,
    pub film: Option<Arc<Film>>,
}

impl Shown {
    /// A foto, ou o quadro de agora.
    pub fn face(&self) -> Option<&Handle> {
        self.film.as_deref().map(Film::now).or(self.photo.as_ref())
    }
}

#[derive(Debug, Clone, Default)]
pub enum Step {
    #[default]
    Choose,
    /// Falta o PIN deste, para entrar ou para apagar.
    Pin { id: String, removes: bool },
    /// Apagar este, que não tem PIN?
    Remove(String),
    /// A conta deste perfil não vale mais neste computador.
    Unlinked,
    /// Ela entrou em outro computador, e este deu lugar.
    Elsewhere,
    /// Um arquivo escolhido, que precisa do código dele.
    Import(Arc<Vec<u8>>),
}

/// Ninguém entrou ainda.
#[derive(Debug, Clone, Default)]
pub struct Gate {
    pub all: Vec<Shown>,
    pub step: Step,
    pub typed: String,
    pub trouble: Option<Trouble>,
    /// O código do arquivo não abriu.
    pub is_wrong: bool,
    /// Os botões de apagar estão à vista.
    pub managing: bool,
}

#[derive(Debug, Clone)]
pub enum GateMessage {
    Pick(String),
    Typed(String),
    /// Confirma o que está escrito.
    Enter,
    Back,
    New,
    Import,
    Read(Option<Arc<Vec<u8>>>),
    Manage,
    AskRemove(String),
    Remove,
}

/// Pôr, trocar ou tirar o PIN do perfil aberto.
#[derive(Debug, Clone, Default)]
pub struct PinForm {
    pub old: String,
    pub new: String,
    pub again: String,
    pub trouble: Option<Trouble>,
    /// É para tirar: só falta o PIN de agora.
    pub drops: bool,
}

#[derive(Debug, Clone)]
pub enum PinMessage {
    Open,
    /// Pergunta o PIN de agora, para tirá-lo.
    AskRemove,
    Old(String),
    New(String),
    Again(String),
    Save,
    Remove,
    Close,
}

fn show(root: &std::path::Path) -> Vec<Shown> {
    let all = profiles::all(root).into_iter().map(|profile| {
        let photo = profile.photo.clone().map(Handle::from_bytes);
        let film = profile.motion.as_deref().and_then(portraits::film).map(Arc::new);
        Shown { profile, photo, film }
    });
    all.collect()
}

/// O que se sabe antes de alguém entrar: a aparência do primeiro perfil, e se o programa se atualiza.
fn plain_settings(root: Option<PathBuf>) -> Settings {
    let known = root.map(|root| Store::at(&root).load().interface).unwrap_or_default();
    let Interface { language, theme, window, auto_update, .. } = known;
    let interface =
        Interface { language, theme, window, auto_update, friends: false, ..Interface::default() };
    Settings { interface, ..Settings::default() }
}

/// O que abrir: as preferências, a pasta delas e, se for preciso escolher, a porta. `hidden`: o
/// sistema abriu o programa, e ninguém está olhando.
pub fn arrive(hidden: bool) -> (Settings, Option<Store>, Option<Gate>) {
    let root = place::root();
    let all = root.as_deref().map(show).unwrap_or_default();
    let last = root.as_deref().map(profiles::last).unwrap_or_default();
    let has_choice = all.len() > 1 || all.iter().any(|it| it.profile.has_pin);
    let open = |id: &str| {
        place::choose(id);
        let store = Store::open().ok();
        (store.as_ref().map(Store::load).unwrap_or_default(), store)
    };
    let is_out = |store: &Option<Store>| store.as_ref().is_some_and(Store::is_unlinked);
    let unlinked = |root, all| {
        place::choose("");
        (plain_settings(root), None, Some(Gate { all, step: Step::Unlinked, ..Gate::default() }))
    };
    if !has_choice {
        let (settings, store) = open("");
        if is_out(&store) {
            return unlinked(root, all);
        }
        return (settings, store, None);
    }
    let is_free = all.iter().any(|it| it.profile.id == last && !it.profile.has_pin);
    if is_free {
        // Sem ninguém para escolher, ou voltando de uma troca de versão no meio da chamada.
        let (settings, store) = open(&last);
        if !is_out(&store) && (hidden || settings.interface.resume.is_some()) {
            return (settings, store, None);
        }
        place::choose("");
    }
    (plain_settings(root), None, Some(Gate { all, ..Gate::default() }))
}

impl App {
    /// O que passa com a porta fechada: ela, a janela, o ícone e a versão nova.
    pub(super) const fn passes_gate(message: &Message) -> bool {
        matches!(
            message,
            Message::Gate(_)
                | Message::Frame(_)
                | Message::SystemTheme(_)
                | Message::Focused(..)
                | Message::Moved(..)
                | Message::Resized(..)
                | Message::WindowSettled(_)
                | Message::CloseWindow(_)
                | Message::Away(_)
                | Message::Tray(_)
                | Message::Walk { .. }
                | Message::Go(_)
                | Message::Escape
                | Message::FollowUpdates
                | Message::Updated(_)
                | Message::DownloadUpdate
                | Message::InstallUpdate
                | Message::Dismiss(Told::Update(_))
        )
    }

    /// Alguma foto da escolha se mexe, e há alguém olhando.
    pub(super) fn is_gate_moving(&self) -> bool {
        let gate = self.gate.as_ref().filter(|_| self.focused && !self.away);
        gate.is_some_and(|gate| gate.all.iter().any(|shown| shown.film.is_some()))
    }

    pub(super) fn gate(&mut self, message: GateMessage) -> Task<Message> {
        let Some(gate) = &mut self.gate else { return Task::none() };
        let Some(root) = place::root() else { return Task::none() };
        let find = |gate: &Gate, id: &str| {
            gate.all.iter().any(|it| it.profile.id == id && it.profile.has_pin)
        };
        match message {
            GateMessage::Pick(id) if find(gate, &id) => {
                (gate.typed, gate.trouble) = Default::default();
                gate.trouble = pin::wait(&profiles::folder(&root, &id)).map(Trouble::Wait);
                gate.step = Step::Pin { id, removes: false };
                return operation::focus(Id::new(PIN_FIELD));
            }
            GateMessage::Pick(id) => return self.enter_profile(&id),
            GateMessage::Typed(typed) => {
                (gate.typed, gate.trouble, gate.is_wrong) = (typed, None, false);
            }
            GateMessage::Enter => return self.confirm(),
            GateMessage::Back => {
                let all = show(&root);
                let managing = gate.managing && all.len() > 1;
                *gate = Gate { managing, all, ..Gate::default() };
            }
            GateMessage::New => match profiles::create(&root) {
                Ok(id) => return self.enter_profile(&id),
                Err(_) => gate.trouble = Some(Trouble::Broken),
            },
            GateMessage::Import => {
                return carry::choose(self.main).map(|file| Message::Gate(GateMessage::Read(file)));
            }
            GateMessage::Read(Some(file)) => {
                (gate.step, gate.typed, gate.is_wrong) = (Step::Import(file), String::new(), false);
                return operation::focus(Id::new(PIN_FIELD));
            }
            GateMessage::Read(None) => gate.trouble = Some(Trouble::Broken),
            GateMessage::Manage => gate.managing = !gate.managing,
            GateMessage::AskRemove(id) => {
                (gate.typed, gate.trouble) = Default::default();
                let removes = true;
                gate.step =
                    if find(gate, &id) { Step::Pin { id, removes } } else { Step::Remove(id) };
                return operation::focus(Id::new(PIN_FIELD));
            }
            GateMessage::Remove => {
                if let Step::Remove(id) = &gate.step {
                    let id = id.clone();
                    self.remove_profile(&root, &id);
                }
            }
        }
        Task::none()
    }

    fn confirm(&mut self) -> Task<Message> {
        let Some((gate, root)) = self.gate.as_mut().zip(place::root()) else { return Task::none() };
        match gate.step.clone() {
            Step::Pin { id, removes } => {
                let answer = pin::unlock(&profiles::folder(&root, &id), &gate.typed);
                gate.typed.clear();
                match answer {
                    Err(trouble) => gate.trouble = Some(trouble),
                    Ok(()) if removes => {
                        pin::lock();
                        self.remove_profile(&root, &id);
                    }
                    Ok(()) => return self.enter_profile(&id),
                }
            }
            Step::Import(file) => {
                let Some(luggage) = Luggage::open(&file, &gate.typed) else {
                    gate.is_wrong = true;
                    return Task::none();
                };
                let Ok(id) = profiles::create(&root) else {
                    gate.trouble = Some(Trouble::Broken);
                    return Task::none();
                };
                return self.arrive_with(&id, luggage);
            }
            Step::Choose | Step::Remove(_) | Step::Unlinked | Step::Elsewhere => {}
        }
        Task::none()
    }

    fn remove_profile(&mut self, root: &std::path::Path, id: &str) {
        // Um servidor daqui pode ter ficado ligado, com os dados dentro da pasta.
        self.stop_hosting();
        let is_gone = profiles::remove(root, id).is_ok();
        if let Some(gate) = &mut self.gate {
            let all = show(root);
            *gate = Gate {
                // Sobrou só um: não há mais o que gerenciar.
                managing: all.len() > 1,
                all,
                trouble: (!is_gone).then_some(Trouble::Broken),
                ..Gate::default()
            };
        }
    }

    /// Outra pessoa, na mesma janela.
    fn replace(&mut self, settings: Settings, store: Option<Store>, gate: Option<Gate>) {
        let mut next = Self::new(settings, store, self.cues.take());
        next.gate = gate;
        next.main = self.main;
        next.tray = self.tray.take();
        next.starts = self.starts;
        next.servers = std::mem::take(&mut self.servers);
        (next.focused, next.away) = (self.focused, self.away);
        next.maximized = self.maximized;
        // Uma versão nova é do programa, e não de quem entrou: o que já foi baixado continua valendo.
        next.update = std::mem::take(&mut self.update);
        next.downloads = self.downloads;
        next.told = std::mem::take(&mut self.told);
        next.told.retain(|told| matches!(told, Told::Update(_)));
        (next.system_dark, next.system_contrast) = (self.system_dark, self.system_contrast);
        next.portraits.is_still = self.portraits.is_still;
        // Só há algum se a conta entrou em outro computador: os amigos continuam nele até alguém
        // entrar aqui de novo, e o perfil que não for o dono o desliga.
        next.hubs.hosted = std::mem::take(&mut self.hubs.hosted);
        *self = next;
        self.follow_tray();
    }

    pub(super) fn enter_profile(&mut self, id: &str) -> Task<Message> {
        place::choose(id);
        if let Some(root) = place::root() {
            profiles::set_last(&root, id);
        }
        let store = Store::open().ok();
        if store.as_ref().is_some_and(Store::is_unlinked) {
            place::choose("");
            pin::lock();
            self.show_unlinked();
            return Task::none();
        }
        let settings = store.as_ref().map(Store::load).unwrap_or_default();
        let settings = if settings.interface.terms == 0 && settings.interface.language.is_none() {
            // Um perfil novo começa com a aparência que já estava na tela.
            let Interface { language, theme, .. } = self.settings.interface.clone();
            Settings { interface: Interface { language, theme, ..settings.interface }, ..settings }
        } else {
            settings
        };
        let (output, volume) = (settings.audio.output.clone(), settings.sounds.volume);
        self.cues = self.cues.take().map(|_| Cues::open(output, volume));
        let updates = settings.interface.auto_update;
        self.replace(settings, store, None);
        let begun = self.begin_profile();
        let updates = if updates { Task::done(Message::FollowUpdates) } else { Task::none() };
        Task::batch([begun, updates])
    }

    /// Diz, no lugar da escolha, que a conta não vale mais aqui.
    pub(super) fn show_unlinked(&mut self) {
        let all = place::root().as_deref().map(show).unwrap_or_default();
        self.gate = Some(Gate { all, step: Step::Unlinked, ..Gate::default() });
    }

    /// Volta à escolha. O perfil de agora fica fechado, como se o programa tivesse saído.
    pub(super) fn leave_profile(&mut self) -> Task<Message> {
        self.persist();
        let farewell = self.circle.close();
        if let Stage::Call(call) = std::mem::replace(&mut self.stage, Stage::Home) {
            call.leave();
        }
        farewell.into_iter().for_each(|thread| _ = thread.join());
        self.stop_hosting();
        crate::journal::settle(std::time::Duration::from_secs(2));
        let float = self.float.take().map_or_else(Task::none, window::close);
        let float = Task::batch([float, self.overlay.close()]);
        pin::lock();
        place::choose("");
        let root = place::root();
        let all = root.as_deref().map(show).unwrap_or_default();
        self.replace(plain_settings(root), None, Some(Gate { all, ..Gate::default() }));
        float
    }

    /// A conta entrou em outro computador: este volta à escolha dos perfis, e diz por quê.
    pub(super) fn follow_elsewhere(&mut self) -> Task<Message> {
        /// Quem acabou de entrar é quem fica. Se o relógio disser outra coisa, insiste.
        const NEW: std::time::Duration = std::time::Duration::from_secs(20);
        const CLAIMS: u8 = 3;
        let by_server = self.hubs.lives.iter().any(|live| live.state.phase == Phase::Elsewhere);
        if !by_server {
            if !self.computers.elsewhere {
                return Task::none();
            }
            if self.entered.elapsed() < NEW {
                if self.claims < CLAIMS {
                    self.claims += 1;
                    return self.friends(FriendsMessage::UseHere);
                }
                return Task::none();
            }
        }
        let hosted = std::mem::take(&mut self.hubs.hosted);
        let left = self.leave_profile();
        self.hubs.hosted = hosted;
        if let Some(gate) = &mut self.gate {
            gate.step = Step::Elsewhere;
        }
        left
    }

    pub(super) fn pin(&mut self, message: PinMessage) -> Task<Message> {
        let Some(data) = self.store.as_ref().and_then(Store::folder) else { return Task::none() };
        let form = match message {
            PinMessage::Open => {
                self.pin_form = Some(PinForm::default());
                return Task::none();
            }
            PinMessage::AskRemove => {
                self.pin_form = Some(PinForm { drops: true, ..PinForm::default() });
                return Task::none();
            }
            PinMessage::Close => {
                self.pin_form = None;
                return Task::none();
            }
            _ => self.pin_form.get_or_insert_default(),
        };
        form.trouble = None;
        let (done, words) = match message {
            PinMessage::Old(old) => {
                form.old = old;
                return Task::none();
            }
            PinMessage::New(new) => {
                form.new = new;
                return Task::none();
            }
            PinMessage::Again(again) => {
                form.again = again;
                return Task::none();
            }
            PinMessage::Save if form.new == form.again => {
                (pin::set(&data, &form.old, &form.new), self.t().profiles.pin_saved)
            }
            PinMessage::Remove => (pin::remove(&data, &form.old), self.t().profiles.pin_removed),
            _ => return Task::none(),
        };
        match done {
            Ok(()) => {
                self.pin_form = None;
                self.news = Topic::Done.tell(words);
            }
            Err(trouble) => {
                if let Some(form) = &mut self.pin_form {
                    (form.trouble, form.old) = (Some(trouble), String::new());
                }
            }
        }
        Task::none()
    }

    /// Se o perfil aberto tem um PIN.
    pub(super) fn has_pin(&self) -> bool {
        self.store.as_ref().and_then(Store::folder).is_some_and(|data| pin::is_set(&data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::app;
    use crate::app::{CarryMessage, GuideMessage, SafetyMessage};

    fn say(app: &mut App, message: Message) {
        drop(app.handle(message));
    }

    fn enter_text(app: &mut App, typed: &str) {
        say(app, Message::Gate(GateMessage::Typed(typed.into())));
        say(app, Message::Gate(GateMessage::Enter));
    }

    /// Um de cada vez: a pasta e a camada do PIN são do programa inteiro.
    #[test]
    #[ignore = "muda a pasta do programa inteiro: rodar sozinho"]
    fn people_share_a_computer_without_sharing_anything() {
        let root = std::env::temp_dir().join(format!("turma-porta-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        place::pretend(root.clone());
        let begin = |hidden| {
            let (settings, store, gate) = arrive(hidden);
            let mut app = app("");
            app.replace(settings, store, gate);
            app
        };
        // O primeiro de todos não vê porta nenhuma.
        let mut ana = begin(false);
        assert!(ana.gate.is_none());
        ana.settings.interface.nickname = "Ana".into();
        ana.settings.interface.friends = false;
        ana.settings.interface.terms = super::super::TERMS;
        ana.persist();
        let her_key = ana.identity.as_ref().unwrap().key();
        let (file, code) = ana.luggage().unwrap();

        // Trocar, também pelo ícone da bandeja, leva à porta. Um perfil novo começa pelos termos e pelo nome.
        say(&mut ana, Message::Tray(nekoyobu_window::TrayEvent::LeaveProfile));
        assert!(ana.gate.is_some() && ana.store.is_none());
        say(&mut ana, Message::OpenProfile);
        assert!(ana.tab.is_none(), "nada passa com a porta fechada");
        say(&mut ana, Message::Gate(GateMessage::New));
        let mut leo = ana;
        assert!(leo.gate.is_none() && leo.settings.interface.terms == 0);
        leo.settings.interface.friends = false;
        say(&mut leo, Message::Safety(SafetyMessage::AcceptTerms));
        say(&mut leo, Message::Guide(GuideMessage::Name("Leo".into())));
        say(&mut leo, Message::Guide(GuideMessage::Next));
        let his_key = leo.identity.as_ref().unwrap().key();
        assert_ne!(his_key, her_key);

        // Com PIN, só ele abre.
        for message in [
            PinMessage::Open,
            PinMessage::New("4321".into()),
            PinMessage::Again("4321".into()),
            PinMessage::Save,
        ] {
            say(&mut leo, Message::Pin(message));
        }
        assert!(leo.has_pin() && leo.pin_form.is_none());
        say(&mut leo, Message::SwitchProfile);
        let names: Vec<_> =
            leo.gate.as_ref().unwrap().all.iter().map(|it| it.profile.name.clone()).collect();
        assert_eq!(names, ["Ana", "Leo"]);
        let id = leo.gate.as_ref().unwrap().all[1].profile.id.clone();
        say(&mut leo, Message::Gate(GateMessage::Pick(id.clone())));
        enter_text(&mut leo, "1111");
        assert_eq!(leo.gate.as_ref().unwrap().trouble, Some(Trouble::Wrong));
        enter_text(&mut leo, "4321");
        assert!(leo.gate.is_none() && leo.identity.as_ref().unwrap().key() == his_key);

        // Ao abrir de novo, pergunta quem é. Sem ninguém olhando, entra o último, se não tiver PIN.
        drop(leo);
        pin::lock();
        assert!(begin(true).gate.is_some());
        let mut app = begin(false);
        say(&mut app, Message::Gate(GateMessage::Pick(String::new())));
        assert!(app.identity.as_ref().unwrap().key() == her_key);
        drop(app);
        let hidden = begin(true);
        assert!(hidden.gate.is_none() && hidden.identity.as_ref().unwrap().key() == her_key);

        // Um arquivo de perfil vira outro perfil, sem se misturar com os daqui.
        let mut app = hidden;
        say(&mut app, Message::SwitchProfile);
        say(&mut app, Message::Gate(GateMessage::Read(Some(Arc::new(file)))));
        enter_text(&mut app, "errado");
        assert!(app.gate.as_ref().unwrap().is_wrong && profiles::all(&root).len() == 2);
        enter_text(&mut app, &code);
        assert!(app.gate.is_none() && app.settings.interface.nickname == "Ana");
        assert_eq!(app.identity.as_ref().unwrap().key(), her_key);
        assert_eq!(profiles::all(&root).len(), 3);

        // Com um perfil aberto também: ele fica inteiro, e o que chega traz o próprio PIN.
        for message in [
            PinMessage::Open,
            PinMessage::New("abcd".into()),
            PinMessage::Again("abcd".into()),
            PinMessage::Save,
        ] {
            say(&mut app, Message::Pin(message));
        }
        let (file, code) = app.luggage().unwrap();
        let carried = app.identity.as_ref().unwrap().key();
        say(&mut app, Message::SwitchProfile);
        say(&mut app, Message::Gate(GateMessage::Pick(id.clone())));
        enter_text(&mut app, "4321");
        for message in
            [CarryMessage::Read(Some(Arc::new(file))), CarryMessage::Code(code), CarryMessage::Open]
        {
            say(&mut app, Message::Carry(message));
        }
        assert!(app.gate.is_none() && app.has_pin());
        assert_eq!(app.identity.as_ref().unwrap().key(), carried);
        assert_eq!(profiles::all(&root).len(), 4);
        say(&mut app, Message::SwitchProfile);
        let new = app.gate.as_ref().unwrap().all[3].profile.id.clone();
        say(&mut app, Message::Gate(GateMessage::Pick(new.clone())));
        enter_text(&mut app, "4321");
        assert_eq!(app.gate.as_ref().unwrap().trouble, Some(Trouble::Wrong));
        enter_text(&mut app, "abcd");
        assert!(app.gate.is_none() && app.identity.as_ref().unwrap().key() == carried);
        // E sai, com o PIN de agora.
        say(&mut app, Message::Pin(PinMessage::AskRemove));
        say(&mut app, Message::Pin(PinMessage::Old("4321".into())));
        say(&mut app, Message::Pin(PinMessage::Remove));
        assert!(app.has_pin() && app.pin_form.as_ref().is_some_and(|it| it.drops));
        say(&mut app, Message::Pin(PinMessage::Old("abcd".into())));
        say(&mut app, Message::Pin(PinMessage::Remove));
        assert!(!app.has_pin() && app.pin_form.is_none());
        assert!(app.store.as_ref().unwrap().secret().is_some());
        // Quem estava aberto na hora de importar não mudou em nada.
        say(&mut app, Message::SwitchProfile);
        say(&mut app, Message::Gate(GateMessage::Pick(id.clone())));
        enter_text(&mut app, "4321");
        assert_eq!(app.identity.as_ref().unwrap().key(), his_key);
        assert_eq!(app.settings.interface.nickname, "Leo");
        // A mesma conta, de novo: junta, sem outro perfil.
        let (file, code) = app.luggage().unwrap();
        for message in
            [CarryMessage::Read(Some(Arc::new(file))), CarryMessage::Code(code), CarryMessage::Open]
        {
            say(&mut app, Message::Carry(message));
        }
        assert!(app.has_pin() && profiles::all(&root).len() == 4);
        say(&mut app, Message::SwitchProfile);
        say(&mut app, Message::Gate(GateMessage::AskRemove(new)));
        assert_eq!(profiles::all(&root).len(), 4, "pergunta antes");
        say(&mut app, Message::Gate(GateMessage::Remove));

        // Apagar pede o PIN de quem tem um.
        say(&mut app, Message::SwitchProfile);
        say(&mut app, Message::Gate(GateMessage::Manage));
        say(&mut app, Message::Gate(GateMessage::AskRemove(id)));
        enter_text(&mut app, "0000");
        assert_eq!(profiles::all(&root).len(), 3);
        enter_text(&mut app, "4321");
        assert_eq!(profiles::all(&root).len(), 2);
        let last = app.gate.as_ref().unwrap().all[1].profile.id.clone();
        say(&mut app, Message::Gate(GateMessage::AskRemove(last)));
        assert_eq!(profiles::all(&root).len(), 2, "pergunta antes");
        enter_text(&mut app, "abcd");
        assert_eq!(profiles::all(&root).len(), 1);
        drop(app);
        std::fs::remove_dir_all(root).unwrap();
    }
}
