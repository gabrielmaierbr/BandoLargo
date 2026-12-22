//! BandoLargo: voz, tela e webcam entre amigos, direto entre os computadores.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod bootstrap;
mod call;
mod ui;

fn main() -> iced::Result {
    bootstrap::run()
}
