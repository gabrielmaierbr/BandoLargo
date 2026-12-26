//! Microfone, voz recebida e sons do programa.
//!
//! Não decide quem está mudo: obedece ao que [`Engine::set_sending`] e
//! [`Engine::set_hearing`] mandarem.

pub mod block;
mod cleaner;
mod clip;
pub mod codec;
mod cues;
mod engine;
mod gate;
pub mod jingle;
mod keeper;
mod level;
mod memory;
mod microphone;
pub mod note;
pub mod outside;
mod platform;
mod player;
mod sound;
mod speaker;

pub use clip::{Clip, ClipFeed};
pub use cues::{Cue, Cues};
pub use engine::{Engine, Music, Speakers, Stats, Stream, kept};
pub use level::Level;
pub use platform::{Device, Flow, Heard, Playing, devices, playing};
pub use player::{MAX_VOLUME, Volume};
pub use sound::ScreenSound;
pub use speaker::Speaker;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
