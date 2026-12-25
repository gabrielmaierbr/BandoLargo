//! O que toca no Spotify deste computador: aparece no meu perfil e para os amigos.

use std::io::Cursor;
use std::time::{Duration, Instant};

use iced::Task;
use image::ImageReader;
use nekoyobu_network::{Listening, MOST_COVER};
use nekoyobu_window::music::{self, Track};

use super::{App, Message, in_background};
use crate::pictures;

/// Tempo entre uma olhada e outra.
const LOOK: Duration = Duration::from_secs(2);
/// O ponto da faixa pode variar isto de uma olhada a outra sem alguém tê-la adiantado.
const DRIFT: Duration = Duration::from_millis(2500);
/// A capa chega um instante depois do nome. Sem ela em tantas olhadas, não tem.
const TRIES: u8 = 5;
/// Lado da capa, em pontos. Basta para uma tela com escala.
const SIDE: u32 = 112;

#[derive(Debug, Default)]
pub struct Tunes {
    now: Option<Listening>,
    /// A mesma, como o sistema a disse, e quantas vezes procurei a capa.
    known: Option<(Track, u8)>,
    looked: Option<Instant>,
    is_looking: bool,
}

/// O que se achou: a faixa, e a capa se ainda faltava.
pub type Heard = Option<(Track, Option<Vec<u8>>)>;

/// A capa como vai aos amigos.
fn small(cover: &[u8]) -> Option<Vec<u8>> {
    let mut reader = ImageReader::new(Cursor::new(cover)).with_guessed_format().ok()?;
    reader.limits(pictures::limits());
    let cover = reader.decode().ok()?.thumbnail_exact(SIDE, SIDE).into_rgba8();
    pictures::jpeg(&cover, MOST_COVER)
}

impl App {
    /// Só com a opção ligada. Desligada, nem se olha.
    pub(super) fn follow_tune(&mut self) -> Task<Message> {
        if !self.settings.interface.show_music {
            self.tunes = Tunes::default();
            return Task::none();
        }
        let is_early = self.tunes.looked.is_some_and(|at| at.elapsed() < LOOK);
        if is_early || self.tunes.is_looking || cfg!(test) {
            return Task::none();
        }
        (self.tunes.looked, self.tunes.is_looking) = (Some(Instant::now()), true);
        let has_cover = self.tunes.now.as_ref().is_some_and(|it| it.cover.is_some());
        let known = self.tunes.known.clone();
        in_background(move || {
            let track = music::track()?;
            let is_done = known
                .is_some_and(|(it, tries)| it.is_same(&track) && (has_cover || tries >= TRIES));
            let cover = if is_done { None } else { music::cover(&track) };
            Some((track, cover.and_then(|cover| small(&cover))))
        })
        .map(|heard| Message::Heard(heard.flatten()))
    }

    pub(super) fn heard_tune(&mut self, heard: Heard) {
        self.tunes.is_looking = false;
        // Desligada enquanto se olhava.
        let heard = heard.filter(|_| self.settings.interface.show_music);
        let Some((track, cover)) = heard else {
            (self.tunes.now, self.tunes.known) = (None, None);
            return self.show_tune();
        };
        let now = Instant::now();
        let mut new = Listening {
            title: track.title.clone(),
            artist: track.artist.clone(),
            album: track.album.clone(),
            began: now.checked_sub(track.at).unwrap_or(now),
            length: track.length,
            cover: cover.map(Into::into),
        };
        let tries = self.tunes.known.as_ref().filter(|(known, _)| known.is_same(&track));
        let tries = tries.map_or(0, |(_, tries)| *tries);
        if let Some(old) = self.tunes.now.take().filter(|old| old.is_same(&new)) {
            let moved = old.began.max(new.began).duration_since(old.began.min(new.began));
            if moved < DRIFT {
                new.began = old.began;
            }
            new.cover = new.cover.or(old.cover);
        }
        (self.tunes.now, self.tunes.known) = (Some(new), Some((track, tries.saturating_add(1))));
        self.show_tune();
    }

    fn show_tune(&mut self) {
        let cover = self.tunes.now.as_ref().and_then(|it| it.cover.clone());
        self.portraits.set_cover(None, cover);
        self.follow_presence();
    }

    pub(super) const fn my_tune(&self) -> Option<&Listening> {
        self.tunes.now.as_ref()
    }

    pub(super) fn show_music(&mut self, on: bool) {
        self.settings.interface.show_music = on;
        if !on {
            self.tunes = Tunes::default();
            self.show_tune();
        }
        self.persist();
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::app;
    use super::*;

    fn track(title: &str, at: u64) -> Track {
        Track {
            title: title.into(),
            artist: "Ana".into(),
            album: "Disco".into(),
            at: Duration::from_secs(at),
            length: Duration::from_secs(200),
        }
    }

    #[test]
    fn a_song_is_told_once_and_follows_who_skips_it() {
        let mut ana = app("Ana");
        let cover = image::RgbImage::from_pixel(300, 300, image::Rgb([200, 40, 90]));
        let mut file = Cursor::new(Vec::new());
        cover.write_to(&mut file, image::ImageFormat::Png).unwrap();
        let cover = small(&file.into_inner()).unwrap();
        assert!(cover.starts_with(&[0xFF, 0xD8]) && cover.len() <= MOST_COVER);

        ana.heard_tune(Some((track("Um", 10), None)));
        let first = ana.my_tune().unwrap().clone();
        assert!((first.at().as_secs(), first.cover.is_none()) == (10, true));
        assert_eq!(ana.standing().listening.as_ref(), Some(&first));
        // A capa vem depois. O ponto, que treme um pouco, continua o mesmo.
        ana.heard_tune(Some((track("Um", 11), Some(cover))));
        let second = ana.my_tune().unwrap().clone();
        assert!(second.cover.is_some() && second.began == first.began);
        assert!(ana.portraits.cover(None).is_some());
        // Sem nada de novo, nada muda para os amigos. Adiantada, sim.
        ana.heard_tune(Some((track("Um", 10), None)));
        assert_eq!(ana.standing().listening.as_ref(), Some(&second));
        ana.heard_tune(Some((track("Um", 90), None)));
        assert_eq!(ana.standing().listening.as_ref().unwrap().at().as_secs(), 90);
        // Outra faixa começa sem a capa da anterior.
        ana.heard_tune(Some((track("Dois", 0), None)));
        assert!(ana.my_tune().unwrap().cover.is_none() && ana.portraits.cover(None).is_none());

        // Invisível, ninguém fica sabendo. Desligada a opção, nem eu.
        ana.set_mood(nekoyobu_network::Mood::Invisible);
        assert!(ana.standing().listening.is_none() && ana.my_tune().is_some());
        ana.set_mood(nekoyobu_network::Mood::Online);
        assert!(ana.standing().listening.is_some());
        ana.show_music(false);
        assert!(ana.standing().listening.is_none() && ana.my_tune().is_none());
        ana.heard_tune(Some((track("Três", 0), None)));
        assert!(ana.my_tune().is_none(), "chegou depois de desligar");
    }
}
