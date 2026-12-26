//! Liga microfone e fone às vozes da sala.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use rtrb::{Consumer, Producer, RingBuffer};

use crate::Result;
use crate::block::{Block, Framer};
use crate::cleaner::{Cleaner, Switches};
use crate::codec::{VoiceDecoder, VoiceEncoder};
use crate::gate::{Gate, Threshold};
use crate::keeper::Keeper;
use crate::level::Level;
use crate::memory::{Memory, SIDES, Sides};
use crate::microphone::{Leveler, Settings};
use crate::note::Sound;
use crate::platform::{self, Flow};
use crate::player::{Counters, Mixer, Player, Volume};
use crate::speaker::Speaker;

pub(crate) const BITRATE: i32 = 64_000;
/// 10 ms em 48 kHz.
pub(crate) const FRAME: usize = 480;
/// Folga contra a variação da rede, em quadros de 10 ms.
const MARGIN: usize = 2;
/// O som da tela acompanha o vídeo, que chega um pouco depois da voz.
const SCREEN_MARGIN: usize = 3;

/// Recebe a voz codificada e quando ela foi captada.
type Send = Box<dyn Fn(u64, &[u8]) + std::marker::Send>;

#[derive(Default)]
struct Shared {
    /// Só um aparelho aberto usa cada trava. A espera existe apenas na troca de aparelho.
    mixer: Mutex<Mixer>,
    destination: Mutex<Option<Send>>,
    sending: AtomicBool,
    hearing: AtomicBool,
    closed: AtomicBool,
    mic_level: Level,
    /// O mesmo antes do limite, para a pessoa escolher onde ele fica.
    heard: Level,
    threshold: Threshold,
    microphone: Settings,
    /// Ganho automático do que se ouve, igual para todas as vozes.
    even: Arc<AtomicBool>,
    cleaning: Switches,
    counters: Arc<Counters>,
    /// O que sobra da minha voz com o áudio total reduzido.
    kept: Volume,
    /// Os últimos segundos, enquanto se quer lembrar deles.
    memory: Mutex<Memory>,
    remembers: AtomicBool,
}

/// Medidas da voz recebida.
#[derive(Debug, Clone, Copy, Default)]
pub struct Stats {
    /// Da captação, no outro computador, até o fone.
    pub latency: Duration,
    pub underruns: u32,
    pub dropped: u32,
}

/// Microfone e fone abertos. Fecha ao ser descartado.
pub struct Engine {
    shared: Arc<Shared>,
    input: Keeper,
    output: Keeper,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Engine {
    /// Abre os aparelhos pedidos, ou os padrões do sistema. Nada é enviado até
    /// [`Engine::send_to`].
    ///
    /// # Errors
    /// Quando o codificador de voz não abre.
    pub fn start(input: Option<String>, output: Option<String>) -> Result<Self> {
        let shared = Arc::new(Shared::default());
        shared.hearing.store(true, Ordering::Relaxed);
        let (captured, to_encode) = RingBuffer::<Block>::new(32);
        let (played, to_compare) = RingBuffer::<Block>::new(64);
        let (heard, to_remember) = RingBuffer::<Block>::new(64);
        let cleaner = Cleaner::new(shared.cleaning.clone(), to_compare);
        encode(VoiceEncoder::new(BITRATE)?, (to_encode, to_remember), cleaner, shared.clone());

        let microphone = Arc::new(Mutex::new((Framer::new(FRAME), captured)));
        let input = Keeper::start(Flow::Input, input, move |device| {
            let microphone = microphone.clone();
            platform::record(
                device,
                Box::new(move |data, channels, at| {
                    let (framer, captured) = &mut *lock(&microphone);
                    push(framer, captured, data, channels, at);
                }),
            )
        });
        let voices = shared.clone();
        // O que sai no fone é a referência para tirar o eco do microfone.
        let reference = Arc::new(Mutex::new((Framer::new(FRAME), played)));
        let sides = Arc::new(Mutex::new((Sides::default(), heard)));
        let output = Keeper::start(Flow::Output, output, move |device| {
            let (voices, reference, sides) = (voices.clone(), reference.clone(), sides.clone());
            platform::play(
                device,
                1,
                Box::new(move |data, channels, at| {
                    let audible = voices.hearing.load(Ordering::Relaxed);
                    lock(&voices.mixer).fill(data, channels, at, audible);
                    let (framer, played) = &mut *lock(&reference);
                    push(framer, played, data, channels, at);
                    if voices.remembers.load(Ordering::Relaxed) {
                        let (sides, heard) = &mut *lock(&sides);
                        sides.push(data, channels, at, |captured_at, samples| {
                            let mut block = Block { captured_at, len: SIDES, ..Block::empty() };
                            block.samples.copy_from_slice(samples);
                            let _ = heard.push(block);
                        });
                    }
                }),
            )
        });
        Ok(Self { shared, input, output })
    }

    /// Passa a lembrar dos últimos segundos, ou esquece tudo.
    pub fn remember(&self, on: bool) {
        if self.shared.remembers.swap(on, Ordering::Relaxed) && !on {
            *lock(&self.shared.memory) = Memory::default();
        }
    }

    /// O que se ouviu e se falou a partir deste instante, em dois canais e 48 kHz.
    pub fn remembered(&self, from: u64, length: Duration) -> Vec<f32> {
        lock(&self.shared.memory).mixed(from, length)
    }

    /// Para onde vai a voz captada.
    pub fn send_to(&self, send: impl Fn(u64, &[u8]) + std::marker::Send + 'static) {
        *lock(&self.shared.destination) = Some(Box::new(send));
    }

    pub fn set_sending(&self, on: bool) {
        self.shared.sending.store(on, Ordering::Relaxed);
    }

    pub fn set_hearing(&self, on: bool) {
        self.shared.hearing.store(on, Ordering::Relaxed);
    }

    /// De 0 a [`crate::MAX_VOLUME`]. Com o ganho automático, 100 é o volume ideal.
    pub fn set_microphone(&self, percent: u16, automatic: bool) {
        self.shared.microphone.volume.set_percent(percent);
        self.shared.microphone.automatic.store(automatic, Ordering::Relaxed);
    }

    /// Abaixo deste volume, em decibéis, nada é enviado. `None` envia tudo.
    pub fn set_threshold(&self, decibels: Option<f32>) {
        self.shared.threshold.set(decibels);
    }

    /// Tirar do microfone o eco das caixas de som e o ruído do ambiente.
    pub fn set_cleaning(&self, echo: bool, noise: bool) {
        self.shared.cleaning.echo.store(echo, Ordering::Relaxed);
        self.shared.cleaning.noise.store(noise, Ordering::Relaxed);
    }

    /// De 0 a [`crate::MAX_VOLUME`], para tudo que vem da chamada.
    pub fn set_output_volume(&self, percent: u16) {
        lock(&self.shared.mixer).volume.set_percent(percent);
    }

    /// Reduz o que se ouve da chamada e a própria voz, em porcentagem. Zero não reduz nada.
    pub fn reduce(&self, cut: u8) {
        let kept = kept(cut);
        self.shared.kept.set(kept);
        lock(&self.shared.mixer).kept.set(kept);
    }

    /// Traz as vozes de todos ao mesmo volume.
    pub fn set_even_voices(&self, on: bool) {
        self.shared.even.store(on, Ordering::Relaxed);
    }

    pub fn choose_input(&self, device: Option<String>) {
        self.input.choose(device);
    }

    pub fn choose_output(&self, device: Option<String>) {
        self.output.choose(device);
    }

    /// Falso enquanto não houver microfone. Volta sozinho quando um for ligado.
    pub fn has_microphone(&self) -> bool {
        self.input.is_working()
    }

    pub fn has_output(&self) -> bool {
        self.output.is_working()
    }

    /// Volume do próprio microfone como os outros o ouvem, mesmo mudo.
    pub fn mic_level(&self) -> Level {
        self.shared.mic_level.clone()
    }

    /// O mesmo antes de [`Engine::set_threshold`].
    pub fn heard(&self) -> Level {
        self.shared.heard.clone()
    }

    pub fn stats(&self) -> Stats {
        let counters = &self.shared.counters;
        Stats {
            latency: Duration::from_nanos(counters.latency.load(Ordering::Relaxed)),
            underruns: counters.underruns.load(Ordering::Relaxed),
            dropped: counters.dropped.load(Ordering::Relaxed),
        }
    }

    /// Cria a voz de cada pessoa que chega, em qualquer thread.
    pub fn speakers(&self) -> Speakers {
        Speakers(self.shared.clone())
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::Relaxed);
    }
}

#[derive(Clone)]
pub struct Speakers(Arc<Shared>);

impl Speakers {
    /// `level` acompanha o quanto essa pessoa fala, `volume` é o que se escolhe para ela, e `kept`,
    /// quanto ela mesma deixou do próprio áudio.
    ///
    /// # Errors
    /// Quando o decodificador de voz não abre.
    pub fn add(&self, level: Level, volume: Volume, kept: Volume) -> Result<Speaker> {
        let (ready, to_play) = RingBuffer::new(64);
        let settings = Settings { automatic: self.0.even.clone(), ..Settings::default() };
        let speaker = Speaker::new(ready, level, 1)?.leveled(settings).reduced(kept);
        let player = Player::new(to_play, self.0.counters.clone(), MARGIN);
        lock(&self.0.mixer).add(player.with_volume(volume));
        Ok(speaker)
    }

    /// Som da tela de uma pessoa, com volume próprio.
    ///
    /// # Errors
    /// Quando o decodificador não abre.
    pub fn add_screen(&self, volume: Volume) -> Result<Speaker> {
        let (ready, to_play) = RingBuffer::new(64);
        let speaker = Speaker::new(ready, Level::default(), 2)?;
        // As medidas do atraso são só da voz.
        let player = Player::new(to_play, Arc::default(), SCREEN_MARGIN);
        lock(&self.0.mixer).add(player.stereo(volume));
        Ok(speaker)
    }
}

/// A música de um bot tocando na chamada, junto das vozes. Descartar a para.
pub struct Music {
    closed: Arc<AtomicBool>,
    /// Em milésimos.
    position: Arc<AtomicU64>,
}

impl Music {
    pub fn position(&self) -> Duration {
        Duration::from_millis(self.position.load(Ordering::Relaxed))
    }
}

impl Drop for Music {
    fn drop(&mut self) {
        self.closed.store(true, Ordering::Relaxed);
    }
}

impl Speakers {
    /// Toca a partir de `from`. Sai no mesmo fone das vozes: o áudio total a cala, e o microfone sabe
    /// tirá-la do eco.
    pub fn play_music(&self, sound: Sound, volume: Volume, from: Duration) -> Music {
        /// Pacotes abertos antes do ponto, para o som não começar torto.
        const WARM: usize = 6;
        /// Quantos esperam a vez, de 10 em 10 ms.
        const AHEAD: usize = 20;
        let (mut ready, to_play) = RingBuffer::new(64);
        let mut player = Player::new(to_play, Arc::default(), SCREEN_MARGIN).patient();
        player =
            if sound.0.channels == 2 { player.stereo(volume) } else { player.with_volume(volume) };
        lock(&self.0.mixer).add(player);
        let music = Music { closed: Arc::default(), position: Arc::default() };
        let (closed, position) = (music.closed.clone(), music.position.clone());
        thread::spawn(move || {
            let Ok(mut decoder) = VoiceDecoder::new(sound.0.channels) else { return };
            let start = sound.0.at(u64::try_from(from.as_millis()).unwrap_or(u64::MAX));
            for packet in &sound.0.packets[start.saturating_sub(WARM)..start] {
                let _ = decoder.decode(packet, 0);
            }
            for (packet, at) in sound.0.packets.iter().zip(&sound.0.starts).skip(start) {
                while ready.buffer().capacity() - ready.slots() >= AHEAD {
                    if closed.load(Ordering::Relaxed) {
                        return;
                    }
                    thread::sleep(Duration::from_millis(5));
                }
                position.store(at * 1000 / ogg::RATE, Ordering::Relaxed);
                // Um pacote estragado vira silêncio, e o resto toca.
                if let Ok(block) = decoder.decode(packet, 0) {
                    let _ = ready.push(block);
                }
            }
        });
        music
    }
}

/// Os pacotes de um som ao vivo, à espera da vez.
pub type Stream = Arc<Mutex<VecDeque<Vec<u8>>>>;

/// Pacotes de 10 ms juntados antes de começar ou recomeçar. Chegam de meio em meio segundo,
/// e assim sobra um para a rede atrasar.
const LIVE_START: usize = 150;
/// Com mais que isto à espera, o som ficou para trás dos outros: pula para perto do fim.
const LIVE_LATE: usize = 400;

/// O próximo pacote a tocar, ou nada enquanto ainda junta.
fn next_live(stream: &mut VecDeque<Vec<u8>>, is_playing: &mut bool) -> Option<Vec<u8>> {
    let is_late = stream.len() > LIVE_LATE;
    if is_late || (!*is_playing && stream.len() >= LIVE_START) {
        stream.drain(..stream.len() - LIVE_START);
        *is_playing = true;
    }
    if !*is_playing {
        return None;
    }
    let packet = stream.pop_front();
    *is_playing = packet.is_some();
    packet
}

impl Speakers {
    /// Toca o que for chegando, até descartar o que devolve. Sai no mesmo fone das vozes, como
    /// [`Speakers::play_music`].
    pub fn play_live(&self, stream: Stream, volume: Volume) -> Music {
        /// Quantos esperam a vez depois de abertos.
        const AHEAD: usize = 20;
        let (mut ready, to_play) = RingBuffer::new(64);
        let player = Player::new(to_play, Arc::default(), SCREEN_MARGIN).patient().stereo(volume);
        lock(&self.0.mixer).add(player);
        let music = Music { closed: Arc::default(), position: Arc::default() };
        let closed = music.closed.clone();
        thread::spawn(move || {
            let Ok(mut decoder) = VoiceDecoder::new(2) else { return };
            let mut is_playing = false;
            while !closed.load(Ordering::Relaxed) {
                let has_room = ready.buffer().capacity() - ready.slots() < AHEAD;
                let packet =
                    if has_room { next_live(&mut lock(&stream), &mut is_playing) } else { None };
                let Some(packet) = packet else {
                    thread::sleep(Duration::from_millis(if is_playing { 5 } else { 20 }));
                    continue;
                };
                // Um pacote estragado vira silêncio, e o resto toca.
                if let Ok(block) = decoder.decode(&packet, 0) {
                    let _ = ready.push(block);
                }
            }
        });
        music
    }
}

/// O que sobra depois de reduzir `cut` por cento.
pub fn kept(cut: u8) -> f32 {
    f32::from(100 - cut.min(99)) / 100.0
}

fn push(
    framer: &mut Framer,
    captured: &mut Producer<Block>,
    data: &[f32],
    channels: usize,
    at: u64,
) {
    framer.push(data, channels, at, |block| {
        let _ = captured.push(block);
    });
}

fn encode(
    mut encoder: VoiceEncoder,
    (mut blocks, mut heard): (Consumer<Block>, Consumer<Block>),
    mut cleaner: Cleaner,
    shared: Arc<Shared>,
) {
    thread::spawn(move || {
        let mut leveler = Leveler::new(shared.microphone.clone());
        let mut gate = Gate::new(shared.threshold.clone());
        while !shared.closed.load(Ordering::Relaxed) {
            while let Ok(block) = heard.pop() {
                lock(&shared.memory).hear(block.captured_at, block.samples());
            }
            let Ok(mut block) = blocks.pop() else {
                thread::sleep(Duration::from_micros(500));
                continue;
            };
            // Antes do ganho, para ele não aumentar o ruído junto.
            cleaner.process(&mut block);
            leveler.process(&mut block);
            shared.heard.measure(block.samples());
            gate.process(&mut block);
            shared.mic_level.measure(block.samples());
            let kept = shared.kept.get();
            block.scale(kept);
            // Mudo: nada do microfone sai deste computador.
            if !shared.sending.load(Ordering::Relaxed) {
                continue;
            }
            if shared.remembers.load(Ordering::Relaxed) {
                lock(&shared.memory).say(block.captured_at, block.samples());
            }
            if let Some(send) = &*lock(&shared.destination)
                && let Ok(packet) = encoder.encode(&block)
            {
                send(block.captured_at, packet);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// De um lado mais alto que do outro, para provar que é estéreo e sai como veio.
    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn live_sound_plays_in_stereo_without_gaps() {
        let mut encoder =
            opus::Encoder::new(48_000, opus::Channels::Stereo, opus::Application::Audio).unwrap();
        encoder.set_bitrate(opus::Bitrate::Bits(128_000)).unwrap();
        let mut packets = (0..).map(|packet| {
            let wave = |at: usize| ((packet * FRAME + at) as f32 * 0.0576).sin();
            let pairs: Vec<f32> =
                (0..FRAME).flat_map(|at| [wave(at) * 0.5, wave(at) * 0.1]).collect();
            encoder.encode_vec_float(&pairs, 1275).unwrap()
        });
        let speakers = Speakers(Arc::default());
        let stream = Stream::default();
        let music = speakers.play_live(stream.clone(), Volume::default());
        let mut output = [0.0; 2 * FRAME];
        let (mut silent, mut loudest) = (0, [0.0_f32; 2]);
        for turn in 0..300 {
            if turn % 50 == 0 {
                lock(&stream).extend(packets.by_ref().take(50));
            }
            thread::sleep(Duration::from_millis(5));
            // Meio segundo para juntar, e um pouco para a outra thread acordar.
            lock(&speakers.0.mixer).fill(&mut output, 2, 0, true);
            if turn > 130 {
                silent += u32::from(output.iter().all(|it| it.abs() < 0.001));
                for pair in output.chunks(2) {
                    loudest = [loudest[0].max(pair[0].abs()), loudest[1].max(pair[1].abs())];
                }
            }
        }
        assert_eq!(silent, 0);
        assert!((0.4..0.6).contains(&loudest[0]) && (0.07..0.13).contains(&loudest[1]));
        // Descartada, para e sai da mistura.
        drop(music);
        for _ in 0..100 {
            thread::sleep(Duration::from_millis(5));
            lock(&speakers.0.mixer).fill(&mut output, 2, 0, true);
        }
        assert!(output.iter().all(|it| *it == 0.0));
    }

    #[test]
    fn what_comes_live_waits_starts_and_catches_up() {
        let mut stream: VecDeque<_> = (0..LIVE_START - 1).map(|it| vec![it as u8]).collect();
        let mut is_playing = false;
        assert_eq!(next_live(&mut stream, &mut is_playing), None);
        stream.push_back(vec![255]);
        for _ in 0..LIVE_START {
            assert!(next_live(&mut stream, &mut is_playing).is_some());
        }
        // Acabou: junta de novo antes de continuar.
        assert!(next_live(&mut stream, &mut is_playing).is_none() && !is_playing);
        stream.push_back(vec![1]);
        assert!(next_live(&mut stream, &mut is_playing).is_none());
        // Ficou para trás: pula.
        stream.extend((0..=LIVE_LATE).map(|_| vec![2]));
        assert!(next_live(&mut stream, &mut is_playing).is_some());
        assert_eq!(stream.len(), LIVE_START - 1);
    }
}
