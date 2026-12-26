//! O jogo aberto: aparece no meu cartão e para os amigos, e se compartilha com um clique.

use std::time::{Duration, Instant};

use iced::Task;
use nekoyobu_video::Game;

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
    /// Os amigos veem o que estou jogando.
    Show(bool),
}

impl App {
    /// Com a janela à vista, em uma chamada ou para contar aos amigos. Sem ninguém para ver, não se
    /// procura.
    pub(super) fn follow_game(&mut self) -> Task<Message> {
        let video = &self.settings.video;
        let is_seen = matches!(self.stage, Stage::Call(_)) || !self.away;
        let is_told = self.settings.interface.show_game && self.circle.desk.is_some();
        let is_wanted = (video.suggest_games && is_seen) || is_told || self.wants_overlay();
        if !is_wanted {
            self.games.open = None;
            return Task::none();
        }
        let is_early = self.games.looked.is_some_and(|at| at.elapsed() < LOOK);
        if is_early || self.games.is_looking {
            return Task::none();
        }
        (self.games.looked, self.games.is_looking) = (Some(Instant::now()), true);
        let (ignored, last) = (video.not_games.clone(), self.games.open.clone());
        in_background(move || {
            // Minimizado, ele some da lista de janelas, e continua aberto.
            nekoyobu_video::game(&ignored).or(last.filter(nekoyobu_video::is_open))
        })
        .map(|found| Message::Game(GameMessage::Found(found.flatten())))
    }

    /// O jogo aberto, para mostrar em cima da chamada ou do meu perfil.
    pub(super) fn suggested_game(&self) -> Option<&Game> {
        let game = self.games.open.as_ref()?;
        let is_new = game.source.process != self.games.dismissed;
        is_new.then_some(game)
    }

    /// O mesmo, ainda que a pessoa não queira vê-lo no cartão.
    pub(super) const fn open_game(&self) -> Option<&Game> {
        self.games.open.as_ref()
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
            GameMessage::Show(on) => {
                self.settings.interface.show_game = on;
                self.persist();
            }
            GameMessage::Suggest(on) => {
                self.settings.video.suggest_games = on;
                self.persist();
            }
        }
        Task::none()
    }

    /// Faz de conta que há um jogo aberto.
    #[cfg(test)]
    pub(super) fn moods_play_for_test(&mut self, name: &str, seconds: u64) {
        self.games.is_looking = true;
        self.games.open = Some(Game {
            source: nekoyobu_video::Source {
                id: nekoyobu_video::SourceId::Window(7),
                name: name.into(),
                size: (1920, 1080),
                hertz: 0,
                process: Some(9),
                is_primary: false,
            },
            program: "jogo".into(),
            running: Duration::from_secs(seconds),
            icon: Some(
                [9; nekoyobu_network::GAME_ICON as usize
                    * nekoyobu_network::GAME_ICON as usize
                    * 4]
                    .into(),
            ),
        });
    }

    /// Ao abrir a tela de compartilhar, a janela do jogo já vem escolhida.
    pub(super) fn game_window(&self) -> Option<nekoyobu_video::SourceId> {
        self.games.open.as_ref().map(|game| game.source.id)
    }
}

#[cfg(test)]
mod tests {
    use nekoyobu_video::{Source, SourceId};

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
            running: Duration::from_secs(4980),
            icon: None,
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
            offered(&ana) && !ana.toasts().iter().any(|it| it.text.contains("Counter")),
            "só o nome dele, sem interromper"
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
        // Com a janela escondida e fora de uma chamada, nem se procura.
        let _ = ana.update(Message::Leave);
        ana.away = true;
        ana.settings.interface.show_game = false;
        ana.games.is_looking = false;
        let _ = ana.follow_game();
        assert!(!ana.games.is_looking && ana.games.open.is_none());
    }
}
