//! Reprodução das vozes recebidas, com folga contra a variação da rede.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use rtrb::Consumer;

use crate::block::{Block, samples_to_nanos};

/// Quadros acumulados além da folga antes de descartar os mais velhos.
const MAX_EXCESS: usize = 3;

/// Medidas da saída de voz.
#[derive(Debug, Default)]
pub(crate) struct Counters {
    /// Da captação à reprodução, em nanossegundos.
    pub latency: AtomicU64,
    pub underruns: AtomicU32,
    pub dropped: AtomicU32,
}

/// Voz de uma pessoa.
pub(crate) struct Player {
    blocks: Consumer<Block>,
    counters: Arc<Counters>,
    current: Block,
    position: usize,
    /// Quadros esperados antes de começar ou recomeçar.
    margin: usize,
    playing: bool,
}

impl Player {
    pub fn new(blocks: Consumer<Block>, counters: Arc<Counters>, margin: usize) -> Self {
        Self { blocks, counters, current: Block::empty(), position: 0, margin, playing: false }
    }

    /// A pessoa saiu e tudo que ela disse já tocou.
    fn is_over(&self) -> bool {
        self.blocks.is_abandoned() && self.blocks.is_empty() && self.position == self.current.len
    }

    /// Soma à saída. `plays_at` é o instante em que a primeira amostra sai no fone.
    fn mix(&mut self, output: &mut [f32], channels: usize, plays_at: u64, audible: bool) {
        while self.blocks.slots() > self.margin + MAX_EXCESS {
            let _ = self.blocks.pop();
            self.counters.dropped.fetch_add(1, Ordering::Relaxed);
        }
        for (index, frame) in output.chunks_exact_mut(channels).enumerate() {
            let sample = self.next(plays_at + samples_to_nanos(index));
            if audible {
                for slot in frame {
                    *slot += sample;
                }
            }
        }
    }

    fn next(&mut self, plays_at: u64) -> f32 {
        if self.position == self.current.len {
            if !self.playing && self.blocks.slots() <= self.margin {
                return 0.0;
            }
            let Ok(block) = self.blocks.pop() else {
                self.playing = false;
                self.counters.underruns.fetch_add(1, Ordering::Relaxed);
                return 0.0;
            };
            self.playing = true;
            let latency = plays_at.saturating_sub(block.captured_at);
            self.counters.latency.store(latency, Ordering::Relaxed);
            self.current = block;
            self.position = 0;
        }
        let sample = self.current.samples[self.position];
        self.position += 1;
        sample
    }
}

/// Todas as vozes da sala.
#[derive(Default)]
pub(crate) struct Mixer(Vec<Player>);

impl Mixer {
    pub fn add(&mut self, player: Player) {
        self.0.push(player);
    }

    /// Com `audible` falso as vozes andam em silêncio, para voltarem no ponto certo.
    pub fn fill(&mut self, output: &mut [f32], channels: usize, plays_at: u64, audible: bool) {
        output.fill(0.0);
        for player in &mut self.0 {
            player.mix(output, channels, plays_at, audible);
        }
        self.0.retain(|player| !player.is_over());
        for sample in output {
            *sample = sample.clamp(-1.0, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use rtrb::{Producer, RingBuffer};

    use super::*;

    fn block(captured_at: u64) -> Block {
        Block { captured_at, len: 480, samples: [0.5; crate::block::MAX_SAMPLES] }
    }

    fn voice(margin: usize) -> (Producer<Block>, Arc<Counters>, Player) {
        let (blocks, consumer) = RingBuffer::new(16);
        let counters = Arc::new(Counters::default());
        (blocks, counters.clone(), Player::new(consumer, counters, margin))
    }

    #[test]
    fn waits_for_margin_then_counts_latency_and_underrun() {
        let (mut blocks, counters, player) = voice(1);
        let mut mixer = Mixer(vec![player]);
        let mut output = [1.0; 960];
        blocks.push(block(0)).unwrap();
        mixer.fill(&mut output, 2, 20_000_000, true);
        assert_eq!(output, [0.0; 960]);

        blocks.push(block(10_000_000)).unwrap();
        mixer.fill(&mut output, 2, 30_000_000, true);
        assert_eq!(output, [0.5; 960]);
        assert_eq!(counters.latency.load(Ordering::Relaxed), 30_000_000);

        mixer.fill(&mut output, 2, 40_000_000, true);
        mixer.fill(&mut output, 2, 50_000_000, true);
        assert_eq!(output, [0.0; 960]);
        assert_eq!(counters.underruns.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn drops_oldest_when_late() {
        let (mut blocks, counters, player) = voice(1);
        for index in 0..6 {
            blocks.push(block(index)).unwrap();
        }
        Mixer(vec![player]).fill(&mut [0.0; 2], 2, 10, true);
        assert_eq!(counters.dropped.load(Ordering::Relaxed), 2);
        assert_eq!(counters.latency.load(Ordering::Relaxed), 8);
    }

    #[test]
    fn voices_add_up_without_distortion_and_leave_when_done() {
        let voices: Vec<_> = (0..3).map(|_| voice(0)).collect();
        let mut mixer = Mixer::default();
        let mut senders = Vec::new();
        for (mut blocks, _, player) in voices {
            blocks.push(block(0)).unwrap();
            blocks.push(block(0)).unwrap();
            mixer.add(player);
            senders.push(blocks);
        }
        let mut output = [0.0; 480];
        mixer.fill(&mut output, 1, 0, true);
        assert_eq!(output, [1.0; 480]);
        drop(senders);
        // Desligado, as vozes continuam andando.
        mixer.fill(&mut output, 1, 0, false);
        assert_eq!(output, [0.0; 480]);
        mixer.fill(&mut output, 1, 0, true);
        assert!(mixer.0.is_empty());
    }
}
