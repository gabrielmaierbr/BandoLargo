//! Captura do monitor principal. Cada sistema tem o próprio arquivo.

#[cfg(windows)]
#[path = "capture/windows.rs"]
mod platform;

#[cfg(not(windows))]
#[path = "capture/unsupported.rs"]
mod platform;

pub use platform::Capture;

#[derive(Debug, Clone)]
pub enum CaptureError {
    #[cfg_attr(windows, allow(dead_code))]
    Unsupported,
    #[cfg_attr(not(windows), allow(dead_code))]
    Failed(String),
}
