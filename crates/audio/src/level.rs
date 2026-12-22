//! Volume da voz, para o medidor e o contorno de quem fala.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// Abaixo disto é silêncio ou ruído do ambiente.
const SPEAKING_DB: f32 = -42.0;
const FLOOR_DB: f32 = -60.0;
/// Quanto cai a cada quadro de 10 ms. Assim o contorno não pisca entre as sílabas.
const FALL_DB: f32 = 0.6;

/// Último volume, em decibéis. Clonar compartilha o mesmo valor.
#[derive(Debug, Clone)]
pub struct Level(Arc<AtomicU32>);

impl Default for Level {
    fn default() -> Self {
        Self(Arc::new(AtomicU32::new(FLOOR_DB.to_bits())))
    }
}

impl Level {
    pub(crate) fn measure(&self, samples: &[f32]) {
        #[allow(clippy::cast_precision_loss)]
        let power = samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32;
        let now = (10.0 * power.max(1e-9).log10()).max(FLOOR_DB);
        self.0.store(now.max(self.db() - FALL_DB).to_bits(), Ordering::Relaxed);
    }

    pub(crate) fn silence(&self) {
        self.0.store(FLOOR_DB.to_bits(), Ordering::Relaxed);
    }

    fn db(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }

    /// De 0 a 1, para o medidor.
    pub fn fraction(&self) -> f32 {
        ((self.db() - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0)
    }

    pub fn is_speaking(&self) -> bool {
        self.db() > SPEAKING_DB
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rises_at_once_and_falls_slowly() {
        let level = Level::default();
        assert!(!level.is_speaking());
        level.measure(&[0.1; 480]);
        assert!(level.is_speaking());
        level.measure(&[0.0; 480]);
        assert!(level.is_speaking());
        for _ in 0..100 {
            level.measure(&[0.0; 480]);
        }
        assert!(!level.is_speaking());
        assert!(level.fraction() < 0.01);
    }
}
