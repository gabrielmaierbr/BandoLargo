//! Partes do vídeo reutilizadas pelos outros protótipos.
#![cfg(windows)]

pub mod decoder;
pub mod encoder;
pub mod gpu;
mod nvenc;
pub mod pace;
pub mod screen;
pub mod timer;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    H264,
    Av1,
}
