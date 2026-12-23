//! Vídeo do chat que está tocando. Um de cada vez.

use std::time::Duration;

use bandolargo_audio::{Clip, ClipFeed};
use bandolargo_network::FileId;
use bandolargo_video::{Film, Playback, Player, Sound};

/// Só tipos que nenhum sistema executa: alguns abrem em outro programa.
const KINDS: [&str; 8] = ["mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "3gp"];

pub fn is_film(name: &str) -> bool {
    let kind = name.rsplit_once('.').map(|(_, kind)| kind.to_lowercase());
    kind.is_some_and(|kind| KINDS.contains(&kind.as_str()))
}

struct Speaker(ClipFeed);

impl Sound for Speaker {
    fn free(&self) -> usize {
        self.0.free()
    }

    fn push(&mut self, samples: &[f32]) -> usize {
        self.0.push(samples)
    }

    fn played(&self) -> u64 {
        self.0.played()
    }

    fn clear(&mut self) {
        self.0.clear();
    }

    fn hold(&mut self, on: bool) {
        self.0.hold(on);
    }
}

/// Descartar fecha o vídeo e a saída de som.
pub struct Showing {
    pub id: FileId,
    pub player: Player,
    pub clip: Clip,
}

impl Showing {
    pub fn start(id: FileId, film: Film, output: Option<String>, volume: u16) -> Self {
        let (clip, feed) = Clip::open(output, percent(volume));
        Self { id, player: Player::open(film, Box::new(Speaker(feed))), clip }
    }

    pub fn state(&self) -> Playback {
        self.player.state()
    }

    pub fn toggle(&self) {
        self.player.pause(!self.state().paused);
    }

    /// `part` vai de 0 a 1.
    pub fn go_to(&self, part: f32) {
        self.player.seek(self.state().length.mul_f32(part.clamp(0.0, 1.0)));
    }

    pub fn set_volume(&self, volume: u16) {
        self.clip.set_volume(percent(volume));
    }
}

fn percent(volume: u16) -> u8 {
    u8::try_from(volume).unwrap_or(100).min(100)
}

/// Minutos e segundos, e horas só quando houver.
pub fn clock(time: Duration) -> String {
    let all = time.as_secs();
    let (hours, minutes, seconds) = (all / 3600, all / 60 % 60, all % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_names_are_understood() {
        let read = |seconds| clock(Duration::from_secs(seconds));
        assert_eq!([read(7), read(754), read(3725)], ["0:07", "12:34", "1:02:05"]);
        assert!(is_film("Jogada.MP4") && is_film("a.b.webm"));
        assert!(!is_film("mp4") && !is_film("jogada.mp4.exe") && !is_film("foto.png"));
    }
}
