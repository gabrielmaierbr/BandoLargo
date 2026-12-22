//! Protótipo da etapa 0: voz e tela entre dois computadores da mesma rede.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod call;
#[cfg(windows)]
mod clock;
#[cfg(windows)]
mod control;
#[cfg(windows)]
mod foreground;
#[cfg(windows)]
mod game;
#[cfg(windows)]
mod invite;
#[cfg(windows)]
mod measure;
#[cfg(windows)]
mod options;
#[cfg(windows)]
mod presents;
#[cfg(windows)]
mod session;
#[cfg(windows)]
mod share;
#[cfg(windows)]
mod signaling;
#[cfg(windows)]
mod state;
#[cfg(windows)]
mod voice;
#[cfg(windows)]
mod watch;

#[cfg(windows)]
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[cfg(windows)]
fn main() -> iced::Result {
    use app::App;
    use prototipo_captura::{fonts, gpu, theme};
    use prototipo_video::timer::PreciseTimer;

    gpu::prefer_direct3d12();
    let _timer = PreciseTimer::start();
    let options = options::Options::parse(std::env::args().skip(1)).unwrap_or_else(|error| {
        eprintln!("{error}");
        std::process::exit(2);
    });
    // Coberta, a janela deixa de mudar a tela e os testes automáticos medem uma imagem parada.
    let on_top = options.measure || options.run_for.is_some();
    let mut application =
        iced::application(move || App::new(options.clone()), App::update, App::view)
            .title(App::title)
            .theme(|_: &App| theme::dark())
            .subscription(App::subscription)
            .default_font(fonts::REGULAR)
            .window(window_settings(on_top));
    for file in fonts::FILES {
        application = application.font(file);
    }
    let result = application.run();
    presents::close();
    result
}

/// Abre a janela inteira dentro da área livre da tela.
#[cfg(windows)]
fn window_settings(on_top: bool) -> iced::window::Settings {
    use iced::window::{Level, Position, Settings};
    use iced::{Point, Size};

    let mut settings = Settings {
        level: if on_top { Level::AlwaysOnTop } else { Level::Normal },
        ..Settings::default()
    };
    match bandolargo_window::primary() {
        Ok(area) => {
            // Moldura do Windows em 100%, com sobra.
            let frame = bandolargo_window::Size { width: 16.0, height: 39.0 };
            let window = area.place();
            // O Iced mede o conteúdo, sem a moldura.
            let content = |size: bandolargo_window::Size| {
                Size::new(size.width - frame.width, size.height - frame.height)
            };
            settings.size = content(window.size);
            settings.min_size = Some(content(window.minimum));
            settings.position = Position::Specific(Point::new(window.x, window.y));
            settings.maximized = window.maximized;
        }
        Err(error) => eprintln!("área da tela desconhecida: {error}"),
    }
    settings
}

#[cfg(not(windows))]
fn main() {
    eprintln!("este protótipo só funciona no Windows");
}
