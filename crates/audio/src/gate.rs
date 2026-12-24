//! Deixa passar só o que soa mais alto que o limite escolhido pela pessoa.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::block::Block;
use crate::microphone::decibels;

/// Quadros de 10 ms que continuam passando depois da fala. Fim de palavra não é cortado.
const HOLD: u32 = 30;
/// Quanto fecha em cada quadro depois disso.
const CLOSING: f32 = 0.15;

/// O limite, em decibéis. Clonar compartilha o mesmo valor. O padrão deixa tudo passar.
#[derive(Debug, Clone)]
pub(crate) struct Threshold(Arc<AtomicU32>);

impl Default for Threshold {
    fn default() -> Self {
        Self(Arc::new(AtomicU32::new(f32::NEG_INFINITY.to_bits())))
    }
}

impl Threshold {
    pub fn set(&self, decibels: Option<f32>) {
        self.0.store(decibels.unwrap_or(f32::NEG_INFINITY).to_bits(), Ordering::Relaxed);
    }

    fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
}

pub(crate) struct Gate {
    threshold: Threshold,
    /// Quadros desde que algo passou do limite.
    quiet: u32,
    /// De 0, fechado, a 1.
    open: f32,
}

impl Gate {
    pub const fn new(threshold: Threshold) -> Self {
        Self { threshold, quiet: 0, open: 1.0 }
    }

    pub fn process(&mut self, block: &mut Block) {
        let is_loud = decibels(block.samples()) >= self.threshold.get();
        self.quiet = if is_loud { 0 } else { self.quiet.saturating_add(1) };
        // Abre dentro do próprio quadro, para o começo da palavra não sumir.
        let target = if self.quiet <= HOLD {
            self.open.max(f32::from(is_loud))
        } else {
            self.open - CLOSING
        };
        let target = target.max(0.0);
        #[allow(clippy::cast_precision_loss)]
        let step = (target - self.open) / (block.len.max(1) as f32);
        let len = block.len;
        for sample in &mut block.samples[..len] {
            self.open += step;
            *sample *= self.open;
        }
        self.open = target;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(level: f32) -> Block {
        let mut block = Block { len: 480, ..Block::empty() };
        block.samples[..480].fill(10.0_f32.powf(level / 20.0));
        block
    }

    /// Volume do último de `frames` quadros iguais.
    fn after(gate: &mut Gate, level: f32, frames: usize) -> f32 {
        let mut last = 0.0;
        for _ in 0..frames {
            let mut block = block(level);
            gate.process(&mut block);
            last = decibels(block.samples());
        }
        last
    }

    #[test]
    fn only_what_is_louder_than_the_limit_goes_through() {
        let threshold = Threshold::default();
        let mut gate = Gate::new(threshold.clone());
        assert!((after(&mut gate, -58.0, 100) + 58.0).abs() < 0.1, "sem limite, tudo passa");
        threshold.set(Some(-40.0));
        assert!(after(&mut gate, -45.0, 100) < -80.0, "o teclado não passa");
        // A palavra abre já no primeiro quadro, e o fim dela, mais baixo, ainda passa.
        assert!(after(&mut gate, -30.0, 1) > -36.0);
        assert!((after(&mut gate, -30.0, 1) + 30.0).abs() < 0.1);
        assert!((after(&mut gate, -45.0, 25) + 45.0).abs() < 0.1);
        assert!(after(&mut gate, -45.0, 40) < -80.0);
        threshold.set(None);
        after(&mut gate, -58.0, 1);
        assert!((after(&mut gate, -58.0, 1) + 58.0).abs() < 0.1);
    }
}
