//! Voltar e avançar pelas telas, como em um navegador, com os botões laterais do mouse.

use std::sync::Arc;

use iced::Task;

use super::{App, CallPlace, GateMessage, Goal, HubMessage, HubPage, Message, Stage, Step, TERMS};
use crate::shortcuts::active;
use crate::ui::call::Side;
use crate::ui::friends::FriendsMessage;
use crate::ui::preferences::Tab;
use nekoyobu_network::PublicKey;

/// Passos lembrados.
const MOST: usize = 50;

/// O que está à vista. O que só abre por cima não conta: voltar o fecha.
#[derive(Clone, Default)]
pub struct Place {
    /// Conferindo o microfone, antes de entrar.
    lobby: Option<Arc<Goal>>,
    tab: Option<Tab>,
    side: Option<Side>,
    friend: Option<PublicKey>,
    /// Ela está no meio da tela.
    large: bool,
    hub: Option<HubPage>,
    /// O canal aberto nele.
    channel: Option<i64>,
    friends: bool,
    call: CallPlace,
}

impl PartialEq for Place {
    fn eq(&self, other: &Self) -> bool {
        let same_lobby = match (&self.lobby, &other.lobby) {
            (Some(one), Some(two)) => Arc::ptr_eq(one, two),
            (None, None) => true,
            _ => false,
        };
        same_lobby
            // O canal que se abre sozinho ao chegar não é um passo da pessoa.
            && (self.channel == other.channel || self.channel.is_none() || other.channel.is_none())
            && (self.tab, self.side, self.friend, self.hub, self.friends, self.call, self.large)
                == (
                    other.tab,
                    other.side,
                    other.friend,
                    other.hub,
                    other.friends,
                    other.call,
                    other.large,
                )
    }
}

#[derive(Default)]
pub struct Trail {
    past: Vec<Place>,
    future: Vec<Place>,
}

impl App {
    pub(super) fn place(&self) -> Place {
        let lobby = match &self.stage {
            Stage::Lobby(waiting) => Some(waiting.goal.clone()),
            _ => None,
        };
        Place {
            lobby,
            tab: self.tab,
            side: self.side,
            friend: self.circle.open,
            large: self.circle.is_large,
            hub: self.hubs.page,
            channel: match self.hubs.page {
                Some(HubPage::Talk(index)) => {
                    self.hubs.lives.get(index).and_then(|live| live.channel)
                }
                _ => None,
            },
            friends: self.hubs.friends,
            call: self.call_place,
        }
    }

    /// Anota o passo dado desde `before`. Voltar a um lugar por qualquer botão é voltar: o caminho
    /// não dá voltas.
    pub(super) fn track(&mut self, before: Place, was_in_call: bool) {
        // Entrar em uma sala e sair dela não se desfaz com o mouse.
        if was_in_call != matches!(self.stage, Stage::Call(_)) {
            self.trail = Trail::default();
            return;
        }
        let now = self.place();
        if now == before {
            return;
        }
        let trail = &mut self.trail;
        if let Some(known) = trail.past.iter().rposition(|place| *place == now) {
            trail.future.push(before);
            trail.future.extend(trail.past.drain(known..).skip(1).rev());
        } else {
            trail.past.push(before);
            trail.future.clear();
            let extra = trail.past.len().saturating_sub(MOST);
            trail.past.drain(..extra);
        }
    }

    /// Algo por cima da tela, que voltar fecha antes de sair dela.
    fn has_overlay(&self) -> bool {
        self.menu.is_some()
            || self.report.is_some()
            || self.guide.is_some()
            || self.circle.considering.is_some()
            || self.cropping.is_some()
            || self.circle.naming.is_some()
            || self.picker.is_some()
            || self.forgetting.is_some()
            || self.unlinking.is_some()
            || self.renaming.is_some()
            || self.pin_form.is_some()
            || self.hubs.arranging.is_some()
            || self.is_carrying()
            || self.searched().is_some()
            || self.hubs.dialog.is_some()
            || self.profile.is_some()
            || self.full_screen.is_some()
            || self.camera_page.is_some()
            || self.question.is_some()
            || self.leave_menu
            || self.audio_menu
            || self.share_menu
            || self.circle.asking.is_some()
            || self.talk.chat.enlarged.is_some()
            || self
                .visible_others()
                .filter_map(|other| self.talk_of(other))
                .any(|talk| talk.chat.enlarged.is_some())
    }

    /// O servidor à vista mostra o que uma busca achou.
    fn searched(&self) -> Option<usize> {
        let Some(HubPage::Talk(index)) = self.hubs.page else { return None };
        let has_found = |index: usize| {
            self.hubs.lives.get(index).is_some_and(|live| live.state.found.is_some())
        };
        (self.is_hub_shown() && has_found(index)).then_some(index)
    }

    /// Fecha o que só abre dentro de uma página: a busca, e o que se preenchia nas Preferências.
    pub(super) fn close_inside(&mut self) -> bool {
        if self.tab.is_some() && (self.pin_form.take().is_some() || self.stop_carrying()) {
            return true;
        }
        let Some(index) = self.searched() else { return false };
        self.hubs.lives[index].stop_search();
        self.hubs.search.clear();
        true
    }

    /// O botão lateral do mouse, de voltar ou de avançar.
    pub(super) fn go(&mut self, forward: bool) -> Task<Message> {
        // Antes de alguém entrar, só há como voltar à escolha dos perfis.
        if let Some(gate) = &self.gate {
            let is_first = matches!(gate.step, Step::Choose) && !gate.managing;
            return match (forward || is_first, &gate.step) {
                (true, _) => Task::none(),
                (false, Step::Choose) => self.gate(GateMessage::Manage),
                (false, _) => self.gate(GateMessage::Back),
            };
        }
        let in_call = matches!(self.stage, Stage::Call(_));
        // Na chamada, o mesmo botão pode ser o de falar.
        let is_taken =
            || active(&self.settings.shortcuts).iter().any(|(_, it)| it.is_side(forward));
        if self.recording.is_some()
            || self.settings.interface.terms < TERMS
            || (in_call && is_taken())
        {
            return Task::none();
        }
        if !forward {
            if self.page.take().is_some() {
                return Task::none();
            }
            if self.has_overlay() {
                return self.escape();
            }
        }
        let now = self.place();
        let trail = &mut self.trail;
        let (from, to) = if forward {
            (&mut trail.future, &mut trail.past)
        } else {
            (&mut trail.past, &mut trail.future)
        };
        if let Some(place) = from.pop() {
            to.push(now);
            return self.travel(place);
        }
        if forward {
            return Task::none();
        }
        // Sem caminho anotado, vale o mesmo que Esc.
        let task = self.escape();
        self.track(now, in_call);
        task
    }

    fn travel(&mut self, place: Place) -> Task<Message> {
        let mut tasks = Vec::new();
        if self.tab != place.tab {
            match place.tab {
                Some(tab) => {
                    if self.tab.is_none() {
                        self.open_settings(tab);
                    }
                    tasks.push(self.update(Message::Tab(tab)));
                }
                None => self.close_settings(),
            }
        }
        match (place.lobby, &self.stage) {
            (None, Stage::Lobby(..)) => self.stage = Stage::Home,
            (Some(goal), Stage::Home) => self.prepare((*goal).clone()),
            _ => {}
        }
        if self.hubs.page != place.hub {
            tasks.push(self.hub(HubMessage::Go(place.hub)));
        }
        if let Some(id) = place.channel.filter(|id| self.place().channel != Some(*id)) {
            tasks.push(self.hub(HubMessage::Channel(id)));
        }
        self.call_place = place.call;
        self.side = place.side;
        self.hubs.friends = place.friends;
        if self.side == Some(Side::Chat) {
            self.talk.chat.read();
        }
        if self.circle.open != place.friend {
            tasks.push(self.friends(match place.friend {
                Some(key) => FriendsMessage::Open(key),
                None => FriendsMessage::Close,
            }));
        }
        self.circle.is_large = place.large && self.circle.open.is_some();
        Task::batch(tasks)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::app;
    use super::*;

    #[test]
    fn side_buttons_walk_like_a_browser() {
        let mut app = app("Ana");
        let mut act = |message| {
            let _ = app.handle(message);
            let in_lobby = matches!(app.stage, Stage::Lobby(..));
            (app.tab, in_lobby)
        };
        let (back, next) = (|| Message::Go(false), || Message::Go(true));
        // Sem ter para onde ir, nada acontece.
        assert_eq!((act(back()), act(next())), ((None, false), (None, false)));
        act(Message::OpenSettings);
        act(Message::Tab(Tab::Voice));
        assert_eq!(act(Message::Tab(Tab::Sounds)).0, Some(Tab::Sounds));
        assert_eq!(act(back()).0, Some(Tab::Voice));
        assert_eq!(act(back()).0, Some(Tab::Profile));
        assert_eq!(act(back()).0, None);
        assert_eq!(act(back()).0, None);
        assert_eq!((act(next()).0, act(next()).0), (Some(Tab::Profile), Some(Tab::Voice)));
        // “Voltar” na tela também é voltar, e avançar refaz os mesmos passos.
        assert_eq!(act(Message::CloseSettings).0, None);
        assert_eq!((act(next()).0, act(next()).0), (Some(Tab::Profile), Some(Tab::Voice)));
        assert_eq!(act(next()).0, Some(Tab::Sounds));
        // Um passo novo apaga o que havia adiante.
        act(back());
        act(Message::Tab(Tab::Look));
        assert_eq!(act(next()).0, Some(Tab::Look));
        act(Message::CloseSettings);
        // Com uma pergunta aberta, voltar só desiste dela.
        app.question = Some(super::super::Question::EndRoom);
        let _ = app.handle(back());
        assert!(app.question.is_none() && app.tab.is_none());
    }

    /// O que abre por cima, ou dentro de uma página, fecha antes de a página mudar.
    #[test]
    fn going_back_closes_what_is_open_first() {
        use super::super::{CarryMessage, GateMessage};
        use crate::ui::menu::{Menu, Target, Wish};
        for by_mouse in [true, false] {
            let back = || if by_mouse { Message::Go(false) } else { Message::Escape };
            let mut app = app("Ana");
            app.focused = true;
            let say = |app: &mut App, message| drop(app.handle(message));
            let target = Target::Emoji(Wish::Room);
            say(&mut app, Message::Menu(Some(Menu { target, at: None })));
            assert!(app.picker.is_some());
            say(&mut app, back());
            assert!(app.picker.is_none(), "os emojis");
            say(&mut app, Message::OpenSettings);
            say(&mut app, Message::Tab(Tab::Profile));
            say(&mut app, Message::Carry(CarryMessage::Link));
            assert!(app.is_carrying());
            say(&mut app, back());
            assert!(!app.is_carrying() && app.tab == Some(Tab::Profile), "vincular");
            app.pin_form = Some(super::super::PinForm::default());
            say(&mut app, back());
            assert!(app.pin_form.is_none() && app.tab == Some(Tab::Profile), "o PIN");
            say(&mut app, back());
            assert!(app.tab.is_none());
            // Antes de entrar em um perfil, volta à escolha.
            app.gate = Some(super::super::Gate {
                step: Step::Import(std::sync::Arc::new(Vec::new())),
                ..Default::default()
            });
            say(&mut app, back());
            assert!(matches!(app.gate.as_ref().unwrap().step, Step::Choose));
            say(&mut app, Message::Gate(GateMessage::Manage));
            say(&mut app, back());
            assert!(!app.gate.as_ref().unwrap().managing);
            say(&mut app, back());
            assert!(app.gate.is_some());
        }
    }

    #[test]
    #[ignore = "usa o microfone deste computador"]
    fn going_forward_prepares_the_same_room() {
        let mut app = app("Ana");
        let _ = app.handle(Message::PrepareRoom);
        assert!(matches!(app.stage, Stage::Lobby(..)));
        // Voltar solta o microfone, e avançar o abre de novo.
        let _ = app.handle(Message::Go(false));
        assert!(matches!(app.stage, Stage::Home));
        let _ = app.handle(Message::Go(true));
        assert!(matches!(&app.stage, Stage::Lobby(it) if matches!(*it.goal, Goal::Create)));
        // Da sala não se sai com o mouse.
        let _ = app.handle(Message::Enter);
        let _ = app.handle(Message::ToggleSide(Side::Chat));
        for _ in 0..3 {
            let _ = app.handle(Message::Go(false));
        }
        assert!(matches!(app.stage, Stage::Call(_)) && app.side.is_none());
    }

    /// Chegar com a câmera que estava na prévia. Voltar a desliga, e a escolha não fica lembrada.
    #[test]
    #[ignore = "usa o microfone deste computador"]
    fn the_camera_comes_along_only_when_asked() {
        use crate::ui::camera::CameraMessage;
        use nekoyobu_video::CameraInfo;
        let mut app = app("Ana");
        let camera = |app: &mut App, message| drop(app.handle(Message::Camera(message)));
        let state = |app: &App| match &app.stage {
            Stage::Lobby(waiting) => (waiting.wants_camera, waiting.camera.is_some()),
            _ => panic!("fora da tela"),
        };
        // Não existe: a câmera de verdade não acende.
        let info = CameraInfo { id: "de mentira".into(), name: "Câmera".into() };
        let _ = app.handle(Message::PrepareRoom);
        camera(&mut app, CameraMessage::Found(vec![info.clone()]));
        assert_eq!(state(&app), (false, false), "listar não liga");
        camera(&mut app, CameraMessage::Toggle);
        assert_eq!(state(&app), (true, true));
        let _ = app.handle(Message::Back);
        let _ = app.handle(Message::PrepareRoom);
        assert_eq!(state(&app), (false, false));
        // Sem nenhuma no computador, a escolha se desfaz.
        camera(&mut app, CameraMessage::Toggle);
        camera(&mut app, CameraMessage::Found(Vec::new()));
        assert_eq!(state(&app), (false, false));
        camera(&mut app, CameraMessage::Found(vec![info]));
        camera(&mut app, CameraMessage::Toggle);
        let _ = app.handle(Message::Enter);
        let Stage::Call(call) = &app.stage else { panic!("não entrou") };
        assert!(call.camera().is_some_and(|camera| camera.on_air));
    }

    #[test]
    fn a_side_button_used_to_talk_does_not_navigate() {
        let combo = |text: &str| text.parse::<nekoyobu_hotkeys::Combo>().unwrap();
        assert!(combo("05").is_side(false) && !combo("05").is_side(true));
        assert!(combo("06").is_side(true) && !combo("ctrl+4D").is_side(true));
    }
}
