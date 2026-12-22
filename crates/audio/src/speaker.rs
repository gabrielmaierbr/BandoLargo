//! Voz de uma pessoa, ou som da tela dela, da rede até a fila de reprodução.

use rtrb::Producer;

use crate::Result;
use crate::block::{Block, samples_to_nanos};
use crate::codec::VoiceDecoder;
use crate::engine::FRAME;
use crate::level::Level;

/// Perdas maiores que isto viram silêncio, em vez de voz inventada.
const MAX_CONCEALED: u64 = 5;

pub struct Speaker {
    decoder: VoiceDecoder,
    ready: Producer<Block>,
    next: Option<u64>,
    level: Level,
}

impl Speaker {
    /// `channels` é 1 para voz e 2 para o som da tela.
    pub(crate) fn new(ready: Producer<Block>, level: Level, channels: usize) -> Result<Self> {
        Ok(Self { decoder: VoiceDecoder::new(channels)?, ready, next: None, level })
    }

    /// Toca um pacote e disfarça os que faltaram antes dele. Devolve quantos faltaram.
    pub fn play(&mut self, sequence: u64, packet: &[u8], captured_at: u64) -> u32 {
        let missing = self.next.map_or(0, |next| sequence.saturating_sub(next));
        self.next = Some(sequence + 1);
        if missing <= MAX_CONCEALED {
            for back in (1..=missing).rev() {
                let at = captured_at.saturating_sub(samples_to_nanos(FRAME) * back);
                let block = self.decoder.conceal(FRAME, at);
                self.push(block);
            }
        }
        let block = self.decoder.decode(packet, captured_at);
        self.push(block);
        u32::try_from(missing).unwrap_or(u32::MAX)
    }

    fn push(&mut self, block: opus::Result<Block>) {
        // Um pacote estragado não pode derrubar a chamada.
        if let Ok(block) = block {
            self.level.measure(block.samples());
            let _ = self.ready.push(block);
        }
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.level.silence();
    }
}

#[cfg(test)]
mod tests {
    use rtrb::RingBuffer;

    use super::*;
    use crate::codec::VoiceEncoder;

    #[test]
    fn fills_small_gaps_only() {
        let (ready, mut played) = RingBuffer::new(64);
        let mut speaker = Speaker::new(ready, Level::default(), 1).unwrap();
        let mut encoder = VoiceEncoder::new(64_000).unwrap();
        let packet = encoder.encode(&Block { len: FRAME, ..Block::empty() }).unwrap().to_vec();
        let step = samples_to_nanos(FRAME);

        assert_eq!(speaker.play(100, &packet, 50 * step), 0);
        assert_eq!(speaker.play(103, &packet, 53 * step), 2);
        let times: Vec<u64> =
            std::iter::from_fn(|| played.pop().ok()).map(|b| b.captured_at / step).collect();
        assert_eq!(times, [50, 51, 52, 53]);

        assert_eq!(speaker.play(200, &packet, 150 * step), 96);
        assert_eq!(std::iter::from_fn(|| played.pop().ok()).count(), 1);
        speaker.play(201, &[], 151 * step);
    }
}
