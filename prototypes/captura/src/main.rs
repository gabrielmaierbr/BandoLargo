//! Protótipo da etapa 0: captura o monitor principal e mostra na janela.

mod app;
mod capture;
mod frame;
mod options;
mod screen;

use app::App;
use options::Options;

fn main() -> iced::Result {
    let options = Options::parse(std::env::args().skip(1)).unwrap_or_else(|error| {
        eprintln!("{error}");
        std::process::exit(2);
    });
    iced::application(move || App::new(options), App::update, App::view)
        .title(App::title)
        .theme(app::theme)
        .subscription(App::subscription)
        .window_size((1120.0, 720.0))
        .run()
}
