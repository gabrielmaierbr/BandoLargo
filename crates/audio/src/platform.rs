//! Aparelhos de som do sistema.

#[cfg(windows)]
mod loopback;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use loopback::listen;
#[cfg(windows)]
pub use windows::{Stream, default_device, devices, exists, play, record};

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::{Stream, default_device, devices, exists, listen, play, playing, record};

#[cfg(target_os = "linux")]
mod pulse;
#[cfg(target_os = "linux")]
pub use pulse::{Stream, default_device, devices, exists, listen, play, playing, record};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// Microfones.
    Input,
    /// Fones e caixas.
    Output,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
}

/// Programa que está tocando algo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playing {
    pub process: u32,
    pub name: String,
}

/// No Windows os programas são escolhidos pelas janelas.
#[cfg(windows)]
pub const fn playing() -> Vec<Playing> {
    Vec::new()
}

/// Que programas ouvir, com os processos que eles abriram.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    Only(u32),
    AllBut(u32),
}

/// Recebe amostras intercaladas, a quantidade de canais e quando a primeira foi captada.
pub type OnInput = Box<dyn FnMut(&[f32], usize, u64) + Send>;
/// Preenche amostras intercaladas. O instante é quando a primeira vai sair no fone.
pub type OnOutput = Box<dyn FnMut(&mut [f32], usize, u64) + Send>;
