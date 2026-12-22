//! Entrada e saída de áudio. Cada implementação entrega e pede amostras do mesmo jeito.

pub mod cpal;
#[cfg(windows)]
pub mod wasapi;

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Instantes em nanossegundos, no mesmo relógio para entrada e saída.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    pub now: u64,
    /// Primeira amostra: quando foi captada, ou quando vai sair no fone.
    pub at: u64,
}

/// Recebe amostras intercaladas e a quantidade de canais.
pub type OnInput = Box<dyn FnMut(&[f32], usize, Timing) + Send>;
/// Preenche amostras intercaladas.
pub type OnOutput = Box<dyn FnMut(&mut [f32], usize, Timing) + Send>;

/// Situação do áudio, atualizada pelas threads de som.
#[derive(Debug, Default)]
pub struct Health {
    failed: AtomicBool,
    glitches: AtomicU32,
}

impl Health {
    pub fn fail(&self, error: &dyn std::fmt::Display) {
        eprintln!("falha no áudio: {error}");
        self.failed.store(true, Ordering::Relaxed);
    }

    pub fn has_failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }

    /// Interrupção curta. O áudio continua.
    pub fn glitch(&self) {
        self.glitches.fetch_add(1, Ordering::Relaxed);
    }

    pub fn glitches(&self) -> u32 {
        self.glitches.load(Ordering::Relaxed)
    }
}

/// Mantém o áudio ligado enquanto existir.
pub trait Streams: Send {}
