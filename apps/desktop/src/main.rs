//! BandoLargo: voz, tela e webcam entre amigos, direto entre os computadores.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod bootstrap;
mod call;
mod camera;
mod chat;
mod fit;
mod graphics;
mod people;
mod pictures;
mod ping;
mod sharing;
mod shortcuts;
mod ui;
mod update;
mod watching;

fn main() -> iced::Result {
    graphics::prefer_x11();
    if update::take_over() {
        return Ok(());
    }
    graphics::prefer_direct3d12();
    bootstrap::run()
}
