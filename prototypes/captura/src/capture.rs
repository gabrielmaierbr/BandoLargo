//! Captura do monitor principal. Cada sistema tem o próprio arquivo.

#[cfg(windows)]
#[path = "capture/windows.rs"]
mod platform;

#[cfg(not(windows))]
#[path = "capture/unsupported.rs"]
mod platform;

pub use platform::Capture;

/// Por onde o quadro passa até a janela.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Path {
    /// Fica na placa de vídeo. Se não der, usa a memória.
    #[default]
    Gpu,
    Memory,
}

#[derive(Debug, Clone)]
pub enum CaptureError {
    #[cfg_attr(windows, allow(dead_code))]
    Unsupported,
    #[cfg_attr(not(windows), allow(dead_code))]
    Failed(String),
}
