//! Abre a janela e liga as peças.

use iced::window;

use crate::app::App;
use crate::ui::fonts;

const ICON: &[u8] = include_bytes!("../../../assets/brand/icone-64.png");

pub fn run() -> iced::Result {
    let mut application = iced::application(App::open, App::update, App::view)
        .title(App::title)
        .theme(App::theme)
        .subscription(App::subscription)
        .default_font(fonts::REGULAR)
        .window(window_settings());
    for file in fonts::FILES {
        application = application.font(file);
    }
    application.run()
}

fn window_settings() -> window::Settings {
    let settings = window::Settings {
        icon: icon(),
        // A sala precisa se despedir antes de a janela sumir.
        exit_on_close_request: false,
        ..window::Settings::default()
    };
    placed(settings)
}

/// Abre a janela inteira dentro da área livre da tela.
#[cfg(windows)]
fn placed(mut settings: window::Settings) -> window::Settings {
    use iced::{Point, Size};

    if let Ok((area, frame)) = bandolargo_window::primary() {
        let window = area.place();
        // O Iced mede o conteúdo, sem a moldura.
        let content = |size: bandolargo_window::Size| {
            Size::new(size.width - frame.width, size.height - frame.height)
        };
        settings.size = content(window.size);
        settings.min_size = Some(content(window.minimum));
        settings.position = window::Position::Specific(Point::new(window.x, window.y));
        settings.maximized = window.maximized;
    }
    settings
}

#[cfg(not(windows))]
fn placed(settings: window::Settings) -> window::Settings {
    settings
}

fn icon() -> Option<window::Icon> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(ICON)).read_info().ok()?;
    let mut pixels = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut pixels).ok()?;
    window::icon::from_rgba(pixels, info.width, info.height).ok()
}

#[cfg(test)]
mod tests {
    #[test]
    fn window_icon_is_valid() {
        assert!(super::icon().is_some());
    }
}
