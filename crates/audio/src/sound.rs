//! Som que acompanha a tela: o que um ou mais programas estão tocando.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rtrb::{Consumer, Producer, RingBuffer};

use crate::Result;
use crate::block::{Block, samples_to_nanos};
use crate::codec::VoiceEncoder;
use crate::engine::FRAME;
use crate::platform::{self, Heard, Stream};

/// Suficiente para música em dois canais.
const BITRATE: i32 = 128_000;
const CHANNELS: usize = 2;
/// Reserva entre programas somados, em amostras. Dá conta de um atraso de 40 ms.
const RESERVE: usize = FRAME * CHANNELS * 4;

/// Captura em andamento. Fecha ao ser descartada.
pub struct ScreenSound {
    streams: Vec<Stream>,
    muted: Arc<AtomicBool>,
}

impl ScreenSound {
    /// Som deste computador inteiro, sem as vozes da chamada.
    ///
    /// # Errors
    /// Quando o Windows não oferece essa captura. Nada mais amplo é capturado no lugar.
    pub fn computer(send: impl FnMut(u64, &[u8]) + Send + 'static) -> Result<Self> {
        Self::start(&[Heard::AllBut(std::process::id())], send)
    }

    /// Só estes programas, somados.
    ///
    /// # Errors
    /// Quando o Windows não oferece essa captura. Nada mais amplo é capturado no lugar.
    pub fn programs(
        processes: &[u32],
        send: impl FnMut(u64, &[u8]) + Send + 'static,
    ) -> Result<Self> {
        let heard: Vec<_> = processes.iter().map(|process| Heard::Only(*process)).collect();
        Self::start(&heard, send)
    }

    fn start(heard: &[Heard], send: impl FnMut(u64, &[u8]) + Send + 'static) -> Result<Self> {
        let (first, others) = heard.split_first().ok_or("nenhum programa escolhido")?;
        let muted = Arc::new(AtomicBool::new(false));
        let (mut streams, mut waiting) = (Vec::new(), Vec::new());
        for other in others {
            let (mut samples, consumer) = RingBuffer::new(RESERVE);
            waiting.push(consumer);
            let store = move |data: &[f32], _: usize, _: u64| store(&mut samples, data);
            streams.push(platform::listen(*other, Box::new(store))?);
        }
        // O primeiro dá o ritmo. Todos andam no mesmo relógio do Windows.
        let mut packer = Packer::new(VoiceEncoder::stereo(BITRATE)?, waiting, send);
        let silent = muted.clone();
        streams.push(platform::listen(
            *first,
            Box::new(move |data, _, at| packer.push(data, at, silent.load(Ordering::Relaxed))),
        )?);
        Ok(Self { streams, muted })
    }

    /// Mudo: nada do som sai deste computador.
    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Relaxed);
    }

    /// Parou sozinho, por exemplo porque o serviço de som do Windows reiniciou.
    pub fn has_failed(&self) -> bool {
        self.streams.iter().any(Stream::has_failed)
    }

    /// Se este computador consegue separar o som por programa.
    pub fn is_supported() -> bool {
        platform::listen(Heard::Only(std::process::id()), Box::new(|_, _, _| {}))
            .inspect(|_| std::thread::sleep(Duration::from_millis(1)))
            .is_ok()
    }
}

/// Guarda o que couber. Pares sempre inteiros, para os lados não se trocarem.
fn store(samples: &mut Producer<f32>, data: &[f32]) {
    let len = samples.slots().min(data.len()) / CHANNELS * CHANNELS;
    for sample in &data[..len] {
        let _ = samples.push(*sample);
    }
}

/// Soma os programas, junta quadros de 10 ms e codifica.
struct Packer<F> {
    encoder: VoiceEncoder,
    others: Vec<Consumer<f32>>,
    block: Block,
    send: F,
}

impl<F: FnMut(u64, &[u8])> Packer<F> {
    fn new(encoder: VoiceEncoder, others: Vec<Consumer<f32>>, send: F) -> Self {
        Self { encoder, others, block: Block::empty(), send }
    }

    fn push(&mut self, data: &[f32], at: u64, muted: bool) {
        for (index, pair) in data.as_chunks::<CHANNELS>().0.iter().enumerate() {
            if self.block.len == 0 {
                self.block.captured_at = at + samples_to_nanos(index);
            }
            for side in pair {
                let others = self.others.iter_mut().filter_map(|other| other.pop().ok());
                let sum = side + others.sum::<f32>();
                self.block.samples[self.block.len] = sum.clamp(-1.0, 1.0);
                self.block.len += 1;
            }
            if self.block.len == FRAME * CHANNELS {
                if !muted && let Ok(packet) = self.encoder.encode(&self.block) {
                    (self.send)(self.block.captured_at, packet);
                }
                self.block.len = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, mpsc};

    use super::*;
    use crate::codec::VoiceDecoder;

    #[test]
    fn programs_are_added_and_mute_sends_nothing() {
        let (mut producer, consumer) = RingBuffer::new(RESERVE);
        store(&mut producer, &[0.25; RESERVE + 7]);
        let sent = Arc::new(Mutex::new(Vec::new()));
        let packets = sent.clone();
        let encoder = VoiceEncoder::stereo(BITRATE).unwrap();
        let mut packer = Packer::new(encoder, vec![consumer], move |at, packet: &[u8]| {
            packets.lock().unwrap().push((at, packet.to_vec()));
        });
        packer.push(&[0.25; 1_920], 1_000, false);
        packer.push(&[0.25; 960], 2_000, true);
        let sent = sent.lock().unwrap();
        assert_eq!(sent.iter().map(|(at, _)| *at).collect::<Vec<_>>(), [1_000, 10_001_000]);
        let mut decoder = VoiceDecoder::new(2).unwrap();
        decoder.decode(&sent[0].1, 0).unwrap();
        let block = decoder.decode(&sent[1].1, 0).unwrap();
        assert!(block.samples()[400..].iter().all(|sample| *sample > 0.3));
    }

    /// Quanto de uma nota de 1 kHz existe no som.
    fn tone(samples: &[f32]) -> f32 {
        let (mut sin, mut cos) = (0.0_f32, 0.0_f32);
        for (index, sample) in (0_u16..).zip(samples) {
            let angle = std::f32::consts::TAU * f32::from(index % 48) / 48.0;
            sin += sample * angle.sin();
            cos += sample * angle.cos();
        }
        #[allow(clippy::cast_precision_loss)]
        let count = samples.len().max(1) as f32;
        sin.hypot(cos) * 2.0 / count
    }

    /// As vozes da chamada saem deste programa. No lugar delas, toca uma nota baixinha.
    #[test]
    #[ignore = "toca uma nota baixa por alguns segundos"]
    fn own_sound_never_goes_with_the_computer() {
        let mut played = 0_u32;
        let _speaker = platform::play(
            None,
            2,
            Box::new(move |data, channels, _| {
                for frame in data.chunks_exact_mut(channels) {
                    #[allow(clippy::cast_precision_loss)]
                    let angle = std::f32::consts::TAU * (played % 48) as f32 / 48.0;
                    frame.fill(0.05 * angle.sin());
                    played += 1;
                }
            }),
        )
        .unwrap();
        let me = std::process::id();
        let hear = |heard| {
            let (sender, packets) = mpsc::channel();
            let send = move |_, packet: &[u8]| sender.send(packet.to_vec()).unwrap();
            let sound = ScreenSound::start(&[heard], send).unwrap();
            std::thread::sleep(Duration::from_secs(1));
            drop(sound);
            let mut decoder = VoiceDecoder::new(2).unwrap();
            let blocks = packets.iter().skip(20).take(60);
            let left = blocks.flat_map(|packet| {
                let block = decoder.decode(&packet, 0).unwrap();
                block.samples().iter().step_by(2).copied().collect::<Vec<_>>()
            });
            tone(&left.collect::<Vec<_>>())
        };
        let (own, others) = (hear(Heard::Only(me)), hear(Heard::AllBut(me)));
        println!("só este programa: {own}, todos menos ele: {others}");
        assert!(own > 0.005 && others < own / 20.0);
    }

    #[test]
    #[ignore = "ouve o que este computador está tocando"]
    fn windows_gives_the_sound_in_real_time() {
        assert!(ScreenSound::is_supported());
        let me = std::process::id();
        for heard in [vec![Heard::AllBut(me)], vec![Heard::Only(me)], vec![Heard::Only(me); 2]] {
            let (sender, packets) = mpsc::channel();
            let send = move |at, packet: &[u8]| sender.send((at, packet.len())).unwrap();
            let sound = ScreenSound::start(&heard, send).unwrap();
            std::thread::sleep(Duration::from_secs(1));
            assert!(!sound.has_failed());
            drop(sound);
            let times: Vec<_> = packets.iter().map(|(at, _)| at).collect();
            println!("{} pacotes em 1 s", times.len());
            assert!((80..=110).contains(&times.len()), "{}", times.len());
            let span = times[times.len() - 1] - times[0];
            assert!((700_000_000..1_200_000_000).contains(&span), "{span}");
        }
    }
}
