//! Relógio único da chamada, o mesmo que o áudio do sistema usa.
#![allow(unsafe_code)] // Leitura do contador de desempenho do Windows.

use std::sync::OnceLock;
use std::time::Duration;
#[cfg(not(windows))]
use std::time::Instant;

/// Nanossegundos desde que o computador ligou.
#[cfg(windows)]
pub fn now() -> u64 {
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};

    static FREQUENCY: OnceLock<i64> = OnceLock::new();
    let frequency = *FREQUENCY.get_or_init(|| {
        let mut frequency = 0;
        // SAFETY: escreve em uma variável local. Não falha desde o Windows XP.
        let _ = unsafe { QueryPerformanceFrequency(&raw mut frequency) };
        frequency.max(1)
    });
    let mut ticks = 0;
    // SAFETY: escreve em uma variável local.
    let _ = unsafe { QueryPerformanceCounter(&raw mut ticks) };
    u64::try_from(i128::from(ticks) * 1_000_000_000 / i128::from(frequency)).unwrap_or(0)
}

/// Provisório até a etapa do Linux: conta desde que o programa abriu.
#[cfg(not(windows))]
pub fn now() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    nanos(START.get_or_init(Instant::now).elapsed())
}

pub fn nanos(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_moves_forward_at_the_right_pace() {
        let start = now();
        std::thread::sleep(Duration::from_millis(20));
        let elapsed = now() - start;
        assert!((15_000_000..200_000_000).contains(&elapsed), "{elapsed}");
    }
}
