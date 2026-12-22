//! Último quadro capturado e medições, compartilhados entre captura e janela.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

#[cfg(windows)]
use crate::gpu::SharedTexture;

#[derive(Debug)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub pixels: Pixels,
    pub arrived: Instant,
}

/// Pixels BGRA de 8 bits, no lugar onde a captura os deixou.
#[derive(Debug)]
pub enum Pixels {
    /// Cópia na memória, com o preenchimento de linha original.
    #[cfg_attr(not(windows), allow(dead_code))]
    Memory { row_pitch: u32, bytes: Vec<u8> },
    /// Textura na placa de vídeo. Enquanto este `Arc` existir, a captura não a reutiliza.
    #[cfg(windows)]
    Gpu(Arc<SharedTexture>),
}

/// Totais desde o início da captura.
#[derive(Debug, Default, Clone, Copy)]
pub struct Totals {
    pub captured: u32,
    pub displayed: u32,
    pub copy: Duration,
    pub upload: Duration,
    pub total: Duration,
}

/// Médias entre duas leituras de [`Totals`].
#[derive(Debug, Default, Clone, Copy)]
pub struct Rates {
    pub captured_fps: f64,
    pub displayed_fps: f64,
    pub copy_ms: f64,
    pub upload_ms: f64,
    pub total_ms: f64,
}

impl Rates {
    pub fn between(before: Totals, after: Totals, elapsed: Duration) -> Self {
        let seconds = elapsed.as_secs_f64().max(f64::EPSILON);
        let captured = f64::from(after.captured - before.captured);
        let displayed = f64::from(after.displayed - before.displayed);
        let mean_ms = |a: Duration, b: Duration, count: f64| {
            if count == 0.0 { 0.0 } else { (b - a).as_secs_f64() * 1000.0 / count }
        };
        Self {
            captured_fps: captured / seconds,
            displayed_fps: displayed / seconds,
            copy_ms: mean_ms(before.copy, after.copy, captured),
            upload_ms: mean_ms(before.upload, after.upload, displayed),
            total_ms: mean_ms(before.total, after.total, displayed),
        }
    }
}

/// Guarda só o quadro mais novo. Quadros atrasados são descartados.
#[derive(Debug, Default)]
pub struct Shared {
    latest: Mutex<Option<Arc<Frame>>>,
    totals: Mutex<Totals>,
    gpu_rejected: AtomicBool,
    adapter: OnceLock<i64>,
}

impl Shared {
    pub fn latest(&self) -> Option<Arc<Frame>> {
        lock(&self.latest).clone()
    }

    pub fn totals(&self) -> Totals {
        *lock(&self.totals)
    }

    /// Publica um quadro e devolve o buffer do anterior, se ninguém mais o usa.
    pub fn publish(&self, frame: Frame, copy: Duration) -> Option<Vec<u8>> {
        let previous = lock(&self.latest).replace(Arc::new(frame));
        let mut totals = lock(&self.totals);
        totals.captured += 1;
        totals.copy += copy;
        drop(totals);
        match previous.and_then(Arc::into_inner)?.pixels {
            Pixels::Memory { bytes, .. } => Some(bytes),
            #[cfg(windows)]
            Pixels::Gpu(_) => None,
        }
    }

    /// A janela não conseguiu abrir a textura. A captura passa a copiar pela memória.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn reject_gpu(&self) {
        self.gpu_rejected.store(true, Ordering::Relaxed);
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn is_gpu_rejected(&self) -> bool {
        self.gpu_rejected.load(Ordering::Relaxed)
    }

    /// Placa que desenha a janela. Quem produz quadros deve usar a mesma.
    pub fn adapter(&self) -> Option<i64> {
        self.adapter.get().copied()
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn set_adapter(&self, luid: i64) {
        let _ = self.adapter.set(luid);
    }

    pub fn record_display(&self, upload: Duration, total: Duration) {
        let mut totals = lock(&self.totals);
        totals.displayed += 1;
        totals.upload += upload;
        totals.total += total;
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(width: u32) -> Frame {
        let pixels = Pixels::Memory { row_pitch: 4, bytes: vec![0; 4] };
        Frame { width, height: 1, pixels, arrived: Instant::now() }
    }

    #[test]
    fn keeps_only_newest_and_recycles_buffer() {
        let shared = Shared::default();
        assert!(shared.publish(frame(1), Duration::ZERO).is_none());
        assert!(shared.publish(frame(2), Duration::ZERO).is_some());
        let in_use = shared.latest();
        assert!(shared.publish(frame(3), Duration::ZERO).is_none());
        assert_eq!(in_use.unwrap().width, 2);
        assert_eq!(shared.latest().unwrap().width, 3);
    }

    #[test]
    fn rates_are_means_of_the_interval() {
        let before = Totals { captured: 10, copy: Duration::from_millis(100), ..Totals::default() };
        let after = Totals { captured: 40, copy: Duration::from_millis(160), ..Totals::default() };
        let rates = Rates::between(before, after, Duration::from_millis(500));
        assert!((rates.captured_fps - 60.0).abs() < 1e-9);
        assert!((rates.copy_ms - 2.0).abs() < 1e-9);
        assert!(rates.upload_ms.abs() < 1e-9);
    }
}
