//! Relógio único da chamada, o mesmo que o áudio do Windows usa.
#![allow(unsafe_code)]

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

/// Nanossegundos desde que o computador ligou.
pub fn now() -> u64 {
    let mut ticks = 0;
    // SAFETY: escreve em uma variável local.
    let _ = unsafe { QueryPerformanceCounter(&raw mut ticks) };
    from_ticks(ticks)
}

/// Converte uma leitura do contador de desempenho.
pub fn from_ticks(ticks: i64) -> u64 {
    static FREQUENCY: OnceLock<i64> = OnceLock::new();
    let frequency = *FREQUENCY.get_or_init(|| {
        let mut frequency = 0;
        // SAFETY: escreve em uma variável local. Não falha desde o Windows XP.
        let _ = unsafe { QueryPerformanceFrequency(&raw mut frequency) };
        frequency.max(1)
    });
    u64::try_from(i128::from(ticks) * 1_000_000_000 / i128::from(frequency)).unwrap_or(0)
}

/// Converte um instante recente para este relógio.
pub fn at(instant: Instant) -> u64 {
    now().saturating_sub(nanos(instant.elapsed()))
}

pub fn nanos(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
}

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

/// Diferença entre o relógio do outro lado e o nosso, pelo eco de menor demora.
#[derive(Debug, Default, Clone, Copy)]
pub struct Offset {
    best: Option<(u64, i64)>,
}

impl Offset {
    /// `sent` e `received` são nossos. `remote` é a hora lida do outro lado no meio do caminho.
    pub fn add(&mut self, sent: u64, remote: u64, received: u64) {
        let round_trip = received.saturating_sub(sent);
        if self.best.is_none_or(|(best, _)| round_trip <= best) {
            let middle = sent + round_trip / 2;
            self.best = Some((round_trip, remote.wrapping_sub(middle).cast_signed()));
        }
    }

    pub fn is_known(&self) -> bool {
        self.best.is_some()
    }

    /// Que hora é lá, quando aqui é `local`.
    pub fn remote(&self, local: u64) -> u64 {
        local.wrapping_add_signed(self.best.map_or(0, |(_, offset)| offset))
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
