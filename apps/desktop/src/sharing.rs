//! A minha tela, enquanto é compartilhada.
//!
//! Só captura e codifica quando alguém assiste. Codifica uma vez, para todos, em um formato que
//! todos consigam ver.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;
use std::time::{Duration, Instant};

use bandolargo_audio::ScreenSound;
use bandolargo_network::{Codec, Feed, Person, Room, Snapshot, Stream};
use bandolargo_storage::VideoFormat;
use bandolargo_video::{
    Broadcast, Device, Publisher, Quality, Region, Screen, Source, Stats, measure, region_size,
};
use iced::widget::image::Handle;

use crate::camera::budgets;
use crate::fit::Fit;

/// Intervalo para conferir se a janela mudou de tamanho.
const MEASURE_EVERY: Duration = Duration::from_secs(1);
/// Voz e som da tela para cada pessoa, em bits por segundo.
const SOUND_SHARE: u32 = 200_000;
/// Mudanças menores que isto na taxa não valem incomodar o codificador, em porcentagem.
const NOTICEABLE: u32 = 5;

/// Som que vai junto com a tela.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sound {
    Nothing,
    Programs(Vec<u32>),
    Computer,
}

/// O que a pessoa escolheu compartilhar.
#[derive(Debug, Clone)]
pub struct Choice {
    pub source: Source,
    pub region: Option<Region>,
    pub quality: Quality,
    pub format: VideoFormat,
    pub device: Device,
    pub sound: Sound,
    /// Limite de envio, em bits por segundo.
    pub upload: u32,
    /// A taxa desejada para cada pessoa, em bits por segundo.
    pub bitrate: u32,
    /// Imagem parada, para a própria pessoa reconhecer.
    pub picture: Option<Handle>,
}

impl Choice {
    fn size(&self) -> (u32, u32) {
        region_size(self.region, self.source.size)
    }

    /// Quantas pessoas cabem no limite de envio.
    pub fn capacity(&self) -> u32 {
        capacity(self.upload, self.bitrate)
    }
}

const fn capacity(upload: u32, bitrate: u32) -> u32 {
    upload / (bitrate + SOUND_SHARE)
}

/// Quanto a captura continua depois que a última pessoa para de assistir.
const LINGER: Duration = Duration::from_secs(15);

/// O que deu errado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trouble {
    /// A janela fechou ou o monitor foi desligado.
    Gone,
    Failed(String),
    /// A imagem continua, sem o som.
    Silent(String),
}

enum Playing {
    Off,
    /// Abrir o som pode demorar. A tela não espera.
    Opening(Receiver<Result<ScreenSound, String>>),
    On(ScreenSound),
    /// Falhou. Não tenta de novo sozinho.
    Broken,
}

pub struct Sharing {
    pub choice: Choice,
    publisher: Option<(Publisher, Vec<Codec>)>,
    playing: Playing,
    pub muted: bool,
    /// O que os outros já sabem, e a taxa desejada.
    announced: Option<(Stream, u32)>,
    /// Última taxa pedida ao codificador.
    bitrate: u32,
    /// Quanto a qualidade foi reduzida para a conexão acompanhar.
    fit: Fit,
    measured: (Instant, (u32, u32)),
    /// O que está saindo, para a própria pessoa ver.
    pub mirror: Arc<Screen>,
    keyframes: Keyframes,
    /// Desde quando ninguém assiste.
    alone: Option<Instant>,
}

/// Quem perdeu algo pede uma imagem completa várias vezes, até ela chegar. Ela é grande e demora a
/// passar: mandar outra antes disso só encheria mais a conexão. O pedido que chega cedo espera a
/// vez, porque pode ser de outra pessoa, que acabou de entrar.
#[derive(Debug, Default)]
pub struct Keyframes {
    last: Option<Instant>,
    is_wanted: bool,
}

impl Keyframes {
    const EVERY: Duration = Duration::from_secs(1);

    pub const fn ask(&mut self) {
        self.is_wanted = true;
    }

    /// Se há um pedido, e já passou tempo bastante desde a última.
    pub fn is_due(&mut self, now: Instant) -> bool {
        let is_early = self.last.is_some_and(|last| now.duration_since(last) < Self::EVERY);
        if is_early || !self.is_wanted {
            return false;
        }
        (self.last, self.is_wanted) = (Some(now), false);
        true
    }
}

impl Sharing {
    pub fn new(choice: Choice) -> Self {
        let measured = (Instant::now(), choice.source.size);
        Self {
            choice,
            publisher: None,
            playing: Playing::Off,
            muted: false,
            announced: None,
            bitrate: 0,
            fit: Fit::default(),
            measured,
            mirror: Arc::default(),
            keyframes: Keyframes::default(),
            // Antes da primeira pessoa, não há o que manter.
            alone: Instant::now().checked_sub(LINGER),
        }
    }

    /// A mesma transmissão, para uma chamada nova: os outros ainda não sabem dela, e nada do que saía
    /// para a anterior continua.
    pub fn moved(self) -> Self {
        let new = Self::new(self.choice);
        Self { muted: self.muted, mirror: self.mirror, ..new }
    }

    /// Continua com outra escolha. Só recomeça o que mudou, e a prévia segue com a última imagem até a
    /// próxima chegar.
    pub fn change(&mut self, choice: Choice) {
        let old = std::mem::replace(&mut self.choice, choice);
        let new = &self.choice;
        if old.sound != new.sound {
            self.playing = Playing::Off;
        }
        let looks = |it: &Choice| (it.source.id, it.source.size, it.region, it.quality);
        let is_same = looks(&old) == looks(new);
        if !is_same {
            self.fit = Fit::default();
            self.measured = (Instant::now(), new.source.size);
        }
        if !is_same || (&old.format, &old.device) != (&new.format, &new.device) {
            self.publisher = None;
        }
    }

    /// O que os outros sabem dela.
    pub fn stream(&self) -> Option<Stream> {
        self.announced.map(|(stream, _)| stream)
    }

    /// O que está saindo de verdade, e se foi reduzido por causa da conexão.
    pub fn actual(&self) -> Option<(Stream, bool)> {
        let quality = self.quality();
        let size = quality.output(self.choice.size());
        Some((Stream { size, fps: quality.fps, ..self.stream()? }, self.fit.is_reduced()))
    }

    fn quality(&self) -> Quality {
        self.fit.quality(self.choice.quality, self.choice.size())
    }

    pub fn has_sound(&self) -> bool {
        self.choice.sound != Sound::Nothing && !matches!(self.playing, Playing::Broken)
    }

    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
        if let Playing::On(sound) = &self.playing {
            sound.set_muted(muted);
        }
    }

    pub fn stats(&self) -> Option<Stats> {
        self.publisher.as_ref().map(|(publisher, _)| publisher.stats())
    }

    pub fn request_keyframe(&mut self) {
        self.keyframes.ask();
        self.send_keyframe();
    }

    fn send_keyframe(&mut self) {
        if let Some((publisher, _)) = &self.publisher
            && self.keyframes.is_due(Instant::now())
        {
            publisher.request_keyframe();
        }
    }

    /// Acompanha quem assiste, a banda e a janela. `camera` é o que ela já usa do envio. Chamar várias vezes por segundo.
    pub fn tick(&mut self, snapshot: &Snapshot, room: &Room, camera: u32) -> Option<Trouble> {
        let watching: Vec<_> = snapshot.people.iter().filter(|it| it.watches_me.screen).collect();
        if let Some(end) = self.publisher.as_ref().and_then(|(publisher, _)| publisher.ended()) {
            return Some(end.map_or(Trouble::Gone, Trouble::Failed));
        }
        self.follow_size();
        self.send_keyframe();
        let codecs = common(self.choice.format, &watching);
        let used = self.stats().and_then(|stats| stats.codec).unwrap_or(codecs[0]);
        let target = self.choice.bitrate;
        self.announce(room, target);
        if !watching.is_empty() {
            self.alone = None;
        } else if self.alone.get_or_insert_with(Instant::now).elapsed() < LINGER {
            // Quem caiu ou trocou de versão volta logo, e encontra a imagem pronta.
            return None;
        } else {
            // Ninguém assistindo: nada é captado, codificado nem enviado.
            self.publisher = None;
            if !matches!(self.playing, Playing::Broken) {
                self.playing = Playing::Off;
            }
            return None;
        }
        let upload = budgets(self.choice.upload, true, camera).screen;
        let available = share(target, upload, watching.len(), snapshot.video_limit.screen);
        let before = self.quality();
        // Ainda medindo a conexão, não há o que concluir.
        if self.publisher.is_some() {
            let (chosen, size) = (self.choice.quality, self.choice.size());
            let now = Instant::now();
            let ideal = chosen.bitrate(size, used);
            let room = in_proportion(available, target, ideal);
            self.fit.follow(chosen, size, used, (room, watching.len()), now);
        }
        let quality = self.quality();
        if quality != before {
            self.publisher = None;
        }
        // Vale o número da pessoa, a menos que a conexão tenha obrigado a reduzir.
        let most = quality.bitrate(self.choice.size(), used);
        let bitrate = if self.fit.is_reduced() { available.min(most) } else { available };
        match &self.publisher {
            Some((publisher, current)) if *current == codecs => {
                if is_noticeable(self.bitrate, bitrate) {
                    publisher.set_bitrate(bitrate);
                    self.bitrate = bitrate;
                }
            }
            _ => self.publish(codecs, bitrate, room),
        }
        self.play(room)
    }

    fn publish(&mut self, codecs: Vec<Codec>, bitrate: u32, room: &Room) {
        // O anterior termina antes: algumas placas limitam os codificadores abertos.
        self.publisher = None;
        self.bitrate = bitrate;
        let wanted = Broadcast {
            source: self.choice.source.clone(),
            region: self.choice.region,
            quality: self.quality(),
            codecs: codecs.clone(),
            bitrate,
            device: self.choice.device.clone(),
            mirror: Some(self.mirror.clone()),
        };
        let media = room.media();
        let publisher = Publisher::start(wanted, move |encoded| {
            media.picture(Feed::Screen, encoded.captured_at, encoded.codec, encoded.data);
        });
        self.publisher = Some((publisher, codecs));
    }

    /// A janela mudou de tamanho: recomeça no tamanho novo, depois que ela parar de mudar.
    fn follow_size(&mut self) {
        let (at, before) = self.measured;
        if at.elapsed() < MEASURE_EVERY {
            return;
        }
        let Some(now) = measure(self.choice.source.id) else { return };
        self.measured = (Instant::now(), now);
        if now == before && now != self.choice.source.size {
            let quality = self.quality();
            let output = |size| quality.output(region_size(self.choice.region, size));
            let changed = output(now) != output(self.choice.source.size);
            self.choice.source.size = now;
            if changed {
                self.publisher = None;
            }
        }
    }

    fn announce(&mut self, room: &Room, target: u32) {
        let stream = Stream {
            size: self.choice.quality.output(self.choice.size()),
            fps: self.choice.quality.fps,
            has_sound: self.has_sound(),
        };
        if self.announced != Some((stream, target)) {
            self.announced = Some((stream, target));
            room.share(Feed::Screen, Some(stream), target);
        }
    }

    fn play(&mut self, room: &Room) -> Option<Trouble> {
        let trouble = match &self.playing {
            Playing::Off if self.has_sound() => {
                self.playing = Playing::Opening(open(self.choice.sound.clone(), room));
                return None;
            }
            Playing::Opening(answer) => match answer.try_recv() {
                Ok(Ok(sound)) => {
                    sound.set_muted(self.muted);
                    self.playing = Playing::On(sound);
                    return None;
                }
                Ok(Err(reason)) => reason,
                Err(TryRecvError::Empty) => return None,
                Err(TryRecvError::Disconnected) => "o som parou".to_owned(),
            },
            Playing::On(sound) if sound.has_failed() => "o som parou".to_owned(),
            _ => return None,
        };
        self.playing = Playing::Broken;
        Some(Trouble::Silent(trouble))
    }
}

fn open(sound: Sound, room: &Room) -> Receiver<Result<ScreenSound, String>> {
    let (answer, received) = channel();
    let media = room.media();
    thread::spawn(move || {
        let send = move |at, packet: &[u8]| media.sound(at, packet);
        let opened = match sound {
            Sound::Programs(processes) => ScreenSound::programs(&processes, send),
            Sound::Computer | Sound::Nothing => ScreenSound::computer(send),
        };
        let _ = answer.send(opened.map_err(|error| error.to_string()));
    });
    received
}

/// Quem escolhe uma taxa baixa quer a resolução assim mesmo. Só a falta de conexão a reduz.
fn in_proportion(available: u32, target: u32, ideal: u32) -> u32 {
    if target >= ideal {
        return available;
    }
    let scaled = u64::from(available) * u64::from(ideal) / u64::from(target.max(1));
    u32::try_from(scaled).unwrap_or(u32::MAX)
}

pub const fn is_noticeable(before: u32, now: u32) -> bool {
    before.abs_diff(now) > before / 100 * NOTICEABLE
}

/// Formatos que todos os que assistem conseguem ver, do preferido ao reserva. Nunca vazio.
pub fn common(format: VideoFormat, watching: &[&Person]) -> Vec<Codec> {
    let mut codecs = match format {
        VideoFormat::Automatic => vec![Codec::Av1, Codec::H264],
        // Se a placa ou alguém não aceitar o escolhido, o outro serve.
        VideoFormat::Av1 => vec![Codec::Av1, Codec::H264],
        VideoFormat::H264 => vec![Codec::H264],
    };
    codecs.retain(|codec| watching.iter().all(|person| person.plays.contains(codec)));
    if codecs.is_empty() { vec![Codec::H264] } else { codecs }
}

/// Taxa para cada pessoa: a desejada, se couber no limite de envio e na conexão mais lenta.
pub fn share(target: u32, upload: u32, watching: usize, slowest: Option<u32>) -> u32 {
    let people = u32::try_from(watching).unwrap_or(1).max(1);
    let room = (upload / people).saturating_sub(SOUND_SHARE);
    target.min(room).min(slowest.unwrap_or(target)).max(300_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_requests_bring_one_picture_and_none_is_forgotten() {
        let (mut keyframes, start) = (Keyframes::default(), Instant::now());
        let mut at = |asks: bool, millis| {
            if asks {
                keyframes.ask();
            }
            keyframes.is_due(start + Duration::from_millis(millis))
        };
        assert!(!at(false, 0) && at(true, 0));
        // Chegou cedo: espera a vez, sem precisar de outro pedido.
        assert!(!at(true, 300) && !at(true, 600) && !at(false, 900));
        assert!(at(false, 1000) && !at(false, 2500) && at(true, 2600));
    }

    #[test]
    fn a_low_fixed_rate_is_not_a_bad_connection() {
        // Pediu 3 onde o ideal é 8: com os 3 chegando, nada falta. Com metade, falta metade.
        assert_eq!(in_proportion(3_000_000, 3_000_000, 8_000_000), 8_000_000);
        assert_eq!(in_proportion(1_500_000, 3_000_000, 8_000_000), 4_000_000);
        assert_eq!(in_proportion(10_000_000, 20_000_000, 8_000_000), 10_000_000);
    }

    #[test]
    fn upload_is_split_and_slowest_connection_rules() {
        assert_eq!(share(8_000_000, 40_000_000, 1, None), 8_000_000);
        assert_eq!(share(8_000_000, 40_000_000, 8, None), 4_800_000);
        assert_eq!(share(8_000_000, 40_000_000, 2, Some(3_000_000)), 3_000_000);
        assert_eq!(share(8_000_000, 5_000_000, 9, None), 355_555);
        assert_eq!(share(8_000_000, 1_000_000, 9, None), 300_000);
        assert_eq!(capacity(40_000_000, 5_000_000), 7);
        assert_eq!(capacity(5_000_000, 8_000_000), 0);
    }
}
