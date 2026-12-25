//! Vídeo ou mensagem de voz do chat que está tocando. Um de cada vez.

use std::sync::Arc;
use std::time::Duration;

use bandolargo_audio::note::{self, Recorder};
use bandolargo_audio::{Clip, ClipFeed};
use bandolargo_network::FileId;
use bandolargo_video::{Film, Playback, Player, Screen, Sound};

/// Só tipos que nenhum sistema executa: alguns abrem em outro programa.
const KINDS: [&str; 8] = ["mp4", "m4v", "mov", "mkv", "webm", "avi", "wmv", "3gp"];

pub fn is_film(name: &str) -> bool {
    let kind = name.rsplit_once('.').map(|(_, kind)| kind.to_lowercase());
    kind.is_some_and(|kind| KINDS.contains(&kind.as_str()))
}

/// Uma mensagem de voz, ou um áudio de outro programa no mesmo formato.
pub fn is_audio(name: &str) -> bool {
    let kind = name.rsplit_once('.').map(|(_, kind)| kind.to_lowercase());
    kind.is_some_and(|kind| ["ogg", "opus", "oga"].contains(&kind.as_str()))
}

/// Maior do que uma mensagem de voz de cinco minutos chega a ser.
const LARGEST_AUDIO: u64 = 4 * 1024 * 1024;

/// Chega sem precisar ser aceita, como uma imagem.
pub fn audio_comes_alone(name: &str, size: u64) -> bool {
    is_audio(name) && size <= LARGEST_AUDIO
}

/// O nome diz quanto dura, para aparecer antes de o arquivo chegar.
pub fn audio_name(length: Duration) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let now = now.map_or(0, |now| now.as_secs());
    let day = bandolargo_window::local_moment(now).map_or_else(
        || now.to_string(),
        |it| {
            let (date, time) = ((it.year, it.month, it.day), (it.hour, it.minute, it.second));
            let (date, time) = (
                format!("{:04}{:02}{:02}", date.0, date.1, date.2),
                format!("{:02}{:02}{:02}", time.0, time.1, time.2),
            );
            format!("{date}-{time}")
        },
    );
    format!("audio-{day}-{}s.ogg", length.as_secs().max(1))
}

pub fn length_in(name: &str) -> Option<Duration> {
    let seconds = name.strip_prefix("audio-")?.strip_suffix("s.ogg")?.rsplit_once('-')?.1;
    seconds.parse().ok().filter(|seconds| *seconds < 3600).map(Duration::from_secs)
}

/// O que se gravou, em um arquivo na pasta passageira.
pub fn keep_audio(recorder: Recorder, folder: &std::path::Path) -> Option<std::path::PathBuf> {
    let path = folder.join(audio_name(recorder.length()));
    std::fs::write(&path, recorder.finish()?).ok()?;
    Some(path)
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
    media: Media,
}

enum Media {
    Film(Player, Clip),
    Audio(note::Player),
}

impl Showing {
    pub fn start(id: FileId, film: Film, output: Option<String>, volume: u16) -> Self {
        let (clip, feed) = Clip::open(output, percent(volume));
        Self { id, media: Media::Film(Player::open(film, Box::new(Speaker(feed))), clip) }
    }

    pub fn start_audio(
        id: FileId,
        sound: note::Sound,
        output: Option<String>,
        volume: u16,
    ) -> Self {
        Self { id, media: Media::Audio(note::Player::open(sound, output, percent(volume))) }
    }

    pub fn state(&self) -> Playback {
        match &self.media {
            Media::Film(player, _) => player.state(),
            Media::Audio(player) => {
                let note::Progress { length, position, paused, ended } = player.progress();
                Playback { length, position, paused, ended, ..Playback::default() }
            }
        }
    }

    /// Onde o vídeo aparece.
    pub const fn screen(&self) -> Option<&Arc<Screen>> {
        match &self.media {
            Media::Film(player, _) => Some(&player.screen),
            Media::Audio(_) => None,
        }
    }

    pub fn toggle(&self) {
        match &self.media {
            Media::Film(player, _) => player.pause(!player.state().paused),
            Media::Audio(player) => player.toggle(),
        }
    }

    /// `part` vai de 0 a 1.
    pub fn go_to(&self, part: f32) {
        match &self.media {
            Media::Film(player, _) => {
                player.seek(player.state().length.mul_f32(part.clamp(0.0, 1.0)));
            }
            Media::Audio(player) => player.go_to(part),
        }
    }

    const fn clip(&self) -> &Clip {
        match &self.media {
            Media::Film(_, clip) => clip,
            Media::Audio(player) => player.clip(),
        }
    }

    pub fn set_volume(&self, volume: u16) {
        self.clip().set_volume(percent(volume));
    }

    pub fn choose_output(&self, device: Option<String>) {
        self.clip().choose_output(device);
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
        let name = audio_name(Duration::from_millis(72_900));
        assert!(is_audio(&name) && !is_film(&name), "{name}");
        assert_eq!(length_in(&name), Some(Duration::from_secs(72)));
        assert!(length_in("audio-musica.ogg").is_none() && !is_audio("a.ogg.exe"));
        assert!(!is_film("mp4") && !is_film("jogada.mp4.exe") && !is_film("foto.png"));
    }
}
