//! Reprodução dos quadros prontos, com folga contra falhas.

use rtrb::{Consumer, Producer};

use crate::block::{Block, samples_to_nanos};

/// Quadros acumulados além da folga antes de descartar os mais velhos.
const MAX_EXCESS: usize = 3;

/// O que aconteceu na saída, enviado à thread principal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// Da captação à reprodução, em nanossegundos.
    Latency(u64),
    /// Faltou áudio no meio da conversa.
    Underrun,
    /// Quadro descartado para não acumular atraso.
    Dropped,
}

pub struct Player {
    blocks: Consumer<Block>,
    events: Producer<Event>,
    current: Block,
    position: usize,
    /// Quadros esperados antes de começar ou recomeçar.
    margin: usize,
    playing: bool,
    gain: f32,
}

impl Player {
    pub fn new(blocks: Consumer<Block>, events: Producer<Event>, margin: usize, gain: f32) -> Self {
        Self { blocks, events, current: Block::empty(), position: 0, margin, playing: false, gain }
    }

    /// Preenche a saída. `plays_at` é o instante em que a primeira amostra sai no fone.
    pub fn fill(&mut self, output: &mut [f32], channels: usize, plays_at: u64) {
        while self.blocks.slots() > self.margin + MAX_EXCESS {
            let _ = self.blocks.pop();
            self.report(Event::Dropped);
        }
        for (index, frame) in output.chunks_exact_mut(channels).enumerate() {
            let sample = self.next(plays_at + samples_to_nanos(index));
            frame.fill(sample * self.gain);
        }
    }

    fn next(&mut self, plays_at: u64) -> f32 {
        if self.position == self.current.len {
            if !self.playing && self.blocks.slots() <= self.margin {
                return 0.0;
            }
            let Ok(block) = self.blocks.pop() else {
                self.playing = false;
                self.report(Event::Underrun);
                return 0.0;
            };
            self.playing = true;
            self.report(Event::Latency(plays_at.saturating_sub(block.captured_at)));
            self.current = block;
            self.position = 0;
        }
        let sample = self.current.samples[self.position];
        self.position += 1;
        sample
    }

    fn report(&mut self, event: Event) {
        // Perder uma medição é melhor que travar o áudio.
        let _ = self.events.push(event);
    }
}

#[cfg(test)]
mod tests {
    use rtrb::RingBuffer;

    use super::*;

    fn block(captured_at: u64) -> Block {
        Block { captured_at, len: 480, samples: [0.5; crate::block::MAX_SAMPLES] }
    }

    #[test]
    fn waits_for_margin_then_reports_latency_and_underrun() {
        let (mut blocks, consumer) = RingBuffer::new(16);
        let (producer, mut events) = RingBuffer::new(16);
        let mut player = Player::new(consumer, producer, 1, 1.0);
        let mut output = [1.0; 960];

        blocks.push(block(0)).unwrap();
        player.fill(&mut output, 2, 20_000_000);
        assert_eq!(output, [0.0; 960]);
        assert!(events.is_empty());

        blocks.push(block(10_000_000)).unwrap();
        player.fill(&mut output, 2, 30_000_000);
        assert_eq!(output, [0.5; 960]);
        assert_eq!(events.pop(), Ok(Event::Latency(30_000_000)));

        player.fill(&mut output, 2, 40_000_000);
        player.fill(&mut output, 2, 50_000_000);
        assert_eq!(output, [0.0; 960]);
        assert_eq!(events.pop(), Ok(Event::Latency(30_000_000)));
        assert_eq!(events.pop(), Ok(Event::Underrun));
        assert!(events.is_empty());
    }

    #[test]
    fn drops_oldest_when_late() {
        let (mut blocks, consumer) = RingBuffer::new(16);
        let (producer, mut events) = RingBuffer::new(16);
        let mut player = Player::new(consumer, producer, 1, 1.0);
        for index in 0..6 {
            blocks.push(block(index)).unwrap();
        }
        player.fill(&mut [0.0; 2], 2, 10);
        assert_eq!(events.pop(), Ok(Event::Dropped));
        assert_eq!(events.pop(), Ok(Event::Dropped));
        assert_eq!(events.pop(), Ok(Event::Latency(8)));
    }
}
