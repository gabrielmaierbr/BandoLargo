//! Relógios diferentes em computadores diferentes: quando a voz foi captada, na hora daqui.

use std::time::Duration;

/// Marcas de tempo da rede têm 32 bits e dão a volta. Descobre há quanto tempo `mark` foi feita,
/// sabendo que hora é agora no computador que a fez.
pub fn age(mark: u64, now: u64, rate: u64) -> Duration {
    let ticks = |nanos: u64| u128::from(nanos) * u128::from(rate) / 1_000_000_000;
    let now = (ticks(now) & 0xFFFF_FFFF) as u32;
    let mark = (mark & 0xFFFF_FFFF) as u32;
    // Relógios quase alinhados podem dar um valor levemente negativo.
    let elapsed = now.wrapping_sub(mark).cast_signed().max(0);
    Duration::from_secs_f64(f64::from(elapsed) / rate as f64)
}

/// Marca de tempo para a rede.
pub fn mark(nanos: u64, rate: u64) -> u64 {
    u64::try_from(u128::from(nanos) * u128::from(rate) / 1_000_000_000).unwrap_or(0)
}

/// Dois relógios se afastam um pouco a cada segundo. Um eco bom de muito tempo atrás já diz menos que
/// um de agora, mesmo um pouco mais lento: a cada tantos nanossegundos, ele perde um de confiança. É
/// o dobro do que computadores comuns se afastam.
const AGING: u64 = 5_000;

/// Diferença entre o relógio do outro lado e o nosso, pelo eco de menor demora.
#[derive(Debug, Default, Clone, Copy)]
pub struct Offset {
    best: Option<Echo>,
}

#[derive(Debug, Clone, Copy)]
struct Echo {
    round_trip: u64,
    difference: i64,
    at: u64,
}

impl Offset {
    /// `sent` e `received` são nossos. `remote` é a hora lida do outro lado no meio do caminho.
    pub fn add(&mut self, sent: u64, remote: u64, received: u64) {
        let round_trip = received.saturating_sub(sent);
        let trust = |best: Echo| best.round_trip + received.saturating_sub(best.at) / AGING;
        if self.best.is_none_or(|best| round_trip <= trust(best)) {
            let difference = remote.wrapping_sub(sent + round_trip / 2).cast_signed();
            self.best = Some(Echo { round_trip, difference, at: received });
        }
    }

    pub fn is_known(&self) -> bool {
        self.best.is_some()
    }

    /// Que hora é lá, quando aqui é `local`.
    pub fn remote(&self, local: u64) -> u64 {
        local.wrapping_add_signed(self.best.map_or(0, |best| best.difference))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn age_survives_wraparound() {
        // 90 kHz em 32 bits dá a volta a cada 13 horas.
        let captured = 47_721_850_000_000_u64;
        let now = captured + 40_000_000;
        let elapsed = age(mark(captured, 90_000), now, 90_000);
        assert!((elapsed.as_secs_f64() - 0.040).abs() < 0.000_1, "{elapsed:?}");
        assert_eq!(age(mark(now, 90_000), captured, 90_000), Duration::ZERO);
    }

    /// Duas horas de chamada, com um relógio 50 milionésimos mais rápido que o outro, o que é comum
    /// entre computadores. No meio, cinco minutos com a internet cheia de um lado só.
    #[test]
    fn offset_follows_clocks_that_drift_apart() {
        const MS: u64 = 1_000_000;
        let there = |local: u64| 7_000_000 * MS + local + local / 20_000;
        let (mut offset, mut worst, mut seed) = (Offset::default(), 0, 7_u64);
        for step in 0..2 * 3600 {
            let sent = step * 1000 * MS;
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            let tremble = (seed >> 33) % 3000 * 1000;
            let is_full = (3600..3900).contains(&step);
            let (go, back) = (20 * MS + tremble + u64::from(is_full) * 150 * MS, 20 * MS);
            offset.add(sent, there(sent + go), sent + go + back);
            let now = sent + go + back;
            worst = worst.max(offset.remote(now).abs_diff(there(now)));
        }
        println!("pior erro: {} ms", worst / MS);
        assert!(worst < 20 * MS, "errou {} ms", worst / MS);
    }

    #[test]
    fn offset_trusts_the_fastest_echo() {
        let mut offset = Offset::default();
        offset.add(1_000, 501_500, 2_000);
        assert_eq!(offset.remote(1_500), 501_500);
        // Eco lento, com o tempo gasto todo na volta: ignorado.
        offset.add(10_000, 510_100, 90_000);
        assert_eq!(offset.remote(1_500), 501_500);
        // O outro computador pode ter ligado depois deste.
        let mut behind = Offset::default();
        behind.add(1_000_000, 400, 1_000_200);
        assert_eq!(behind.remote(1_000_100), 400);
    }
}
