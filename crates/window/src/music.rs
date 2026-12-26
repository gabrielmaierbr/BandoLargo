//! A música que toca no Spotify deste computador, pelo que o próprio sistema já mostra nos controles de
//! mídia.
//!
//! Só dele, a pedido do usuário. Outros programas também aparecem ali, como um navegador, com o nome do
//! vídeo ou da página: nada deles é lido.

use std::time::Duration;

/// Uma faixa tocando agora. Parada, não há nada a mostrar.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Em que ponto está, e quanto dura. Zero, o programa não diz.
    pub at: Duration,
    pub length: Duration,
}

impl Track {
    pub fn is_same(&self, other: &Self) -> bool {
        (&self.title, &self.artist, &self.album) == (&other.title, &other.artist, &other.album)
    }
}

/// Maior que qualquer capa de verdade.
#[cfg(not(target_os = "macos"))]
const MOST_COVER: usize = 4 * 1024 * 1024;

/// Se é o Spotify, pelo nome que o programa dá ao sistema. Muda conforme veio da loja ou do site.
#[cfg(any(windows, test))]
fn is_spotify(id: &str) -> bool {
    id.to_lowercase().starts_with("spotify")
}

/// O que toca agora. Leva alguns milésimos: rodar fora da tela.
pub fn track() -> Option<Track> {
    system::track()
}

/// A imagem da capa desta faixa, em JPEG ou PNG. `None` se ela já mudou ou não tem uma.
pub fn cover(of: &Track) -> Option<Vec<u8>> {
    system::cover(of)
}

#[cfg(windows)]
mod system {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    };
    use windows::Storage::Streams::{Buffer, DataReader, InputStreamOptions};

    use super::{MOST_COVER, Track, is_spotify};

    /// De 1601 a 1970, em passos de cem nanossegundos.
    const EPOCH: i64 = 116_444_736_000_000_000;

    fn span(ticks: i64) -> Duration {
        Duration::from_nanos(u64::try_from(ticks).unwrap_or(0).saturating_mul(100))
    }

    /// A do Spotify, se ele toca.
    fn session() -> Option<Session> {
        let all = Manager::RequestAsync().ok()?.join().ok()?.GetSessions().ok()?;
        let is_ours = |session: &Session| {
            session.SourceAppUserModelId().is_ok_and(|id| is_spotify(&id.to_string_lossy()))
        };
        let session = all.into_iter().find(is_ours)?;
        let status = session.GetPlaybackInfo().ok()?.PlaybackStatus().ok()?;
        (status == Status::Playing).then_some(session)
    }

    fn read(session: &Session) -> Option<Track> {
        let about = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
        let text = |it: windows::core::Result<windows::core::HSTRING>| {
            it.map(|it| it.to_string_lossy()).unwrap_or_default()
        };
        let title = text(about.Title());
        if title.is_empty() {
            return None;
        }
        let line = session.GetTimelineProperties().ok()?;
        let start = line.StartTime().ok()?.Duration;
        let length = span(line.EndTime().ok()?.Duration.saturating_sub(start));
        let said = span(line.Position().ok()?.Duration.saturating_sub(start));
        // O programa só diz de vez em quando onde está: conta o que passou desde então.
        let told = line.LastUpdatedTime().ok()?.UniversalTime.saturating_sub(EPOCH);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let since = if told > 0 { now.saturating_sub(span(told)) } else { Duration::ZERO };
        let at = said + since;
        let at = if length.is_zero() { at } else { at.min(length) };
        let (artist, album) = (text(about.Artist()), text(about.AlbumTitle()));
        Some(Track { title, artist, album, at, length })
    }

    pub fn track() -> Option<Track> {
        read(&session()?)
    }

    pub fn cover(of: &Track) -> Option<Vec<u8>> {
        let session = session()?;
        if !read(&session)?.is_same(of) {
            return None;
        }
        let about = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
        let stream = about.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
        let size = u32::try_from(stream.Size().ok()?).ok()?;
        if size == 0 || size as usize > MOST_COVER {
            return None;
        }
        let buffer = Buffer::Create(size).ok()?;
        let read = stream.ReadAsync(&buffer, size, InputStreamOptions::None).ok()?.join().ok()?;
        let mut data = vec![0; read.Length().ok()? as usize];
        DataReader::FromBuffer(&read).ok()?.ReadBytes(&mut data).ok()?;
        Some(data)
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::Track;

    pub use crate::mac::track;

    /// O Spotify só conta o endereço dela na internet, e ele não é visitado.
    pub const fn cover(_: &Track) -> Option<Vec<u8>> {
        None
    }
}

#[cfg(target_os = "linux")]
mod system {
    use std::collections::HashMap;
    use std::time::Duration;

    use zbus::{Connection, OwnedVariant};

    use super::{MOST_COVER, Track};

    type Values = HashMap<String, OwnedVariant>;

    /// Os outros programas têm outros nomes, e nem são perguntados.
    const SPOTIFY: &str = "org.mpris.MediaPlayer2.spotify";

    async fn ask() -> Option<Values> {
        let bus = Connection::session().await.ok()?;
        let place = "/org/mpris/MediaPlayer2";
        let (all, get) = (Some("org.freedesktop.DBus.Properties"), "GetAll");
        let what = &("org.mpris.MediaPlayer2.Player",);
        let answer = bus.call_method(Some(SPOTIFY), place, all, get, what).await.ok()?;
        answer.body().deserialize().ok()
    }

    fn take<T: TryFrom<OwnedVariant>>(from: &mut Values, key: &str) -> Option<T> {
        T::try_from(from.remove(key)?).ok()
    }

    /// Uns dizem com sinal, e outros, sem.
    fn number(from: &mut Values, key: &str) -> Duration {
        let Some(value) = from.remove(key) else { return Duration::ZERO };
        let value = u64::try_from(&value).ok().or_else(|| {
            let signed = i64::try_from(&value).ok()?;
            u64::try_from(signed).ok()
        });
        Duration::from_micros(value.unwrap_or(0))
    }

    /// A faixa, e onde está a capa.
    fn read() -> Option<(Track, String)> {
        let mut all = zbus::block_on(ask())?;
        if take::<String>(&mut all, "PlaybackStatus")? != "Playing" {
            return None;
        }
        let at = number(&mut all, "Position");
        let mut about: Values = take(&mut all, "Metadata")?;
        let title: String = take(&mut about, "xesam:title").filter(|it: &String| !it.is_empty())?;
        let artists: Vec<String> = take(&mut about, "xesam:artist").unwrap_or_default();
        let length = number(&mut about, "mpris:length");
        let at = if length.is_zero() { at } else { at.min(length) };
        let album = take(&mut about, "xesam:album").unwrap_or_default();
        let cover = take(&mut about, "mpris:artUrl").unwrap_or_default();
        Some((Track { title, artist: artists.join(", "), album, at, length }, cover))
    }

    pub fn track() -> Option<Track> {
        read().map(|(track, _)| track)
    }

    /// Só a que já está neste computador. Buscar uma na internet contaria o meu IP a mais alguém.
    pub fn cover(of: &Track) -> Option<Vec<u8>> {
        let (track, place) = read()?;
        let place = place.strip_prefix("file://").filter(|_| track.is_same(of))?;
        let size = std::fs::metadata(place).ok()?.len();
        (size <= MOST_COVER as u64).then(|| std::fs::read(place).ok()).flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_spotify_counts() {
        for id in ["Spotify.exe", "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "spotify"] {
            assert!(is_spotify(id), "{id}");
        }
        for id in ["chrome.exe", "308046B0AF4A39CB", "firefox.instance_1_23", "MSEdge", "vlc", ""] {
            assert!(!is_spotify(id), "{id}");
        }
    }

    #[cfg(target_os = "linux")]
    struct Spotify(&'static str);

    #[cfg(target_os = "linux")]
    #[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
    impl Spotify {
        #[zbus(property)]
        fn playback_status(&self) -> String {
            self.0.to_owned()
        }

        #[zbus(property)]
        fn position(&self) -> i64 {
            61_000_000
        }

        #[zbus(property)]
        fn metadata(&self) -> std::collections::HashMap<String, zbus::OwnedVariant> {
            let own = |value: zbus::Variant<'_>| value.try_to_owned().unwrap();
            [
                ("xesam:title", own("Uma faixa".into())),
                ("xesam:artist", own(vec!["Ana", "Leo"].into())),
                ("xesam:album", own("Um disco".into())),
                ("mpris:length", own(180_000_000_u64.into())),
                ("mpris:artUrl", own("https://exemplo.com/capa".into())),
            ]
            .map(|(key, value)| (key.to_owned(), value))
            .into()
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "precisa de um ambiente só dele: dbus-run-session"]
    fn a_player_on_linux_is_heard_only_while_it_plays() {
        assert_eq!(track(), None, "sem ele aberto");
        let open = |status, name: &'static str| {
            zbus::block_on(async {
                zbus::connection::Builder::session()
                    .name(name)
                    .serve_at("/org/mpris/MediaPlayer2", Spotify(status))
                    .build()
                    .await
            })
            .unwrap()
        };
        let other = open("Playing", "org.mpris.MediaPlayer2.firefox");
        assert_eq!(track(), None, "outro programa não conta");
        let paused = open("Paused", "org.mpris.MediaPlayer2.spotify");
        assert_eq!(track(), None, "parado");
        drop((other, paused));
        std::thread::sleep(Duration::from_millis(300));
        let _playing = open("Playing", "org.mpris.MediaPlayer2.spotify");
        let track = track().unwrap();
        assert_eq!((&*track.title, &*track.artist), ("Uma faixa", "Ana, Leo"));
        assert_eq!(track.album, "Um disco");
        assert_eq!((track.at.as_secs(), track.length.as_secs()), (61, 180));
        assert_eq!(cover(&track), None, "uma capa da internet não é buscada");
    }

    /// Com uma música tocando. Não mostra qual é.
    #[test]
    #[ignore = "olha o que toca neste computador"]
    fn what_plays_now_is_read() {
        let Some(track) = track() else { return println!("nada toca no Spotify") };
        let cover = cover(&track).map(|it| it.len());
        let has = |text: &str| !text.is_empty();
        println!(
            "título {}, artista {}, álbum {}, {:?} de {:?}, capa {cover:?}",
            has(&track.title),
            has(&track.artist),
            has(&track.album),
            track.at,
            track.length
        );
        std::thread::sleep(Duration::from_secs(2));
        let later = super::track().expect("parou de tocar");
        if later.is_same(&track) {
            let moved = later.at.saturating_sub(track.at);
            assert!((1000..3200).contains(&moved.as_millis()), "{moved:?}");
        }
    }
}
