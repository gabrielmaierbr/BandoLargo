//! Vídeos do chat ainda não tocam dentro do programa no Linux: abrem no programa da pessoa.

use std::sync::Arc;
use std::time::Duration;

use crate::{Film, Playback, Screen, Sound};

pub struct Player {
    pub screen: Arc<Screen>,
}

impl Player {
    pub fn open(_: Film, _: Box<dyn Sound>) -> Self {
        Self { screen: Arc::default() }
    }

    pub fn state(&self) -> Playback {
        Playback { trouble: Some(String::new()), ..Playback::default() }
    }

    pub const fn pause(&self, _: bool) {}

    pub const fn seek(&self, _: Duration) {}
}
