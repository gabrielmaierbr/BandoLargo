//! O jogo aberto durante uma chamada, para compartilhar a janela dele com um clique.

use std::time::{Duration, Instant};

use bandolargo_video::Game;
use iced::Task;

use super::{App, Message, Stage, in_background};
use crate::ui::share::{self, ShareMessage};

/// Tempo entre uma olhada e outra.
const LOOK: Duration = Duration::from_secs(3);
/// Programas que a pessoa disse que não são jogos. Os mais antigos saem.
const MOST_IGNORED: usize = 100;

#[derive(Debug, Default)]
pub struct Games {
    /// O que está aberto agora.
    open: Option<Game>,
    /// Este a pessoa já dispensou, pelo número do processo. Aberto de novo, volta a aparecer.
    dismissed: Option<u32>,
    looked: Option<Instant>,
    is_looking: bool,
}

#[derive(Debug, Clone)]
pub enum GameMessage {
    Found(Option<Game>),
    /// Compartilha a janela dele, com a qualidade de sempre.
    Share,
    /// Não mostra mais, até ele ser aberto de novo.
    Dismiss,
    /// Este programa nunca mais é sugerido.
    NotOne,
    /// Tira da lista dos que não são jogos.
    Allow(String),
    Suggest(bool),
}

impl App {
    fn is_sharing(&self) -> bool {
        matches!(&self.stage, Stage::Call(call) if call.sharing().is_some())
    }

    /// Só em uma chamada, e enquanto não se compartilha nada.
    pub(super) fn follow_game(&mut self) -> Task<Message> {
        let video = &self.settings.video;
        let is_wanted =
            video.suggest_games && matches!(self.stage, Stage::Call(_)) && !self.is_sharing();
        if !is_wanted {
            self.games.open = None;
            return Task::none();
        }
        let is_early = self.games.looked.is_some_and(|at| at.elapsed() < LOOK);
        if is_early || self.games.is_looking {
            return Task::none();
        }
        (self.games.looked, self.games.is_looking) = (Some(Instant::now()), true);
        let ignored = video.not_games.clone();
        in_background(move || bandolargo_video::game(&ignored))
            .map(|found| Message::Game(GameMessage::Found(found.flatten())))
    }

    /// O que oferecer agora, e o nome dele.
    pub(super) fn suggested_game(&self) -> Option<&Game> {
        let game = self.games.open.as_ref()?;
        let is_new = game.source.process != self.games.dismissed;
        (is_new && !self.is_sharing() && self.page.is_none()).then_some(game)
    }

    pub(super) fn game(&mut self, message: GameMessage) -> Task<Message> {
        match message {
            GameMessage::Found(found) => {
                (self.games.open, self.games.is_looking) = (found, false);
            }
            GameMessage::Share => {
                let Some(id) = self.games.open.as_ref().map(|game| game.source.id) else {
                    return Task::none();
                };
                self.games.dismissed = self.games.open.as_ref().and_then(|it| it.source.process);
                // As miniaturas demoram um pouco: roda fora da tela.
                return in_background(share::find).and_then(move |found| {
                    Task::done(Message::Share(ShareMessage::Quick(found, id)))
                });
            }
            GameMessage::Dismiss => {
                self.games.dismissed = self.games.open.as_ref().and_then(|it| it.source.process);
            }
            GameMessage::NotOne => {
                if let Some(game) = self.games.open.take() {
                    let ignored = &mut self.settings.video.not_games;
                    ignored.retain(|it| *it != game.program);
                    ignored.push(game.program);
                    let extra = ignored.len().saturating_sub(MOST_IGNORED);
                    ignored.drain(..extra);
                    self.persist();
                }
            }
            GameMessage::Allow(program) => {
                self.settings.video.not_games.retain(|it| *it != program);
                self.persist();
            }
            GameMessage::Suggest(on) => {
                self.settings.video.suggest_games = on;
                self.persist();
            }
        }
        Task::none()
    }

    /// Ao abrir a tela de compartilhar, a janela do jogo já vem escolhida.
    pub(super) fn game_window(&self) -> Option<bandolargo_video::SourceId> {
        self.games.open.as_ref().map(|game| game.source.id)
    }
}

#[cfg(test)]
mod tests {
    use bandolargo_video::{Source, SourceId};

    use super::*;
    use crate::app::tests::{app, until};

    #[test]
    fn a_game_is_offered_once_and_can_be_refused_for_good() {
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        let game = |process| Game {
            source: Source {
                id: SourceId::Window(7),
                name: "Counter-Strike 2".into(),
                size: (1920, 1080),
                hertz: 0,
                process: Some(process),
                is_primary: false,
            },
            program: "cs2".into(),
        };
        let say = |app: &mut App, message| drop(app.update(Message::Game(message)));
        let _ = ana.update(Message::PrepareRoom);
        let _ = ana.update(Message::Enter);
        until([&mut ana, &mut leo], "sala", |ana, _| matches!(ana.stage, Stage::Call(_)));
        // Só vale o que o teste contar.
        ana.games.is_looking = true;
        let offered = |app: &App| app.suggested_game().is_some();
        say(&mut ana, GameMessage::Found(Some(game(1))));
        assert!(
            offered(&ana) && ana.toasts().iter().any(|it| it.text.contains("Counter-Strike 2"))
        );
        say(&mut ana, GameMessage::Dismiss);
        say(&mut ana, GameMessage::Found(Some(game(1))));
        assert!(!offered(&ana), "já dispensado");
        // Fechado e aberto de novo, é outra partida.
        say(&mut ana, GameMessage::Found(Some(game(2))));
        assert!(offered(&ana));
        say(&mut ana, GameMessage::NotOne);
        assert!(!offered(&ana) && ana.settings.video.not_games == ["cs2"]);
        say(&mut ana, GameMessage::Allow("cs2".into()));
        assert!(ana.settings.video.not_games.is_empty());
        // Fora de uma chamada, nem se procura.
        let _ = ana.update(Message::Leave);
        ana.games.is_looking = false;
        let _ = ana.follow_game();
        assert!(!ana.games.is_looking && ana.games.open.is_none());
    }
}
