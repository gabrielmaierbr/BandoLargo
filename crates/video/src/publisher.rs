//! Transmissão de uma tela: captura, codifica e entrega cada quadro.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bandolargo_clock as clock;

use crate::capture::{Capture, Device, Request, area_of};
use crate::encoder::{Encoder, Message, Settings};
use crate::gpu::{adapters, create_device, dedicated_beside_integrated};
use crate::timer::PreciseTimer;
use crate::{Codec, Encoded, Quality, Region, Result, Source, Stats, decoder};

/// Placa dedicada ao lado de uma integrada. A resposta não muda enquanto o programa roda.
fn dedicated() -> Option<i64> {
    static ADAPTER: OnceLock<Option<i64>> = OnceLock::new();
    *ADAPTER.get_or_init(dedicated_beside_integrated)
}

/// Placa por onde passa todo o vídeo: a dedicada, se houver.
pub fn preferred_adapter() -> Option<i64> {
    dedicated().or_else(|| adapters().ok()?.into_iter().next())
}

/// Formatos que este computador consegue mostrar, do preferido ao reserva.
pub fn playable() -> Vec<Codec> {
    static CODECS: OnceLock<Vec<Codec>> = OnceLock::new();
    CODECS
        .get_or_init(|| {
            // A janela é desenhada pela placa mais forte, que é também a que decodifica.
            let Ok((device, _)) = create_device(dedicated()) else { return Vec::new() };
            let mut codecs = vec![Codec::Av1, Codec::H264];
            codecs.retain(|codec| decoder::supports(&device, *codec));
            codecs
        })
        .clone()
}

/// Transmissão em andamento. Descartar encerra.
pub struct Publisher {
    messages: Sender<Message>,
    thread: Option<JoinHandle<()>>,
    /// Acabou por falha ou porque a fonte sumiu.
    ended: Arc<Mutex<Option<Option<String>>>>,
    stats: Arc<Mutex<Stats>>,
    stopping: Arc<AtomicBool>,
}

impl Publisher {
    /// Começa no primeiro formato de `codecs` que a placa codificar.
    ///
    /// `bitrate` em bits por segundo. `on_frame` roda na thread da transmissão.
    pub fn start(
        source: &Source,
        region: Option<Region>,
        quality: Quality,
        codecs: Vec<Codec>,
        bitrate: u32,
        on_frame: impl FnMut(Encoded) + Send + 'static,
    ) -> Self {
        let (messages, received) = channel();
        let ended: Arc<Mutex<Option<Option<String>>>> = Arc::default();
        let stats = Arc::default();
        let stopping = Arc::new(AtomicBool::new(false));
        let job = Job {
            source: source.clone(),
            region,
            quality,
            codecs,
            bitrate,
            messages: messages.clone(),
            stats: Arc::clone(&stats),
        };
        let (end, stop) = (Arc::clone(&ended), stopping.clone());
        let thread = thread::spawn(move || {
            let result = job.run(&received, on_frame);
            if !stop.load(Ordering::Relaxed) {
                let reason = result.err().map(|error| error.to_string());
                *end.lock().unwrap_or_else(PoisonError::into_inner) = Some(reason);
            }
        });
        Self { messages, thread: Some(thread), ended, stats, stopping }
    }

    /// Novo teto, em bits por segundo.
    pub fn set_bitrate(&self, bitrate: u32) {
        let _ = self.messages.send(Message::Bitrate(bitrate));
    }

    /// Alguém precisa de uma imagem completa para começar.
    pub fn request_keyframe(&self) {
        let _ = self.messages.send(Message::Keyframe);
    }

    /// `Some(None)` quando a fonte sumiu, `Some(Some(motivo))` quando falhou.
    pub fn ended(&self) -> Option<Option<String>> {
        self.ended.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn stats(&self) -> Stats {
        *self.stats.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Publisher {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Relaxed);
        let _ = self.messages.send(Message::End);
        if let Some(thread) = self.thread.take() {
            // Encerrar o codificador leva um instante. Quem descarta não espera.
            thread::spawn(move || thread.join());
        }
    }
}

struct Job {
    source: Source,
    region: Option<Region>,
    quality: Quality,
    codecs: Vec<Codec>,
    bitrate: u32,
    messages: Sender<Message>,
    stats: Arc<Mutex<Stats>>,
}

impl Job {
    fn run(self, received: &Receiver<Message>, mut on_frame: impl FnMut(Encoded)) -> Result<()> {
        let _timer = PreciseTimer::start();
        let area = area_of(self.region, self.source.size);
        let output = self.quality.output((area.width, area.height));
        let (capture, encoder, codec) = self.open(output)?;
        let mut meter = (Instant::now(), 0_u32, Duration::ZERO);
        let result = encoder.run(received, self.messages.clone(), &capture.returns, &mut |ready| {
            meter.1 += 1;
            meter.2 += ready.arrived.elapsed();
            if meter.0.elapsed() >= Duration::from_secs(1) {
                #[allow(clippy::cast_precision_loss)]
                let fps = meter.1 as f32 / meter.0.elapsed().as_secs_f32();
                let stats = Stats { size: output, fps, delay: meter.2 / meter.1 };
                *self.stats.lock().unwrap_or_else(PoisonError::into_inner) = stats;
                meter = (Instant::now(), 0, Duration::ZERO);
            }
            let age = clock::nanos(ready.arrived.elapsed());
            let captured_at = clock::now().saturating_sub(age);
            on_frame(Encoded { codec, data: ready.data.into(), captured_at });
            Ok(())
        });
        capture.stop()?;
        result
    }

    /// Usa sempre a placa dedicada, se houver. A da tela só entra se a dedicada não codificar.
    fn open(&self, output: (u32, u32)) -> Result<(Capture, Encoder, Codec)> {
        if let Some(adapter) = dedicated()
            && let Ok(target) = create_device(Some(adapter))
            && let Ok((encoder, codec)) = self.choose(&target, output)
        {
            return Ok((self.capture(output, Some(target))?, encoder, codec));
        }
        let capture = self.capture(output, None)?;
        // O contexto não é usado: o codificador só precisa do dispositivo.
        match self.choose_on(&capture.device, output) {
            Ok((encoder, codec)) => Ok((capture, encoder, codec)),
            Err(error) => {
                capture.stop()?;
                Err(error)
            }
        }
    }

    fn capture(&self, output: (u32, u32), target: Option<Device>) -> Result<Capture> {
        let request = Request {
            source: self.source.id,
            region: self.region,
            output,
            fps: self.quality.fps,
            hertz: self.source.hertz,
            target,
        };
        Capture::start(request, self.messages.clone())
    }

    fn choose(&self, target: &Device, output: (u32, u32)) -> Result<(Encoder, Codec)> {
        self.choose_on(&target.0, output)
    }

    fn choose_on(
        &self,
        device: &windows::Win32::Graphics::Direct3D11::ID3D11Device,
        output: (u32, u32),
    ) -> Result<(Encoder, Codec)> {
        let mut failure = "nenhum formato de vídeo em comum".into();
        for &codec in &self.codecs {
            let settings =
                Settings { codec, size: output, fps: self.quality.fps, bitrate: self.bitrate };
            match Encoder::new(device, settings) {
                Ok(encoder) => return Ok((encoder, codec)),
                Err(error) => failure = error,
            }
        }
        Err(failure)
    }
}
