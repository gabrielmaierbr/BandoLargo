//! Mensagens de voz: gravar, guardar e tocar.
//!
//! O arquivo é um Ogg com Opus, que qualquer programa de áudio abre. Os que chegam de fora são
//! separados em pacotes aqui, sem código inseguro, e cada pacote se abre no processo isolado.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use crate::block::{Block, SAMPLE_RATE};
use crate::clip::{Clip, ClipFeed};
use crate::codec::{VoiceDecoder, VoiceEncoder};
use crate::engine::{BITRATE, Engine, FRAME};
use crate::level::Level;

/// O que passa disto não é gravado.
pub const LONGEST: Duration = Duration::from_secs(300);
/// Menos que isto foi um clique sem querer.
const LEAST: Duration = Duration::from_millis(500);
/// Pacotes em uma página: meio segundo.
const IN_PAGE: usize = 50;
/// O que o Opus gasta para começar, em amostras.
const SKIP: u16 = 312;
const RATE: u64 = SAMPLE_RATE as u64;
/// Pacotes abertos antes do ponto escolhido, para o som não começar torto.
const WARM: usize = 6;
const NOWHERE: u32 = u32::MAX;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// O microfone gravando. Descartar joga fora.
pub struct Recorder {
    engine: Engine,
    packets: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl std::fmt::Debug for Recorder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Recorder").field("length", &self.length()).finish_non_exhaustive()
    }
}

fn length_of(packets: usize) -> Duration {
    Duration::from_millis(packets as u64 * 1000 * FRAME as u64 / RATE)
}

impl Recorder {
    /// `ready` recebe o motor antes de a gravação começar, para os ajustes da pessoa valerem.
    ///
    /// # Errors
    /// Quando o codificador de voz não abre.
    pub fn start(input: Option<String>, ready: impl FnOnce(&Engine)) -> Result<Self> {
        let engine = Engine::start(input, None)?;
        engine.set_hearing(false);
        ready(&engine);
        let packets = Arc::new(Mutex::new(Vec::new()));
        let kept = packets.clone();
        engine.send_to(move |_, packet| {
            let mut kept = lock(&kept);
            if length_of(kept.len()) < LONGEST {
                kept.push(packet.to_vec());
            }
        });
        engine.set_sending(true);
        Ok(Self { engine, packets })
    }

    pub fn length(&self) -> Duration {
        length_of(lock(&self.packets).len())
    }

    pub fn is_full(&self) -> bool {
        self.length() >= LONGEST
    }

    pub fn has_microphone(&self) -> bool {
        self.engine.has_microphone()
    }

    pub fn level(&self) -> Level {
        self.engine.mic_level()
    }

    /// O arquivo pronto. `None` se quase não houve o que gravar.
    pub fn finish(self) -> Option<Vec<u8>> {
        self.engine.set_sending(false);
        let packets = std::mem::take(&mut *lock(&self.packets));
        (length_of(packets.len()) >= LEAST).then(|| write(&packets, FRAME))
    }
}

/// A conta de conferência do Ogg.
fn sum(data: &[u8]) -> u32 {
    data.iter().fold(0_u32, |sum, byte| {
        (0..8).fold(sum ^ (u32::from(*byte) << 24), |sum, _| {
            if sum & 0x8000_0000 == 0 { sum << 1 } else { (sum << 1) ^ 0x04c1_1db7 }
        })
    })
}

/// Um canal, com pacotes de `step` amostras.
#[allow(clippy::cast_possible_truncation)]
fn write(packets: &[Vec<u8>], step: usize) -> Vec<u8> {
    let mut all = Vec::new();
    let mut number = 0_u32;
    let mut page = |kind: u8, samples: u64, packets: &[&[u8]]| {
        let start = all.len();
        all.extend(b"OggS\0");
        all.push(kind);
        all.extend(samples.to_le_bytes());
        all.extend(b"Band");
        all.extend(number.to_le_bytes());
        all.extend([0; 4]);
        let mut sizes = Vec::new();
        for packet in packets {
            sizes.extend(std::iter::repeat_n(255_u8, packet.len() / 255));
            sizes.push((packet.len() % 255) as u8);
        }
        all.push(sizes.len() as u8);
        all.extend(sizes);
        packets.iter().for_each(|packet| all.extend(*packet));
        let check = sum(&all[start..]);
        all[start + 22..start + 26].copy_from_slice(&check.to_le_bytes());
        number += 1;
    };
    let mut head = b"OpusHead\x01\x01".to_vec();
    head.extend(SKIP.to_le_bytes());
    head.extend(SAMPLE_RATE.to_le_bytes());
    head.extend([0; 3]);
    page(2, 0, &[&head]);
    let mut tags = b"OpusTags".to_vec();
    tags.extend(10_u32.to_le_bytes());
    tags.extend(b"BandoLargo");
    tags.extend([0; 4]);
    page(0, 0, &[&tags]);
    let mut done = 0;
    for pieces in packets.chunks(IN_PAGE) {
        done += pieces.len();
        let last = if done == packets.len() { 4 } else { 0 };
        let pieces: Vec<_> = pieces.iter().map(Vec::as_slice).collect();
        page(last, (done * step) as u64, &pieces);
    }
    all
}

/// O arquivo de um som que já se tem, em um canal e 48 kHz.
pub fn pack(samples: &[f32]) -> Option<Vec<u8>> {
    let mut encoder = VoiceEncoder::new(BITRATE).ok()?;
    let packets = samples.chunks(FRAME).map(|piece| {
        let mut block = Block::empty();
        block.samples[..piece.len()].copy_from_slice(piece);
        block.len = FRAME;
        encoder.encode(&block).ok().map(<[u8]>::to_vec)
    });
    Some(write(&packets.collect::<Option<Vec<_>>>()?, FRAME))
}

/// Quantas amostras por canal há em um pacote, sem abri-lo.
fn samples_in(packet: &[u8]) -> Option<usize> {
    let first = *packet.first()?;
    let kind = usize::from(first >> 3);
    // Em 48 kHz, 120 amostras são 2,5 ms.
    let each = match kind {
        0..12 => [480, 960, 1920, 2880][kind % 4],
        12..16 => [480, 960][kind % 2],
        _ => 120 << (kind % 4),
    };
    let count = match first & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => usize::from(packet.get(1)? & 0x3f),
    };
    Some(each * count).filter(|all| (1..=5760).contains(all))
}

/// Uma mensagem de voz pronta para tocar.
pub struct Sound {
    packets: Vec<Vec<u8>>,
    /// Em que amostra cada pacote começa, e onde o último acaba.
    starts: Vec<u64>,
    channels: usize,
}

impl Sound {
    /// `None` se não for um Ogg com Opus, ou se tiver pacotes maiores do que se sabe abrir.
    pub fn read(mut data: &[u8]) -> Option<Self> {
        let mut packets = Vec::new();
        let mut open = Vec::new();
        while let Some(rest) = data.strip_prefix(b"OggS") {
            let (head, rest) = rest.split_at_checked(23)?;
            let (sizes, rest) = rest.split_at_checked(usize::from(head[22]))?;
            let mut rest = rest;
            for size in sizes {
                // Um arquivo cortado toca até onde veio.
                let Some((piece, after)) = rest.split_at_checked(usize::from(*size)) else {
                    rest = &[];
                    break;
                };
                open.extend_from_slice(piece);
                rest = after;
                if *size < 255 {
                    packets.push(std::mem::take(&mut open));
                }
            }
            data = rest;
        }
        let mut packets = packets.into_iter();
        let head = packets.next()?;
        let channels = usize::from(*head.strip_prefix(b"OpusHead")?.get(1)?);
        packets.next().filter(|tags| tags.starts_with(b"OpusTags"))?;
        let packets: Vec<_> = packets.filter(|packet| !packet.is_empty()).collect();
        let mut starts = vec![0_u64];
        for packet in &packets {
            let samples = samples_in(packet)?;
            if samples * channels > crate::block::MAX_SAMPLES {
                return None;
            }
            starts.push(starts.last()? + samples as u64);
        }
        let is_known = (1..=2).contains(&channels) && !packets.is_empty();
        is_known.then_some(Self { packets, starts, channels })
    }

    fn whole(&self) -> u64 {
        self.starts.last().copied().unwrap_or(0)
    }

    pub fn length(&self) -> Duration {
        Duration::from_millis(self.whole() * 1000 / RATE)
    }
}

#[derive(Default)]
struct Shared {
    /// Em amostras.
    position: AtomicU64,
    paused: AtomicBool,
    ended: AtomicBool,
    closed: AtomicBool,
    /// O pacote a que ir, ou [`NOWHERE`].
    seek: AtomicU32,
}

/// Uma mensagem de voz tocando. Descartar a fecha.
pub struct Player {
    shared: Arc<Shared>,
    length: Duration,
    packets: u32,
    clip: Clip,
}

/// Como está uma mensagem de voz.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress {
    pub length: Duration,
    pub position: Duration,
    pub paused: bool,
    pub ended: bool,
}

impl Player {
    /// `volume` vai de 0 a 100.
    pub fn open(sound: Sound, output: Option<String>, volume: u8) -> Self {
        let (clip, feed) = Clip::open(output, volume);
        let shared = Arc::new(Shared::default());
        shared.seek.store(NOWHERE, Ordering::Relaxed);
        let length = sound.length();
        let packets = u32::try_from(sound.packets.len()).unwrap_or(NOWHERE - 1);
        let status = shared.clone();
        thread::spawn(move || play(&sound, feed, &status));
        Self { shared, length, packets, clip }
    }

    pub fn progress(&self) -> Progress {
        let position = self.shared.position.load(Ordering::Relaxed);
        Progress {
            length: self.length,
            position: Duration::from_millis(position * 1000 / RATE),
            paused: self.shared.paused.load(Ordering::Relaxed),
            ended: self.shared.ended.load(Ordering::Relaxed),
        }
    }

    /// Toca de novo, se já acabou.
    pub fn toggle(&self) {
        if self.shared.ended.load(Ordering::Relaxed) {
            self.go_to(0.0);
            self.shared.paused.store(false, Ordering::Relaxed);
            return;
        }
        self.shared.paused.fetch_xor(true, Ordering::Relaxed);
    }

    /// `part` vai de 0 a 1.
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn go_to(&self, part: f32) {
        let packet = (self.packets as f32 * part.clamp(0.0, 1.0)) as u32;
        self.shared.seek.store(packet.min(self.packets - 1), Ordering::Relaxed);
    }

    pub const fn clip(&self) -> &Clip {
        &self.clip
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::Relaxed);
    }
}

fn play(sound: &Sound, mut feed: ClipFeed, shared: &Shared) {
    let Ok(mut decoder) = VoiceDecoder::new(sound.channels) else {
        shared.ended.store(true, Ordering::Relaxed);
        return;
    };
    let whole = feed.free();
    let mut at = 0;
    let mut pairs = Vec::new();
    while !shared.closed.load(Ordering::Relaxed) {
        let seek = shared.seek.swap(NOWHERE, Ordering::Relaxed);
        if seek != NOWHERE {
            feed.clear();
            shared.ended.store(false, Ordering::Relaxed);
            at = seek as usize;
            for packet in &sound.packets[at.saturating_sub(WARM)..at] {
                let _ = decoder.decode(packet, 0);
            }
        }
        feed.hold(shared.paused.load(Ordering::Relaxed));
        let waiting = ((whole - feed.free()) / 2) as u64;
        shared.position.store(sound.starts[at].saturating_sub(waiting), Ordering::Relaxed);
        if at < sound.packets.len() && feed.free() >= 2 * crate::block::MAX_SAMPLES {
            pairs.clear();
            // Um pacote estragado vira silêncio, e o resto toca.
            if let Ok(block) = decoder.decode(&sound.packets[at], 0) {
                if sound.channels == 2 {
                    pairs.extend_from_slice(block.samples());
                } else {
                    pairs.extend(block.samples().iter().flat_map(|it| [*it; 2]));
                }
            }
            feed.push(&pairs);
            at += 1;
            continue;
        }
        if at == sound.packets.len() && waiting == 0 {
            shared.ended.store(true, Ordering::Relaxed);
            shared.paused.store(true, Ordering::Relaxed);
        }
        thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Um tom, em pacotes de 10 ms.
    #[allow(clippy::cast_precision_loss)]
    fn tone(count: usize) -> Vec<u8> {
        let turn = 440.0 * std::f32::consts::TAU / SAMPLE_RATE as f32;
        let samples: Vec<_> = (0..count * FRAME).map(|at| (at as f32 * turn).sin() * 0.4).collect();
        pack(&samples).unwrap()
    }

    #[test]
    fn what_is_written_reads_back_here_and_in_other_programs() {
        assert_eq!(sum(b""), 0);
        let file = tone(320);
        let sound = Sound::read(&file).unwrap();
        let packets = sound.packets.clone();
        assert_eq!(packets.len(), 320);
        assert_eq!((sound.length(), sound.channels), (Duration::from_millis(3200), 1));
        // Cortado no meio, toca o que veio.
        let half = Sound::read(&file[..file.len() / 2]).unwrap();
        assert!((100..320).contains(&half.packets.len()));
        // Outro leitor de Ogg o entende, com a conta de cada página.
        use symphonia::core::formats::FormatReader;
        let source = std::io::Cursor::new(file.clone());
        let stream =
            symphonia::core::io::MediaSourceStream::new(Box::new(source), Default::default());
        let mut other =
            symphonia::default::formats::OggReader::try_new(stream, &Default::default()).unwrap();
        let mut count = 0;
        while let Ok(packet) = other.next_packet() {
            assert_eq!(*packet.data, *packets[count]);
            count += 1;
        }
        assert_eq!(count, packets.len());
        for nonsense in [&b""[..], b"OggS", b"RIFF....WAVE", &file[..60]] {
            assert!(Sound::read(nonsense).is_none());
        }
    }

    #[test]
    fn it_plays_seeks_and_ends() {
        let file = tone(200);
        let player = Player::open(Sound::read(&file).unwrap(), None, 0);
        let wait = |what: &str, is_so: &dyn Fn(Progress) -> bool| {
            let start = std::time::Instant::now();
            while !is_so(player.progress()) {
                assert!(
                    start.elapsed() < Duration::from_secs(5),
                    "{what}: {:?}",
                    player.progress()
                );
                thread::sleep(Duration::from_millis(5));
            }
        };
        assert_eq!(player.progress().length, Duration::from_secs(2));
        // Sem saída de som, não há o que ouvir passar.
        if crate::platform::devices(crate::platform::Flow::Output).unwrap_or_default().is_empty() {
            return;
        }
        wait("começar", &|it| it.position > Duration::from_millis(200));
        player.toggle();
        thread::sleep(Duration::from_millis(100));
        let held = player.progress();
        thread::sleep(Duration::from_millis(100));
        assert!(held.paused && player.progress().position == held.position);
        player.go_to(0.8);
        wait("ir adiante", &|it| it.position >= Duration::from_millis(1590));
        player.toggle();
        wait("acabar", &|it| it.ended && it.paused);
        player.toggle();
        wait("de novo", &|it| !it.ended && it.position < Duration::from_millis(500));
    }

    /// Pega o microfone por um segundo, e não grava nada em disco.
    #[test]
    #[ignore = "usa o microfone"]
    fn the_microphone_is_recorded() {
        let recorder = Recorder::start(None, |_| {}).unwrap();
        let start = std::time::Instant::now();
        while recorder.length() < Duration::from_millis(800) {
            let (open, waited) = (recorder.has_microphone(), start.elapsed());
            assert!(waited < Duration::from_secs(12), "aberto: {open}, {:?}", recorder.length());
            thread::sleep(Duration::from_millis(20));
        }
        println!("gravando depois de {:?}", start.elapsed());
        let length = recorder.length();
        let sound = Sound::read(&recorder.finish().unwrap()).unwrap();
        assert!(sound.length() >= length);
        assert!(Recorder::start(None, |_| {}).unwrap().finish().is_none());
    }
}
