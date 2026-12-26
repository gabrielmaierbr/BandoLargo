//! Nekoyobu: voz, tela e webcam entre amigos, direto entre os computadores.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod bootstrap;
mod call;
mod camera;
mod chat;
mod crash;
mod effect;
mod emoji;
mod film;
mod fit;
mod friends;
mod graphics;
mod journal;
mod marks;
mod mention;
mod past;
mod people;
mod pictures;
mod ping;
mod portraits;
mod preview;
mod report;
mod sharing;
mod shortcuts;
mod stickers;
mod tray;
mod ui;
mod update;
mod watching;

use nekoyobu_storage::place;

fn main() -> iced::Result {
    // A cópia presa, que só abre o som dos outros. Antes de qualquer outra coisa.
    if std::env::args().nth(1).as_deref() == Some(nekoyobu_audio::outside::WORD) {
        nekoyobu_audio::outside::serve();
        return Ok(());
    }
    if std::env::args().nth(1).as_deref() == Some(crash::WORD) {
        let words: Vec<_> = std::env::args().skip(2).collect();
        graphics::draw_by_processor();
        return crash::serve(&words);
    }
    #[cfg(windows)]
    if std::env::args().nth(1).as_deref() == Some(update::SWAP) {
        let is_done = std::env::args().nth(2).is_some_and(|from| update::swap_for_everyone(&from));
        std::process::exit(i32::from(!is_done));
    }
    #[cfg(windows)]
    {
        nekoyobu_window::harden();
        nekoyobu_window::claim_thread();
    }
    graphics::prefer_x11();
    // Antes de trocar a versão: a cópia aberta pode estar no meio de uma chamada.
    if !tray::claim() || update::take_over() {
        return Ok(());
    }
    // Antes de ler qualquer coisa. Se não der, o que já estava continua valendo.
    let _ = place::settle(std::env::args().skip(1).any(|word| word == update::ADOPT));
    crash::arm();
    graphics::prefer_direct3d12();
    nekoyobu_audio::outside::enable();
    let result = bootstrap::run();
    nekoyobu_video::settle(std::time::Duration::from_secs(3));
    journal::settle(std::time::Duration::from_secs(3));
    update::follow_through();
    result
}
