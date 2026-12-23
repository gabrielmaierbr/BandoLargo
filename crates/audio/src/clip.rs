//! Som de um vídeo do chat, só no fone de quem assiste.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use rtrb::{Consumer, Producer, RingBuffer};

use crate::keeper::Keeper;
use crate::platform::{self, Flow};

const RATE: usize = 48_000;
/// Meio segundo, em dois canais.
const RESERVE: usize = RATE;

#[derive(Default)]
struct Shared {
    /// Pares já tocados.
    played: AtomicU64,
    held: AtomicBool,
    volume: AtomicU8,
}

/// Saída aberta. Descartar a fecha.
pub struct Clip {
    shared: Arc<Shared>,
    output: Keeper,
}

/// Por onde o vídeo entrega o som: dois canais intercalados, em 48 kHz.
pub struct ClipFeed {
    samples: Producer<f32>,
    waiting: Arc<Mutex<Consumer<f32>>>,
    shared: Arc<Shared>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Clip {
    /// `volume` vai de 0 a 100.
    pub fn open(device: Option<String>, volume: u8) -> (Self, ClipFeed) {
        let (samples, waiting) = RingBuffer::new(RESERVE);
        let waiting = Arc::new(Mutex::new(waiting));
        let shared = Arc::new(Shared::default());
        shared.volume.store(volume.min(100), Ordering::Relaxed);
        let (source, status) = (waiting.clone(), shared.clone());
        let output = Keeper::start(Flow::Output, device, move |device| {
            let (source, status) = (source.clone(), status.clone());
            platform::play(
                device,
                3,
                Box::new(move |data, channels, _| fill(data, channels, &source, &status)),
            )
        });
        (Self { shared: shared.clone(), output }, ClipFeed { samples, waiting, shared })
    }

    pub fn set_volume(&self, volume: u8) {
        self.shared.volume.store(volume.min(100), Ordering::Relaxed);
    }

    pub fn choose_output(&self, device: Option<String>) {
        self.output.choose(device);
    }
}

fn fill(data: &mut [f32], channels: usize, source: &Mutex<Consumer<f32>>, shared: &Shared) {
    data.fill(0.0);
    if shared.held.load(Ordering::Relaxed) {
        return;
    }
    // O ouvido percebe o volume em curva: no meio da barra, metade do som.
    let volume = (f32::from(shared.volume.load(Ordering::Relaxed)) / 100.0).powi(2);
    let mut source = lock(source);
    let mut played = 0;
    for frame in data.chunks_exact_mut(channels.max(1)) {
        let Ok(pair) = source.read_chunk(2) else { break };
        let (first, second) = pair.as_slices();
        let mut sides = first.iter().chain(second).map(|side| side * volume);
        let (left, right) = (sides.next().unwrap_or(0.0), sides.next().unwrap_or(0.0));
        pair.commit_all();
        match frame {
            [only] => *only = f32::midpoint(left, right),
            [one, two, ..] => (*one, *two) = (left, right),
            [] => {}
        }
        played += 1;
    }
    drop(source);
    shared.played.fetch_add(played, Ordering::Relaxed);
}

impl ClipFeed {
    /// Quantas amostras ainda cabem.
    pub fn free(&self) -> usize {
        self.samples.slots()
    }

    /// Guarda o que couber, em pares inteiros, e diz quanto foi.
    pub fn push(&mut self, samples: &[f32]) -> usize {
        let len = self.free().min(samples.len()) / 2 * 2;
        let Ok(chunk) = self.samples.write_chunk_uninit(len) else { return 0 };
        chunk.fill_from_iter(samples[..len].iter().copied())
    }

    /// Pares tocados desde que a saída abriu.
    pub fn played(&self) -> u64 {
        self.shared.played.load(Ordering::Relaxed)
    }

    /// Joga fora o que não tocou.
    pub fn clear(&mut self) {
        let mut waiting = lock(&self.waiting);
        let all = waiting.slots();
        if let Ok(chunk) = waiting.read_chunk(all) {
            chunk.commit_all();
        }
    }

    pub fn hold(&self, on: bool) {
        self.shared.held.store(on, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_comes_out_in_order_and_is_counted() {
        let (samples, waiting) = RingBuffer::new(8);
        let waiting = Arc::new(Mutex::new(waiting));
        let shared = Arc::new(Shared::default());
        shared.volume.store(100, Ordering::Relaxed);
        let mut feed = ClipFeed { samples, waiting: waiting.clone(), shared: shared.clone() };
        // Um par não se parte: cabem 8, e 9 viram 8.
        let tones: Vec<f32> = (1..=9_u8).map(|tone| f32::from(tone) / 10.0).collect();
        assert_eq!(feed.push(&tones), 8);
        let mut output = [9.0; 6];
        fill(&mut output, 2, &waiting, &shared);
        assert_eq!((output.as_slice(), feed.played()), (&tones[..6], 3));
        // Em pausa, silêncio, sem perder nada.
        feed.hold(true);
        fill(&mut output, 2, &waiting, &shared);
        assert_eq!((output, feed.played()), ([0.0; 6], 3));
        feed.hold(false);
        fill(&mut output, 2, &waiting, &shared);
        assert_eq!((output, feed.played()), ([0.7, 0.8, 0.0, 0.0, 0.0, 0.0], 4));
        assert_eq!(feed.push(&tones[..4]), 4);
        feed.clear();
        assert_eq!(feed.free(), 8);
    }
}
