//! Abre a janela e liga as peças.

use iced::{Point, Size, window};
use nekoyobu_storage::WindowPlace;

use crate::app::App;
use crate::ui::{float, fonts, motion};

const ICON: &[u8] = include_bytes!("../../../assets/brand/icone-64.png");

pub fn run() -> iced::Result {
    motion::enable(nekoyobu_window::wants_animations());
    let mut application = iced::daemon(App::open, App::handle, App::window)
        .title(App::title)
        .theme(App::theme)
        .subscription(App::subscription)
        .default_font(fonts::REGULAR);
    for file in fonts::FILES {
        application = application.font(file);
    }
    application.run()
}

/// Embaixo, à direita, na área livre da tela.
#[cfg(windows)]
fn corner(size: Size) -> window::Position {
    const MARGIN: f32 = 20.0;
    nekoyobu_window::primary().map_or(window::Position::Default, |area| {
        let x = area.x + area.size.width - size.width - MARGIN;
        let y = area.y + area.size.height - size.height - MARGIN;
        window::Position::Specific(Point::new(x, y))
    })
}

/// A janela flutuante, no canto da tela ou onde a pessoa a deixou da última vez.
pub fn float_settings(place: Option<(Point, Size)>) -> window::Settings {
    let size = place.map_or(float::USUAL, |(_, size)| size);
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut settings = window::Settings {
        icon: icon(),
        size,
        min_size: Some(float::SMALLEST),
        decorations: false,
        level: window::Level::AlwaysOnTop,
        exit_on_close_request: false,
        ..window::Settings::default()
    };
    #[cfg(windows)]
    {
        use iced::window::settings::platform::CornerPreference;

        settings.platform_specific.corner_preference = CornerPreference::Round;
        settings.platform_specific.undecorated_shadow = true;
        settings.platform_specific.skip_taskbar = true;
        settings.platform_specific.drag_and_drop = false;
        settings.position =
            place.map_or_else(|| corner(size), |(point, _)| window::Position::Specific(point));
    }
    settings
}

/// Um amigo chamando, no canto da tela. No Windows, quem a mostra é [`nekoyobu_window::show_quietly`]:
/// aberta do jeito comum, ela tiraria o jogo da frente.
pub fn ring_settings(size: Size) -> window::Settings {
    let mut settings = float_settings(Some((Point::ORIGIN, size)));
    settings.min_size = None;
    settings.resizable = false;
    #[cfg(windows)]
    {
        settings.visible = false;
        settings.position = corner(size);
    }
    settings
}

/// Quem fala, por cima do jogo. Nasce escondida: quem a mostra é [`nekoyobu_window::hover`], sem
/// tirar o jogo da frente.
pub fn overlay_settings(size: Size) -> window::Settings {
    let mut settings = ring_settings(size);
    settings.visible = false;
    settings
}

/// A que mostra uma falha, no meio da tela.
pub fn crash_settings(size: Size) -> window::Settings {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut settings = window::Settings {
        icon: icon(),
        size,
        min_size: Some(Size::new(460.0, 320.0)),
        position: window::Position::Centered,
        // Nas provas ela existe sem aparecer.
        visible: std::env::var_os("NEKO_FALHA").is_none(),
        ..window::Settings::default()
    };
    #[cfg(windows)]
    {
        use iced::window::settings::platform::CornerPreference;
        settings.decorations = false;
        settings.platform_specific.corner_preference = CornerPreference::Round;
        settings.platform_specific.undecorated_shadow = true;
    }
    settings
}

/// O menu do ícone, ao lado do mouse, sem botão na barra de tarefas.
#[cfg(windows)]
pub fn menu_settings(mouse: (i32, i32), size: Size) -> window::Settings {
    use iced::window::settings::platform::CornerPreference;

    let place = nekoyobu_window::beside_mouse(mouse, (size.width, size.height));
    let place = place.unwrap_or_default();
    let mut settings = window::Settings {
        size,
        position: window::Position::Specific(Point::new(place.0, place.1)),
        resizable: false,
        decorations: false,
        level: window::Level::AlwaysOnTop,
        exit_on_close_request: false,
        ..window::Settings::default()
    };
    settings.platform_specific.corner_preference = CornerPreference::Round;
    settings.platform_specific.undecorated_shadow = true;
    settings.platform_specific.skip_taskbar = true;
    settings.platform_specific.drag_and_drop = false;
    settings
}

/// Nos outros sistemas quem desenha o menu é o ambiente.
#[cfg(not(windows))]
pub fn menu_settings(_: (i32, i32), size: Size) -> window::Settings {
    window::Settings { size, ..window::Settings::default() }
}

/// `last`: como a pessoa a deixou.
pub fn window_settings(last: Option<WindowPlace>) -> window::Settings {
    let settings = window::Settings {
        icon: icon(),
        // A sala precisa se despedir antes de a janela sumir.
        exit_on_close_request: false,
        ..window::Settings::default()
    };
    placed(settings, last)
}

/// Abre a janela inteira dentro da área livre da tela.
#[cfg(windows)]
fn placed(mut settings: window::Settings, last: Option<WindowPlace>) -> window::Settings {
    use iced::window::settings::platform::CornerPreference;
    // A moldura é nossa. Do Windows ficam a sombra e os cantos.
    settings.decorations = false;
    settings.platform_specific.undecorated_shadow = true;
    settings.platform_specific.corner_preference = CornerPreference::Round;
    if let Ok(area) = nekoyobu_window::primary() {
        let window = area.place();
        let content = |size: nekoyobu_window::Size| Size::new(size.width, size.height);
        settings.size = content(window.size);
        settings.min_size = Some(content(window.minimum));
        settings.position = window::Position::Specific(Point::new(window.x, window.y));
        settings.maximized = window.maximized;
        if let Some(last) = last {
            settings.maximized = last.maximized;
            #[allow(clippy::cast_precision_loss)]
            let size =
                nekoyobu_window::Size { width: last.width as f32, height: last.height as f32 };
            if let Some(((x, y), size)) = nekoyobu_window::reopen((last.x, last.y), size) {
                settings.size = content(size);
                settings.position = window::Position::Specific(Point::new(x, y));
            }
        }
    }
    settings
}

#[cfg(not(windows))]
fn placed(mut settings: window::Settings, last: Option<WindowPlace>) -> window::Settings {
    let content = |size: nekoyobu_window::Size| Size::new(size.width, size.height);
    settings.size = content(nekoyobu_window::IDEAL);
    settings.min_size = Some(content(nekoyobu_window::MINIMUM));
    // O lugar quem escolhe é o sistema: no Wayland um programa nem fica sabendo dele.
    if let Some(last) = last {
        let least = nekoyobu_window::MINIMUM;
        #[allow(clippy::cast_precision_loss)]
        let size = (last.width as f32, last.height as f32);
        settings.size = Size::new(size.0.max(least.width), size.1.max(least.height));
        settings.maximized = last.maximized;
    }
    // Liga a janela ao ícone e ao nome do programa.
    #[cfg(target_os = "linux")]
    "Nekoyobu".clone_into(&mut settings.platform_specific.application_id);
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
