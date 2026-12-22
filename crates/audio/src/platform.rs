//! Aparelhos de som do sistema.

#[cfg(windows)]
mod loopback;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use loopback::listen;
#[cfg(windows)]
pub use windows::{Stream, default_device, devices, exists, play, record};

#[cfg(not(windows))]
mod unsupported;
#[cfg(not(windows))]
pub use unsupported::{Stream, default_device, devices, exists, listen, play, record};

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
