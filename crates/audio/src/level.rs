//! Volume da voz, para o medidor e o contorno de quem fala.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock};
use std::time::Instant;

/// Abaixo disto é silêncio ou ruído do ambiente.
const SPEAKING_DB: f32 = -42.0;
const FLOOR_DB: f32 = -60.0;
/// Quanto cai a cada quadro de 10 ms. Assim o contorno não pisca entre as sílabas.
const FALL_DB: f32 = 0.6;
/// Sem som novo por este tempo, em milissegundos, é silêncio. Quem se cala no meio de uma palavra
/// para de mandar, e o último volume ficaria valendo para sempre.
const STALE: u64 = 300;

/// Último volume, em decibéis. Clonar compartilha o mesmo valor.
#[derive(Debug, Clone)]
pub struct Level(Arc<Last>);

#[derive(Debug)]
struct Last {
    db: AtomicU32,
    /// Quando foi medido, em milissegundos desde o começo do programa.
    at: AtomicU64,
}

impl Default for Level {
    fn default() -> Self {
        Self(Arc::new(Last { db: AtomicU32::new(FLOOR_DB.to_bits()), at: AtomicU64::new(0) }))
    }
}

fn now() -> u64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    u64::try_from(START.elapsed().as_millis()).unwrap_or(u64::MAX)
}

impl Level {
    pub(crate) fn measure(&self, samples: &[f32]) {
        #[allow(clippy::cast_precision_loss)]
        let power = samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32;
        let db = (10.0 * power.max(1e-9).log10()).max(FLOOR_DB);
        self.0.db.store(db.max(self.db() - FALL_DB).to_bits(), Ordering::Relaxed);
        self.0.at.store(now(), Ordering::Relaxed);
    }

    pub(crate) fn silence(&self) {
        self.0.db.store(FLOOR_DB.to_bits(), Ordering::Relaxed);
    }

    fn db(&self) -> f32 {
        if now().saturating_sub(self.0.at.load(Ordering::Relaxed)) > STALE {
            return FLOOR_DB;
        }
        f32::from_bits(self.0.db.load(Ordering::Relaxed))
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

    /// Quem se silencia no meio da fala não continua aceso.
    #[test]
    fn goes_out_when_the_sound_stops_coming() {
        let level = Level::default();
        level.measure(&[0.1; 480]);
        assert!(level.is_speaking());
        std::thread::sleep(std::time::Duration::from_millis(STALE + 50));
        assert!(!level.is_speaking() && level.fraction() < 0.01);
    }
}
