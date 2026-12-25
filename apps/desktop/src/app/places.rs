//! Voltar e avançar pelas telas, como em um navegador, com os botões laterais do mouse.

use std::sync::Arc;

use iced::Task;

use super::{App, CallPlace, Goal, HubMessage, HubPage, Message, Stage, TERMS};
use crate::shortcuts::active;
use crate::ui::call::Side;
use crate::ui::friends::FriendsMessage;
use crate::ui::preferences::Tab;
use bandolargo_network::PublicKey;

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
    hub: Option<HubPage>,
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
            && (self.tab, self.side, self.friend, self.hub, self.friends, self.call)
                == (other.tab, other.side, other.friend, other.hub, other.friends, other.call)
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
            hub: self.hubs.page,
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

    /// O botão lateral do mouse, de voltar ou de avançar.
    pub(super) fn go(&mut self, forward: bool) -> Task<Message> {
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
        use bandolargo_video::CameraInfo;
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
        let combo = |text: &str| text.parse::<bandolargo_hotkeys::Combo>().unwrap();
        assert!(combo("05").is_side(false) && !combo("05").is_side(true));
        assert!(combo("06").is_side(true) && !combo("ctrl+4D").is_side(true));
    }
}
