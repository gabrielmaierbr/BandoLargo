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
mod invite;
#[cfg(windows)]
mod measure;
#[cfg(windows)]
mod options;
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
            .window_size((1120.0, 720.0))
            .level(if on_top {
                iced::window::Level::AlwaysOnTop
            } else {
                iced::window::Level::Normal
            });
    for file in fonts::FILES {
        application = application.font(file);
    }
    application.run()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("este protótipo só funciona no Windows");
}
