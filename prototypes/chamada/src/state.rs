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
    /// Quadros da própria tela perdidos porque o codificador não acompanhou.
    pub frames_skipped: AtomicU32,
    pub frames_sent: AtomicU32,
    encoding_nanos: AtomicU64,
    waiting_nanos: AtomicU64,
    held: AtomicU64,
    monitor_hertz: AtomicU32,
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
    /// Codificador em uso agora.
    pub encoder: Option<String>,
    /// Último codificador usado, com os ajustes que recusou. Fica para o resumo.
    pub used: Option<String>,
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

    /// Conta um quadro codificado, o tempo desde a captura e a parte que foi só espera.
    pub fn sent_frame(&self, took: Duration, waited: Duration, held: usize) {
        self.frames_sent.fetch_add(1, Ordering::Relaxed);
        let nanos = |time: Duration| u64::try_from(time.as_nanos()).unwrap_or(0);
        self.encoding_nanos.fetch_add(nanos(took), Ordering::Relaxed);
        self.waiting_nanos.fetch_add(nanos(waited), Ordering::Relaxed);
        self.held.fetch_add(held as u64, Ordering::Relaxed);
    }

    /// Tempo médio da captura até o quadro codificado.
    pub fn encoding_time(&self) -> Duration {
        self.per_frame(&self.encoding_nanos)
    }

    /// Quanto desse tempo foi esperando o codificador aceitar o quadro.
    pub fn waiting_time(&self) -> Duration {
        self.per_frame(&self.waiting_nanos)
    }

    /// Quantos quadros mais novos o codificador segurava, em média, ao entregar cada um.
    #[allow(clippy::cast_precision_loss)]
    pub fn held_frames(&self) -> f64 {
        let frames = self.frames_sent.load(Ordering::Relaxed).max(1);
        self.held.load(Ordering::Relaxed) as f64 / f64::from(frames)
    }

    fn per_frame(&self, total: &AtomicU64) -> Duration {
        let frames = u64::from(self.frames_sent.load(Ordering::Relaxed)).max(1);
        Duration::from_nanos(total.load(Ordering::Relaxed) / frames)
    }

    pub fn set_monitor_hertz(&self, hertz: u32) {
        self.monitor_hertz.store(hertz, Ordering::Relaxed);
    }

    pub fn monitor_hertz(&self) -> u32 {
        self.monitor_hertz.load(Ordering::Relaxed)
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
