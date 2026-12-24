//! A janela abre como a pessoa a deixou: tamanho, lugar e se estava maximizada.

use std::time::{Duration, Instant};

use bandolargo_storage::WindowPlace;
use iced::{Point, Size, Task, window};

use super::{App, Message};

/// Sem mudar por este tempo, ela já está onde a pessoa queria.
const STILL: Duration = Duration::from_millis(400);

/// O que se viu da janela em um instante.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    pub minimized: bool,
    pub maximized: bool,
    pub size: Size,
    pub at: Option<Point>,
    pub scale: f32,
}

/// Olha tudo de uma vez: durante uma mudança, cada aviso do sistema conta só uma parte.
pub fn look(id: window::Id) -> Task<Message> {
    window::is_minimized(id).then(move |minimized| {
        window::is_maximized(id).then(move |maximized| {
            window::size(id).then(move |size| {
                window::position(id).then(move |at| {
                    window::scale_factor(id).map(move |scale| {
                        let minimized = minimized.unwrap_or(false);
                        let seen = Seen { minimized, maximized, size, at, scale };
                        Message::WindowSettled(Some(seen))
                    })
                })
            })
        })
    })
}

fn wait(time: Duration) -> Task<Message> {
    Task::perform(tokio::time::sleep(time), |()| Message::WindowSettled(None))
}

impl App {
    /// Um relógio só, mesmo que ela mude cem vezes enquanto é arrastada.
    pub(super) fn window_changed(&mut self) -> Task<Message> {
        let is_waiting = self.window_moved.replace(Instant::now()).is_some();
        if is_waiting { Task::none() } else { wait(STILL) }
    }

    pub(super) fn window_settled(&mut self, seen: Option<Seen>) -> Task<Message> {
        let Some(seen) = seen else {
            let Some(moved) = self.window_moved else { return Task::none() };
            if let Some(left) = STILL.checked_sub(moved.elapsed()).filter(|it| !it.is_zero()) {
                return wait(left);
            }
            self.window_moved = None;
            return Task::done(self.main).and_then(look);
        };
        // Em tela cheia ou minimizada, o que vale é o que havia antes.
        if self.full_screen.is_some() || seen.minimized {
            return Task::none();
        }
        let place = remember(self.settings.interface.window, seen);
        if self.settings.interface.window != Some(place) {
            self.settings.interface.window = Some(place);
            self.persist();
        }
        Task::none()
    }
}

/// Maximizada, continua valendo o tamanho para o qual ela volta.
fn remember(last: Option<WindowPlace>, seen: Seen) -> WindowPlace {
    if let Some(last) = last.filter(|_| seen.maximized) {
        return WindowPlace { maximized: true, ..last };
    }
    let size = if seen.maximized {
        let usual = bandolargo_window::IDEAL;
        Size::new(usual.width, usual.height)
    } else {
        seen.size
    };
    let at = seen.at.unwrap_or(Point::ORIGIN);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    WindowPlace {
        x: (at.x * seen.scale).round() as i32,
        y: (at.y * seen.scale).round() as i32,
        width: size.width.round() as u32,
        height: size.height.round() as u32,
        maximized: seen.maximized,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::app;

    #[test]
    fn the_last_state_is_kept() {
        let mut app = app("Ana");
        let normal = Seen {
            minimized: false,
            maximized: false,
            size: Size::new(1000.0, 700.0),
            at: Some(Point::new(100.0, 50.0)),
            scale: 1.5,
        };
        let mut see = |seen| {
            let _ = app.update(Message::WindowSettled(Some(seen)));
            app.settings.interface.window.unwrap()
        };
        let place = WindowPlace { x: 150, y: 75, width: 1000, height: 700, maximized: false };
        assert_eq!(see(normal), place);
        // Maximizar não perde o tamanho de antes, e minimizar não muda nada.
        let large = Seen { maximized: true, size: Size::new(1920.0, 1032.0), ..normal };
        assert_eq!(see(large), WindowPlace { maximized: true, ..place });
        let gone = Seen { minimized: true, at: Some(Point::new(-32000.0, -32000.0)), ..normal };
        assert_eq!(see(gone), WindowPlace { maximized: true, ..place });
        assert_eq!(see(normal), place);
        app.full_screen = Some(Instant::now());
        let _ = app.update(Message::WindowSettled(Some(large)));
        assert_eq!(app.settings.interface.window, Some(place));
        // Na primeira vez já maximizada, ela volta para o tamanho de sempre.
        let first = remember(None, large);
        assert_eq!((first.width, first.height, first.maximized), (1280, 800, true));
    }
}
