//! BandoLargo: voz, tela e webcam entre amigos, direto entre os computadores.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod bootstrap;
mod call;
mod camera;
mod chat;
mod film;
mod fit;
mod friends;
mod graphics;
mod journal;
mod people;
mod pictures;
mod ping;
mod portraits;
mod preview;
mod report;
mod sharing;
mod shortcuts;
mod tray;
mod ui;
mod update;
mod watching;

fn main() -> iced::Result {
    graphics::prefer_x11();
    // Antes de trocar a versão: a cópia aberta pode estar no meio de uma chamada.
    if !tray::claim() || update::take_over() {
        return Ok(());
    }
    graphics::prefer_direct3d12();
    let result = bootstrap::run();
    bandolargo_video::settle(std::time::Duration::from_secs(3));
    journal::settle(std::time::Duration::from_secs(3));
    result
}
