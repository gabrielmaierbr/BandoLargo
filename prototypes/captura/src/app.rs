use std::sync::Arc;
use std::time::{Duration, Instant};

use bandolargo_i18n::Language;
use iced::widget::{button, center, column, container, pick_list, row, shader, space, text};
use iced::{Center, Color, Element, Fill, Subscription, Task, Theme, theme, window};

use crate::capture::{Capture, CaptureError, Path};
use crate::fonts;
use crate::frame::{Pixels, Rates, Shared, Totals};
use crate::options::Options;
use crate::screen::Screen;

const REFRESH: Duration = Duration::from_millis(500);

pub struct App {
    language: Language,
    capture: Option<Capture>,
    shared: Arc<Shared>,
    error: Option<CaptureError>,
    rates: Rates,
    last_totals: Totals,
    last_refresh: Instant,
    started: Instant,
    run_for: Option<Duration>,
    path: Path,
}

#[derive(Debug, Clone)]
pub enum Message {
    LanguageSelected(Language),
    ToggleCapture,
    Tick(Instant),
}

impl App {
    pub fn new(options: Options) -> Self {
        let now = Instant::now();
        let mut app = Self {
            language: options.language.unwrap_or_else(Language::detect),
            capture: None,
            shared: Arc::default(),
            error: None,
            rates: Rates::default(),
            last_totals: Totals::default(),
            last_refresh: now,
            started: now,
            run_for: options.run_for,
            path: options.path,
        };
        if app.run_for.is_some() {
            app.start();
        }
        app
    }

    pub fn title(&self) -> String {
        self.language.texts().capture.window_title.to_owned()
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::LanguageSelected(language) => self.language = language,
            Message::ToggleCapture if self.capture.is_some() => self.stop(),
            Message::ToggleCapture => self.start(),
            Message::Tick(now) => return self.tick(now),
        }
        Task::none()
    }

    fn start(&mut self) {
        self.shared = Arc::default();
        self.rates = Rates::default();
        self.last_totals = Totals::default();
        self.last_refresh = Instant::now();
        self.started = self.last_refresh;
        match Capture::start(self.shared.clone(), self.path) {
            Ok(capture) => {
                self.capture = Some(capture);
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn stop(&mut self) {
        self.error = self.capture.take().and_then(|capture| capture.stop().err());
        self.shared = Arc::default();
    }

    fn tick(&mut self, now: Instant) -> Task<Message> {
        if self.capture.as_ref().is_some_and(Capture::is_finished) {
            self.stop();
        }
        let elapsed = now.saturating_duration_since(self.last_refresh);
        if elapsed >= REFRESH {
            let totals = self.shared.totals();
            self.rates = Rates::between(self.last_totals, totals, elapsed);
            self.last_totals = totals;
            self.last_refresh = now;
        }
        let elapsed = now.saturating_duration_since(self.started);
        if self.run_for.is_some_and(|limit| elapsed >= limit) {
            self.report(elapsed);
            self.stop();
            return iced::exit();
        }
        Task::none()
    }

    /// Resumo da medição automática, para copiar nas notas do projeto.
    fn report(&self, elapsed: Duration) {
        let rates = Rates::between(Totals::default(), self.shared.totals(), elapsed);
        let size = self.shared.latest().map(|frame| (frame.width, frame.height));
        println!("caminho={:?} tamanho={size:?} erro={:?}", self.current_path(), self.error);
        println!("{rates:.2?}");
    }

    /// Caminho realmente usado pelo último quadro.
    fn current_path(&self) -> Option<Path> {
        self.shared.latest().map(|frame| match frame.pixels {
            Pixels::Memory { .. } => Path::Memory,
            #[cfg(windows)]
            Pixels::Gpu(_) => Path::Gpu,
        })
    }

    pub fn subscription(&self) -> Subscription<Message> {
        if self.capture.is_some() || self.run_for.is_some() {
            window::frames().map(Message::Tick)
        } else {
            Subscription::none()
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        let t = &self.language.texts().capture;
        let label = if self.capture.is_some() { t.stop } else { t.start };
        let toolbar = row![
            button(text(label).font(fonts::SEMIBOLD))
                .padding([8, 16])
                .on_press(Message::ToggleCapture),
            space::horizontal(),
            text(self.language.texts().common.language).size(14),
            pick_list(Language::ALL, Some(self.language), Message::LanguageSelected),
        ]
        .spacing(16)
        .align_y(Center);

        column![toolbar, self.stage(), self.statistics()].spacing(16).padding(16).into()
    }

    fn stage(&self) -> Element<'_, Message> {
        let t = &self.language.texts().capture;
        let message = match &self.error {
            Some(CaptureError::Unsupported) => t.unsupported.to_owned(),
            Some(CaptureError::Failed(reason)) => (t.failed)(reason),
            None if self.capture.is_none() => t.idle_hint.to_owned(),
            None if self.shared.latest().is_none() => t.waiting_frame.to_owned(),
            None => {
                let screen = Screen { shared: self.shared.clone() };
                return shader(screen).width(Fill).height(Fill).into();
            }
        };
        center(text(message)).style(container::rounded_box).into()
    }

    fn statistics(&self) -> Element<'_, Message> {
        let t = &self.language.texts().capture;
        let number = |value, unit| format!("{} {unit}", self.language.decimal(value, 1));
        let size = self
            .shared
            .latest()
            .map_or_else(|| "–".to_owned(), |f| format!("{} × {}", f.width, f.height));
        row![
            statistic(t.resolution, size),
            statistic(
                t.path,
                match self.current_path() {
                    Some(Path::Gpu) => t.path_gpu.to_owned(),
                    Some(Path::Memory) => t.path_memory.to_owned(),
                    None => "–".to_owned(),
                },
            ),
            statistic(t.captured, number(self.rates.captured_fps, "FPS")),
            statistic(t.displayed, number(self.rates.displayed_fps, "FPS")),
            statistic(t.copy_time, number(self.rates.copy_ms, "ms")),
            statistic(t.upload_time, number(self.rates.upload_ms, "ms")),
            statistic(t.total_time, number(self.rates.total_ms, "ms")),
        ]
        .spacing(16)
        .into()
    }
}

/// Largura igual para todos, para os números não empurrarem os vizinhos.
fn statistic<'a>(label: &'a str, value: String) -> Element<'a, Message> {
    column![text(label).size(12).font(fonts::MEDIUM), text(value).size(16).font(fonts::BOLD)]
        .spacing(4)
        .width(Fill)
        .into()
}

/// Paleta escura do Gato Ninja.
pub fn theme(_app: &App) -> Theme {
    Theme::custom(
        "Gato Ninja",
        theme::Palette {
            background: Color::from_rgb8(0x0D, 0x0D, 0x12),
            text: Color::WHITE,
            primary: Color::from_rgb8(0xFF, 0x38, 0x9D),
            ..theme::Palette::DARK
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_language_while_running() {
        let mut app = App::new(Options { language: Some(Language::English), ..Options::default() });
        assert_eq!(app.title(), "BandoLargo · Capture prototype");
        for language in Language::ALL {
            let _ = app.update(Message::LanguageSelected(language));
            assert_eq!(app.title(), language.texts().capture.window_title);
        }
    }
}
