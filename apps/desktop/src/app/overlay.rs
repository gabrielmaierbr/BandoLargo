//! Quem está falando, por cima do jogo. A janela só fica na tela enquanto alguém fala: no resto do
//! tempo o jogo desenha direto no monitor, como se ela não existisse.

use std::time::{Duration, Instant};

use bandolargo_network::PeerId;
use bandolargo_video::SourceId;
use bandolargo_window::Corner;
use iced::{Element, Size, Task, window};

use super::{App, Message, Stage};
use crate::bootstrap::overlay_settings;
use crate::ui::overlay::{self, MOST};
use crate::ui::stage::is_talking;

/// Uma pausa entre duas palavras não faz ninguém piscar.
const LINGER: Duration = Duration::from_millis(900);

#[derive(Debug, Clone, Copy)]
pub enum OverlayMessage {
    /// A janela abriu, com este identificador do sistema.
    Ready(window::Id, u64),
    Enable(bool),
    Corner(Corner),
    /// Em porcentagem.
    Opacity(u8),
}

#[derive(Debug, Default)]
pub struct Overlay {
    pub window: Option<window::Id>,
    handle: Option<u64>,
    /// Quem falou há pouco, na ordem em que começou. `None` sou eu.
    talked: Vec<(Option<PeerId>, Instant)>,
    size: Option<Size>,
    is_shown: bool,
}

impl Overlay {
    /// Quem continua falando fica no mesmo lugar, e quem parou sai depois de um instante.
    fn hear(&mut self, speaking: &[Option<PeerId>], now: Instant) {
        for id in speaking {
            match self.talked.iter_mut().find(|(other, _)| other == id) {
                Some((_, at)) => *at = now,
                None => self.talked.push((*id, now)),
            }
        }
        self.talked.retain(|(_, at)| now.duration_since(*at) < LINGER);
    }

    fn hide(&mut self) {
        if std::mem::take(&mut self.is_shown)
            && let Some(handle) = self.handle
        {
            bandolargo_window::vanish(handle);
        }
    }

    /// Acaba junto com a chamada ou com o jogo.
    pub fn close(&mut self) -> Task<Message> {
        let window = self.window;
        *self = Self::default();
        window.map_or_else(Task::none, window::close)
    }
}

impl App {
    /// Há uma chamada e um jogo, e a pessoa quer ver quem fala.
    pub(super) fn wants_overlay(&self) -> bool {
        self.settings.interface.overlay && matches!(self.stage, Stage::Call(_))
    }

    pub(super) fn follow_overlay(&mut self) -> Task<Message> {
        let game = self.open_game().and_then(|game| match game.source.id {
            SourceId::Window(window) => Some(window),
            _ => None,
        });
        let Some(game) = game.filter(|_| self.wants_overlay()) else {
            return self.overlay.close();
        };
        let Some(id) = self.overlay.window else {
            let (id, opening) = window::open(overlay_settings(overlay::size(1)));
            self.overlay.window = Some(id);
            return opening
                .then(window::raw_id::<Message>)
                .map(move |handle| Message::Overlay(OverlayMessage::Ready(id, handle)));
        };
        let speaking = self.talkers();
        self.overlay.hear(&speaking, Instant::now());
        let front = bandolargo_window::in_front(game).filter(|_| !self.overlay.talked.is_empty());
        let (Some(front), Some(handle)) = (front, self.overlay.handle) else {
            self.overlay.hide();
            return Task::none();
        };
        let size = overlay::size(self.overlay.talked.len());
        if self.overlay.size != Some(size) {
            // Aparece na volta seguinte, já do tamanho certo e no lugar certo.
            self.overlay.size = Some(size);
            return window::resize(id, size);
        }
        let interface = &self.settings.interface;
        let corner = Corner::from_code(&interface.overlay_corner);
        bandolargo_window::hover(handle, front, corner, interface.overlay_opacity);
        self.overlay.is_shown = true;
        Task::none()
    }

    /// Quem fala neste instante, eu também. Quem silenciei não aparece.
    fn talkers(&self) -> Vec<Option<PeerId>> {
        let Stage::Call(call) = &self.stage else { return Vec::new() };
        let heard = self.heard();
        let people = call.snapshot.people.iter();
        let people = people.filter(|it| is_talking(it, heard.speaking));
        let people = people.filter(|it| !heard.silenced.contains(&it.id)).map(|it| Some(it.id));
        call.am_speaking().then_some(None).into_iter().chain(people).collect()
    }

    pub(super) fn overlay_view(&self) -> Element<'_, Message> {
        let Stage::Call(call) = &self.stage else { return iced::widget::space().into() };
        let talked = self.overlay.talked.iter().take(MOST);
        let people = talked.filter_map(|(id, _)| {
            let Some(id) = id else {
                return Some((0, None, self.settings.interface.nickname.as_str()));
            };
            let mut all = call.snapshot.people.iter().enumerate();
            let (index, person) = all.find(|(_, person)| person.id == *id)?;
            Some((index + 1, Some(*id), person.name.as_str()))
        });
        overlay::view(people.collect(), &self.portraits)
    }

    pub(super) fn change_overlay(&mut self, message: OverlayMessage) {
        let interface = &mut self.settings.interface;
        match message {
            OverlayMessage::Ready(id, handle) => {
                if self.overlay.window == Some(id) {
                    self.overlay.handle = Some(handle);
                    // Quem recebe o meu monitor inteiro não precisa dela.
                    bandolargo_window::hide_from_capture(handle);
                }
                return;
            }
            OverlayMessage::Enable(on) => interface.overlay = on,
            OverlayMessage::Corner(corner) => {
                corner.code().clone_into(&mut interface.overlay_corner)
            }
            OverlayMessage::Opacity(opacity) => interface.overlay_opacity = opacity.clamp(30, 100),
        }
        self.persist();
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, until};
    use super::*;

    /// Só existe com a opção ligada, em uma chamada e com um jogo aberto.
    #[test]
    fn it_comes_and_goes_with_the_call_and_the_game() {
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        let _ = ana.update(Message::PrepareRoom);
        let _ = ana.update(Message::Enter);
        until([&mut ana, &mut leo], "sala", |ana, _| matches!(ana.stage, Stage::Call(_)));
        let shows = |ana: &mut App| {
            drop(ana.follow_overlay());
            ana.overlay.window.is_some()
        };
        assert!(!ana.settings.interface.overlay, "começa desligado");
        ana.moods_play_for_test("Counter-Strike 2", 60);
        assert!(!shows(&mut ana));
        let _ = ana.update(Message::Overlay(OverlayMessage::Enable(true)));
        assert!(shows(&mut ana));
        // O jogo fechou.
        let _ = ana.update(Message::Game(super::super::GameMessage::Found(None)));
        assert!(!shows(&mut ana));
        ana.moods_play_for_test("Counter-Strike 2", 60);
        assert!(shows(&mut ana));
        let id = ana.overlay.window.unwrap();
        let _ = ana.update(Message::Overlay(OverlayMessage::Ready(id, 1)));
        ana.overlay.hear(&[None], Instant::now());
        drop(ana.overlay_view());
        // Um valor estranho no arquivo não a deixa invisível.
        let _ = ana.update(Message::Overlay(OverlayMessage::Opacity(5)));
        assert_eq!(ana.settings.interface.overlay_opacity, 30);
        let _ = ana.handle(Message::Leave);
        assert!(ana.overlay.window.is_none() && !ana.wants_overlay());
    }

    #[test]
    fn who_talks_stays_in_place_and_leaves_after_a_pause() {
        let (mut overlay, start) = (Overlay::default(), Instant::now());
        let (ana, leo) = (Some(PeerId(1)), Some(PeerId(2)));
        let who = |overlay: &Overlay| -> Vec<_> { overlay.talked.iter().map(|it| it.0).collect() };
        let at = |millis| start + Duration::from_millis(millis);
        overlay.hear(&[leo], at(0));
        overlay.hear(&[ana, None], at(100));
        assert_eq!(who(&overlay), [leo, ana, None]);
        // Leo respira, e continua no lugar dele.
        overlay.hear(&[ana], at(600));
        assert_eq!(who(&overlay), [leo, ana, None]);
        overlay.hear(&[leo], at(800));
        assert_eq!(who(&overlay), [leo, ana, None]);
        overlay.hear(&[leo], at(1200));
        assert_eq!(who(&overlay), [leo, ana], "eu parei de falar");
        overlay.hear(&[], at(2200));
        assert!(who(&overlay).is_empty());
    }
}
