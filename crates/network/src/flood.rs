//! Limite do que se aceita de cada pessoa. Um programa adulterado pode mandar sem parar, só para o
//! computador dos outros não dar conta de abrir tudo.

use std::time::Instant;

/// Deixa passar até `rate` por segundo, com folga para o que a internet entrega de uma vez.
#[derive(Debug)]
pub struct Flood {
    rate: f64,
    burst: f64,
    left: f64,
    since: Instant,
}

impl Flood {
    pub const fn new(rate: f64, burst: f64, now: Instant) -> Self {
        Self { rate, burst, left: burst, since: now }
    }

    /// Falso quando já passou da conta: o que chegou não deve nem ser aberto.
    pub fn allows(&mut self, now: Instant) -> bool {
        let passed = now.saturating_duration_since(self.since).as_secs_f64();
        self.left = passed.mul_add(self.rate, self.left).min(self.burst);
        self.since = now;
        let has_room = self.left >= 1.0;
        if has_room {
            self.left -= 1.0;
        }
        has_room
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn a_voice_passes_and_a_flood_does_not() {
        let start = Instant::now();
        let mut voice = Flood::new(150.0, 300.0, start);
        // Uma hora de voz, cem por segundo, com um tranco da rede de dois segundos.
        let normal = (0..360_000_u32).all(|packet| {
            let at = if (5_000..5_200).contains(&packet) { 5_200 } else { packet };
            voice.allows(start + Duration::from_millis(10) * at)
        });
        assert!(normal);
        let now = start + Duration::from_secs(4_000);
        let passed = (0..100_000_u32)
            .filter(|packet| voice.allows(now + Duration::from_micros(10) * *packet))
            .count();
        assert!((300..=460).contains(&passed), "{passed}");
    }
}
