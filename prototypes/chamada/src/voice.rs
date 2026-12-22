//! Microfone e fone ligados à chamada.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use prototipo_voz::backend::{self, Health, OnInput, OnOutput, Streams};
use prototipo_voz::block::{Block, Framer, samples_to_nanos};
use prototipo_voz::codec::{VoiceDecoder, VoiceEncoder};
use prototipo_voz::player::{Event, Player};
use rtrb::{Consumer, Producer, RingBuffer};

use crate::Result;
use crate::session::Command;
use crate::state::State;

const BITRATE: i32 = 64_000;
/// 10 ms em 48 kHz.
const FRAME: usize = 480;
/// Folga contra a variação da rede, em quadros de 10 ms.
const MARGIN: usize = 2;
/// Perdas maiores que isto viram silêncio, em vez de voz inventada.
const MAX_CONCEALED: u64 = 5;

/// Mantém microfone e fone abertos.
pub struct Voice {
    _streams: Box<dyn Streams>,
    running: Arc<AtomicBool>,
    pub health: Arc<Health>,
    pub events: Consumer<Event>,
}

impl Drop for Voice {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
    }
}

/// Recebe a voz do outro lado e a entrega ao fone.
pub struct Speaker {
    decoder: VoiceDecoder,
    ready: Producer<Block>,
    next: Option<u64>,
}

impl Speaker {
    fn new(ready: Producer<Block>) -> Result<Self> {
        Ok(Self { decoder: VoiceDecoder::new()?, ready, next: None })
    }

    /// Toca um pacote e disfarça os que faltaram antes dele. Devolve quantos faltaram.
    pub fn play(&mut self, sequence: u64, packet: &[u8], captured_at: u64) -> Result<u32> {
        let missing = self.next.map_or(0, |next| sequence.saturating_sub(next));
        self.next = Some(sequence + 1);
        if missing <= MAX_CONCEALED {
            for back in (1..=missing).rev() {
                let step = samples_to_nanos(FRAME) * back;
                self.push(|decoder| decoder.conceal(FRAME, captured_at.saturating_sub(step)))?;
            }
        }
        self.push(|decoder| decoder.decode(packet, captured_at))?;
        Ok(u32::try_from(missing).unwrap_or(u32::MAX))
    }

    fn push(
        &mut self,
        make: impl FnOnce(&mut VoiceDecoder) -> prototipo_voz::codec::OpusResult<Block>,
    ) -> Result<()> {
        // Um pacote estragado não pode derrubar a chamada.
        if let Ok(block) = make(&mut self.decoder) {
            let _ = self.ready.push(block);
        }
        Ok(())
    }
}

/// Abre microfone e fone. `volume` vai de 0 a 1.
pub fn open(volume: f32, commands: Sender<Command>, state: Arc<State>) -> Result<(Voice, Speaker)> {
    let (mut captured, mut to_encode) = RingBuffer::<Block>::new(32);
    let (ready, to_play) = RingBuffer::<Block>::new(64);
    let (events_in, events) = RingBuffer::new(4096);
    let health = Arc::new(Health::default());
    let running = Arc::new(AtomicBool::new(true));

    let mut framer = Framer::new(FRAME);
    let on_input: OnInput = Box::new(move |data, channels, timing| {
        framer.push(data, channels, timing.at, |block| {
            let _ = captured.push(block);
        });
    });
    let mut player = Player::new(to_play, events_in, MARGIN, volume);
    let on_output: OnOutput =
        Box::new(move |data, channels, timing| player.fill(data, channels, timing.at));

    let mut encoder = VoiceEncoder::new(BITRATE)?;
    let active = running.clone();
    thread::spawn(move || {
        while active.load(Ordering::Relaxed) {
            let Ok(block) = to_encode.pop() else {
                thread::sleep(Duration::from_micros(500));
                continue;
            };
            // Mudo: nada do microfone sai deste computador.
            if state.muted.load(Ordering::Relaxed) {
                continue;
            }
            if let Ok(packet) = encoder.encode(&block)
                && commands.send(Command::Voice(block.captured_at, packet.to_vec())).is_err()
            {
                return;
            }
        }
    });
    let streams = backend::wasapi::start(on_input, on_output, 1, &health)?;
    Ok((Voice { _streams: streams, running, health, events }, Speaker::new(ready)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_small_gaps_only() {
        let (ready, mut played) = RingBuffer::new(64);
        let mut speaker = Speaker::new(ready).unwrap();
        let mut encoder = VoiceEncoder::new(BITRATE).unwrap();
        let block = Block { len: FRAME, ..Block::empty() };
        let packet = encoder.encode(&block).unwrap().to_vec();
        let step = samples_to_nanos(FRAME);

        assert_eq!(speaker.play(100, &packet, 50 * step).unwrap(), 0);
        assert_eq!(speaker.play(103, &packet, 53 * step).unwrap(), 2);
        let times: Vec<u64> =
            std::iter::from_fn(|| played.pop().ok()).map(|b| b.captured_at / step).collect();
        assert_eq!(times, [50, 51, 52, 53]);

        assert_eq!(speaker.play(200, &packet, 150 * step).unwrap(), 96);
        assert_eq!(std::iter::from_fn(|| played.pop().ok()).count(), 1);
        speaker.play(201, &[], 151 * step).unwrap();
    }
}
