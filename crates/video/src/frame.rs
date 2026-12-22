//! Última imagem recebida, entre quem decodifica e a janela.

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Instant;

use crate::Stats;
#[cfg(windows)]
pub use crate::texture::SharedTexture;

#[cfg(not(windows))]
#[derive(Debug)]
pub struct SharedTexture {
    pub id: u64,
}

/// Imagem na placa de vídeo. Enquanto este `Arc` existir, ninguém a reutiliza.
#[derive(Debug)]
pub struct Frame {
    pub size: (u32, u32),
    pub texture: Arc<SharedTexture>,
    /// Quando foi captada, no relógio deste computador.
    pub captured_at: u64,
}

#[derive(Debug, Default)]
struct Meter {
    since: Option<Instant>,
    count: u32,
    stats: Stats,
}

/// Uma tela que se assiste. Guarda só o quadro mais novo.
#[derive(Debug)]
pub struct Screen {
    /// Único no programa, para a janela separar uma tela da outra.
    pub id: u64,
    latest: Mutex<Option<Arc<Frame>>>,
    meter: Mutex<Meter>,
    failure: Mutex<Option<String>>,
}

/// Placa que desenha a janela. Zero enquanto não se sabe.
static WINDOW_ADAPTER: AtomicI64 = AtomicI64::new(0);

/// Chamada a cada imagem nova.
static ON_PUBLISH: OnceLock<fn()> = OnceLock::new();

impl Default for Screen {
    fn default() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        Self { id, latest: Mutex::default(), meter: Mutex::default(), failure: Mutex::default() }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Screen {
    pub fn latest(&self) -> Option<Arc<Frame>> {
        lock(&self.latest).clone()
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn publish(&self, frame: Frame, delay: std::time::Duration) {
        let mut meter = lock(&self.meter);
        let since = *meter.since.get_or_insert_with(Instant::now);
        meter.count += 1;
        meter.stats.size = frame.size;
        let elapsed = since.elapsed().as_secs_f32();
        if elapsed >= 1.0 {
            #[allow(clippy::cast_precision_loss)]
            let fps = meter.count as f32 / elapsed;
            (meter.stats.fps, meter.stats.delay) = (fps, delay);
            (meter.since, meter.count) = (Some(Instant::now()), 0);
        }
        drop(meter);
        *lock(&self.failure) = None;
        *lock(&self.latest) = Some(Arc::new(frame));
        if let Some(notify) = ON_PUBLISH.get() {
            notify();
        }
    }

    /// Por que a última imagem não apareceu.
    pub fn failure(&self) -> Option<String> {
        lock(&self.failure).clone()
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn fail(&self, reason: String) {
        *lock(&self.failure) = Some(reason);
    }

    pub fn stats(&self) -> Stats {
        let meter = lock(&self.meter);
        let mut stats = meter.stats;
        // Tela parada não gera quadros novos.
        if meter.since.is_some_and(|since| since.elapsed().as_secs_f32() > 2.0) {
            stats.fps = 0.0;
        }
        stats
    }

    /// Avisa a janela de que há imagem nova. Vale a primeira.
    pub fn on_publish(notify: fn()) {
        let _ = ON_PUBLISH.set(notify);
    }

    /// Quem recebe precisa decodificar na mesma placa que desenha a janela.
    pub fn set_window_adapter(luid: i64) {
        WINDOW_ADAPTER.store(luid, Ordering::Relaxed);
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    pub(crate) fn window_adapter() -> Option<i64> {
        Some(WINDOW_ADAPTER.load(Ordering::Relaxed)).filter(|luid| *luid != 0)
    }
}
