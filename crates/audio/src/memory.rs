//! O que se ouviu e se falou nos últimos segundos, para quem salva um momento da tela de alguém.
//! Fica só na memória, e só enquanto se assiste.

use std::collections::VecDeque;
use std::time::Duration;

use crate::block::{SAMPLE_RATE, samples_to_nanos};
use crate::microphone::soften;

const RATE: u64 = SAMPLE_RATE as u64;
/// Um pouco mais do que se salva.
const KEPT: Duration = Duration::from_secs(33);
/// Diferença entre o relógio e a contagem que ainda é só imprecisão, em amostras.
const LOOSE: usize = 960;

/// Um pedaço de 10 ms, com o instante em que começa.
struct Piece {
    at: u64,
    samples: Box<[i16]>,
}

/// Uma fonte de som, com um ou dois canais.
struct Track {
    pieces: VecDeque<Piece>,
    channels: usize,
}

#[allow(clippy::cast_possible_truncation)]
fn small(sample: f32) -> i16 {
    (sample.clamp(-1.0, 1.0) * 32_767.0) as i16
}

impl Track {
    const fn new(channels: usize) -> Self {
        Self { pieces: VecDeque::new(), channels }
    }

    fn push(&mut self, at: u64, samples: &[f32]) {
        let oldest = at.saturating_sub(KEPT.as_nanos() as u64);
        while self.pieces.front().is_some_and(|it| it.at < oldest) {
            self.pieces.pop_front();
        }
        self.pieces.push_back(Piece { at, samples: samples.iter().copied().map(small).collect() });
    }

    /// Soma ao que já está em `mixed`, que começa em `from` e tem dois canais.
    fn mix(&self, from: u64, mixed: &mut [f32]) {
        let mut next = None;
        for Piece { at, samples } in &self.pieces {
            let len = samples.len() / self.channels;
            let Some(since) = at.checked_sub(from) else { continue };
            let Ok(place) = usize::try_from(since * RATE / 1_000_000_000) else { break };
            // Pedaços seguidos se encostam: um vão de meia amostra entre eles seria um estalo.
            let place = next.filter(|it: &usize| it.abs_diff(place) < LOOSE).unwrap_or(place);
            next = Some(place + len);
            for (index, frame) in samples.chunks_exact(self.channels).enumerate() {
                let Some(out) = mixed.get_mut(2 * (place + index)..2 * (place + index) + 2) else {
                    break;
                };
                out[0] += f32::from(frame[0]) / 32_767.0;
                out[1] += f32::from(frame[self.channels - 1]) / 32_767.0;
            }
        }
    }
}

pub(crate) struct Memory {
    heard: Track,
    mine: Track,
}

impl Default for Memory {
    fn default() -> Self {
        Self { heard: Track::new(2), mine: Track::new(1) }
    }
}

impl Memory {
    pub fn hear(&mut self, at: u64, samples: &[f32]) {
        self.heard.push(at, samples);
    }

    pub fn say(&mut self, at: u64, samples: &[f32]) {
        self.mine.push(at, samples);
    }

    /// Tudo junto, em dois canais, de `from` em diante.
    pub fn mixed(&self, from: u64, length: Duration) -> Vec<f32> {
        let frames = usize::try_from(length.as_millis()).unwrap_or(0) * SAMPLE_RATE as usize / 1000;
        let mut mixed = vec![0.0; 2 * frames];
        self.heard.mix(from, &mut mixed);
        self.mine.mix(from, &mut mixed);
        mixed.iter_mut().for_each(|sample| *sample = soften(*sample));
        mixed
    }
}

/// Junta o que sai no fone em pedaços de 10 ms com dois canais.
#[derive(Default)]
pub(crate) struct Sides {
    waiting: Vec<f32>,
    at: u64,
}

/// Dois canais, 10 ms.
pub(crate) const SIDES: usize = 960;

impl Sides {
    pub fn push(
        &mut self,
        data: &[f32],
        channels: usize,
        at: u64,
        mut done: impl FnMut(u64, &[f32]),
    ) {
        for (index, frame) in data.chunks_exact(channels.max(1)).enumerate() {
            if self.waiting.is_empty() {
                self.at = at + samples_to_nanos(index);
            }
            self.waiting.extend([frame[0], *frame.get(1).unwrap_or(&frame[0])]);
            if self.waiting.len() == SIDES {
                done(self.at, &self.waiting);
                self.waiting.clear();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyone_is_heard_together_and_in_time() {
        let mut memory = Memory::default();
        let mut sides = Sides::default();
        // O fone, em quatro canais, a partir de um segundo. O relógio treme um pouco.
        for step in 0..200_u64 {
            let at = 1_000_000_000 + step * 10_000_000 + (step % 3) * 70_000;
            let data = [0.2, 0.1, 0.9, 0.9].repeat(480);
            sides.push(&data, 4, at, |at, samples| memory.hear(at, samples));
        }
        // E o microfone, no meio segundo do meio.
        for step in 0..50_u64 {
            memory.say(1_500_000_000 + step * 10_000_000, &[0.25; 480]);
        }
        let mixed = memory.mixed(1_000_000_000, Duration::from_secs(2));
        assert_eq!(mixed.len(), 2 * 96_000);
        let at = |millis: usize| (mixed[2 * 48 * millis], mixed[2 * 48 * millis + 1]);
        let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() + (a.1 - b.1).abs() < 0.01;
        assert!(near(at(100), (0.2, 0.1)) && near(at(700), (0.45, 0.35)));
        assert!(near(at(1_200), (0.2, 0.1)), "{:?}", at(1_200));
        // Nenhum buraco entre um pedaço e o outro.
        assert!(mixed[..2 * 95_000].chunks(2).all(|it| it[0] > 0.19));
        // Antes do começo e depois do fim, silêncio.
        assert!(memory.mixed(5_000_000_000, Duration::from_secs(1)).iter().all(|it| *it == 0.0));
    }

    #[test]
    fn only_the_last_seconds_stay() {
        let mut memory = Memory::default();
        for step in 0..10_000_u64 {
            memory.hear(step * 10_000_000, &[0.0; SIDES]);
        }
        assert!((3_290..=3_310).contains(&memory.heard.pieces.len()));
    }
}
