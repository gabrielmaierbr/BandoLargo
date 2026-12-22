//! Retrato da chamada, atualizado pelas threads e lido pela janela.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use prototipo_video::Codec;

#[derive(Debug, Default)]
pub struct State {
    pub connected: AtomicBool,
    pub ended: AtomicBool,
    pub muted: AtomicBool,
    pub remote_sharing: AtomicBool,
    pub voice_lost: AtomicU32,
    pub voice_received: AtomicU32,
    pub video_frames: AtomicU32,
    pub video_bytes: AtomicU64,
    /// Vezes em que o vídeo recebido precisou de um quadro completo.
    pub video_repairs: AtomicU32,
    round_trip: AtomicU64,
    /// Banda estimada, em bits por segundo.
    bandwidth: AtomicU64,
    details: Mutex<Details>,
}

#[derive(Debug, Default, Clone)]
pub struct Details {
    /// O que os dois lados aceitam, do preferido ao reserva.
    pub codecs: Vec<Codec>,
    pub received: Option<Codec>,
    pub encoder: Option<String>,
    /// Falha ao compartilhar ou mostrar a tela. A voz continua.
    pub screen_error: Option<String>,
    /// Falha que encerrou a chamada.
    pub error: Option<String>,
}

impl State {
    pub fn details(&self) -> Details {
        self.details.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn update(&self, change: impl FnOnce(&mut Details)) {
        change(&mut self.details.lock().unwrap_or_else(PoisonError::into_inner));
    }

    pub fn set_round_trip(&self, nanos: u64) {
        self.round_trip.store(nanos, Ordering::Relaxed);
    }

    pub fn round_trip(&self) -> Duration {
        Duration::from_nanos(self.round_trip.load(Ordering::Relaxed))
    }

    pub fn set_bandwidth(&self, bps: f64) {
        self.bandwidth.store(bps.to_bits(), Ordering::Relaxed);
    }

    pub fn bandwidth(&self) -> f64 {
        f64::from_bits(self.bandwidth.load(Ordering::Relaxed))
    }
}
