//! Transmissão de uma tela: captura, codifica e entrega cada quadro.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bandolargo_clock as clock;

use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};

use crate::camera::{self, Camera, Tap};
use crate::capture::{Capture, Request};
use crate::encoder::{Encoder, Message, Settings};
use crate::gpu::{adapters, create_device, dedicated_beside_integrated};
use crate::timer::PreciseTimer;
use crate::{
    Broadcast, Codec, Device, Encoded, Region, Result, Screen, Source, Stats, capture, decoder,
};

/// Placa dedicada ao lado de uma integrada. A resposta não muda enquanto o programa roda.
fn dedicated() -> Option<i64> {
    static ADAPTER: OnceLock<Option<i64>> = OnceLock::new();
    *ADAPTER.get_or_init(dedicated_beside_integrated)
}

/// Placa por onde passa todo o vídeo: a dedicada, se houver.
pub fn preferred_adapter() -> Option<i64> {
    dedicated().or_else(|| Some(adapters().ok()?.first()?.0))
}

/// Nomes das placas de vídeo, para escolher uma.
pub fn cards() -> Vec<String> {
    adapters().unwrap_or_default().into_iter().map(|(_, name)| name).collect()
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
    /// Começa no primeiro formato pedido que a placa codificar.
    ///
    /// `on_frame` roda na thread da transmissão.
    pub fn start(wanted: Broadcast, on_frame: impl FnMut(Encoded) + Send + 'static) -> Self {
        let format = Format {
            output: wanted.output(),
            fps: wanted.quality.fps,
            codecs: wanted.codecs,
            bitrate: wanted.bitrate,
            device: wanted.device,
        };
        Self::run(format, Origin::Screen(wanted.source, wanted.region, wanted.mirror), on_frame)
    }

    /// O mesmo, com a imagem da webcam. `None` enquanto ela não abriu.
    pub fn camera(
        camera: &Camera,
        codecs: Vec<Codec>,
        bitrate: u32,
        device: Device,
        on_frame: impl FnMut(Encoded) + Send + 'static,
    ) -> Option<Self> {
        let (output, fps) = (camera.output()?, camera.quality.fps);
        let format = Format { output, fps, codecs, bitrate, device };
        Some(Self::run(format, Origin::Camera(camera.shared.clone()), on_frame))
    }

    fn run(format: Format, origin: Origin, on_frame: impl FnMut(Encoded) + Send + 'static) -> Self {
        let (messages, received) = channel();
        let ended: Arc<Mutex<Option<Option<String>>>> = Arc::default();
        let stats = Arc::default();
        let stopping = Arc::new(AtomicBool::new(false));
        let job = Job { format, origin, messages: messages.clone(), stats: Arc::clone(&stats) };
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

/// Como o vídeo sai.
struct Format {
    output: (u32, u32),
    fps: u32,
    codecs: Vec<Codec>,
    bitrate: u32,
    device: Device,
}

/// De onde a imagem vem.
enum Origin {
    Screen(Source, Option<Region>, Option<Arc<Screen>>),
    Camera(Arc<camera::Shared>),
}

/// A origem já entregando quadros ao codificador.
enum Intake {
    Screen(Capture),
    Camera(Tap),
}

impl Intake {
    const fn device(&self) -> &ID3D11Device {
        match self {
            Self::Screen(capture) => &capture.device,
            Self::Camera(tap) => &tap.device,
        }
    }

    const fn returns(&self) -> &Sender<ID3D11Texture2D> {
        match self {
            Self::Screen(capture) => &capture.returns,
            Self::Camera(tap) => &tap.returns,
        }
    }

    fn stop(self) -> Result<()> {
        match self {
            Self::Screen(capture) => capture.stop(),
            // Descartar já desliga do codificador. A câmera continua.
            Self::Camera(_) => Ok(()),
        }
    }
}

struct Job {
    format: Format,
    origin: Origin,
    messages: Sender<Message>,
    stats: Arc<Mutex<Stats>>,
}

impl Job {
    fn run(self, received: &Receiver<Message>, mut on_frame: impl FnMut(Encoded)) -> Result<()> {
        let _timer = PreciseTimer::start();
        let output = self.format.output;
        let (intake, encoder, codec) = self.open()?;
        let mut meter = (Instant::now(), 0_u32, Duration::ZERO);
        let result = encoder.run(received, self.messages.clone(), intake.returns(), &mut |ready| {
            meter.1 += 1;
            meter.2 += ready.arrived.elapsed();
            if meter.0.elapsed() >= Duration::from_secs(1) {
                #[allow(clippy::cast_precision_loss)]
                let fps = meter.1 as f32 / meter.0.elapsed().as_secs_f32();
                let stats =
                    Stats { size: output, codec: Some(codec), fps, delay: meter.2 / meter.1 };
                *self.stats.lock().unwrap_or_else(PoisonError::into_inner) = stats;
                meter = (Instant::now(), 0, Duration::ZERO);
            }
            let age = clock::nanos(ready.arrived.elapsed());
            let captured_at = clock::now().saturating_sub(age);
            on_frame(Encoded { codec, data: ready.data.into(), captured_at });
            Ok(())
        });
        intake.stop()?;
        result
    }

    /// Placa em que codificar, quando não é a que comanda a tela.
    fn other_card(&self) -> Option<i64> {
        let all = adapters().ok()?;
        let named = match &self.format.device {
            Device::Processor => return None,
            Device::Automatic => None,
            Device::Card(name) => all.iter().find(|(_, other)| other == name),
        };
        match named {
            // A primeira da lista comanda a tela.
            Some((adapter, _)) => Some(*adapter).filter(|adapter| *adapter != all[0].0),
            None => dedicated(),
        }
    }

    /// A placa da tela só entra se a escolhida não codificar, e o processador, por último.
    fn open(&self) -> Result<(Intake, Encoder, Codec)> {
        if let Some(adapter) = self.other_card()
            && let Ok(target) = create_device(Some(adapter))
            && let Ok((encoder, codec)) = self.choose_on(&target.0, false)
        {
            return Ok((self.intake(Some(target))?, encoder, codec));
        }
        let intake = self.intake(None)?;
        // O contexto não é usado: o codificador só precisa do dispositivo.
        match self.choose_on(intake.device(), true) {
            Ok((encoder, codec)) => Ok((intake, encoder, codec)),
            Err(error) => {
                intake.stop()?;
                Err(error)
            }
        }
    }

    fn intake(&self, target: Option<capture::Device>) -> Result<Intake> {
        let (output, fps) = (self.format.output, self.format.fps);
        match &self.origin {
            Origin::Screen(source, region, mirror) => {
                let (region, hertz) = (*region, source.hertz);
                let (source, mirror) = (source.id, mirror.clone());
                let request = Request { source, region, output, fps, hertz, target, mirror };
                Capture::start(request, self.messages.clone()).map(Intake::Screen)
            }
            Origin::Camera(shared) => {
                let device = target.map_or_else(|| create_device(None), Ok)?;
                let tap = Tap::new(shared.clone(), device, (output, fps), self.messages.clone());
                tap.map(Intake::Camera)
            }
        }
    }

    fn choose_on(
        &self,
        device: &ID3D11Device,
        may_use_processor: bool,
    ) -> Result<(Encoder, Codec)> {
        let mut failure = "nenhum formato de vídeo em comum".into();
        let settings = |codec| Settings {
            codec,
            size: self.format.output,
            fps: self.format.fps,
            bitrate: self.format.bitrate,
        };
        let only_processor = self.format.device == Device::Processor;
        let codecs = if only_processor { &[] } else { self.format.codecs.as_slice() };
        for &codec in codecs {
            let settings = settings(codec);
            match Encoder::new(device, settings) {
                Ok(encoder) => return Ok((encoder, codec)),
                Err(error) => failure = error,
            }
        }
        if may_use_processor && self.format.codecs.contains(&Codec::H264) {
            return Ok((Encoder::software(device, &settings(Codec::H264))?, Codec::H264));
        }
        Err(failure)
    }
}
