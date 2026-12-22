//! Protótipo da etapa 0: captura o monitor principal e mostra na janela.

mod app;
mod capture;
mod fonts;
mod frame;
#[cfg(windows)]
mod gpu;
mod options;
mod screen;

use app::App;
use options::Options;

fn main() -> iced::Result {
    #[cfg(windows)]
    gpu::prefer_direct3d12();
    let options = Options::parse(std::env::args().skip(1)).unwrap_or_else(|error| {
        eprintln!("{error}");
        std::process::exit(2);
    });
    let mut application = iced::application(move || App::new(options), App::update, App::view)
        .title(App::title)
        .theme(app::theme)
        .subscription(App::subscription)
        .default_font(fonts::REGULAR)
        .window_size((1120.0, 720.0));
    for file in fonts::FILES {
        application = application.font(file);
    }
    application.run()
}
