//! Transmissão de uma tela: captura, codifica e entrega cada quadro.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bandolargo_clock as clock;

use windows::Win32::Graphics::Direct3D11::ID3D11Device;

use crate::camera::{self, Camera, Tap};
use crate::capture::{Capture, Request};
use crate::encoder::{Encoder, Message, Picture, Settings, at};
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

/// Por onde a imagem passa, do caminho mais rápido ao que funciona em qualquer computador.
///
/// Placas antigas aceitam abrir e falham depois, cada uma em um ponto.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Way {
    /// A placa converte e codifica.
    Card,
    /// A placa converte, e o processador codifica.
    Mixed,
    /// O processador faz tudo.
    Memory,
}

/// O caminho que já funcionou neste computador, para a próxima transmissão não tropeçar de novo.
static PROVEN: AtomicU8 = AtomicU8::new(0);

impl Way {
    fn first(device: &Device) -> Self {
        let proven = match PROVEN.load(Ordering::Relaxed) {
            0 => Self::Card,
            1 => Self::Mixed,
            _ => Self::Memory,
        };
        if *device == Device::Processor { proven.max(Self::Mixed) } else { proven }
    }

    const fn next(self) -> Option<Self> {
        match self {
            Self::Card => Some(Self::Mixed),
            Self::Mixed => Some(Self::Memory),
            Self::Memory => None,
        }
    }
}

/// Quem falha depois disto funcionava: vale repetir o mesmo caminho, algumas vezes.
const HEALTHY: Duration = Duration::from_secs(10);
const REPEATS: u32 = 3;
/// Quando o processador assume sem a pessoa ter pedido, sobra mais dele para o resto.
const SPARING_FPS: u32 = 30;

/// O que a transmissão recebe de fora. Cada tentativa tem a própria fila, para nada da anterior
/// chegar à seguinte.
struct Control {
    messages: Mutex<Sender<Message>>,
    bitrate: AtomicU32,
    stopping: AtomicBool,
}

impl Control {
    fn send(&self, message: Message) {
        let _ = self.messages.lock().unwrap_or_else(PoisonError::into_inner).send(message);
    }
}

/// Transmissões que ainda usam a placa.
static RUNNING: AtomicU32 = AtomicU32::new(0);

struct Running;

impl Drop for Running {
    fn drop(&mut self) {
        RUNNING.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Espera as transmissões descartadas largarem a placa. Com ela ocupada por um jogo, um programa que
/// sai no meio disso pode ficar preso, sem fechar.
pub fn settle(limit: Duration) {
    let until = Instant::now() + limit;
    while RUNNING.load(Ordering::SeqCst) > 0 && Instant::now() < until {
        thread::sleep(Duration::from_millis(10));
    }
}

/// Transmissão em andamento. Descartar encerra.
pub struct Publisher {
    control: Arc<Control>,
    thread: Option<JoinHandle<()>>,
    /// Acabou por falha ou porque a fonte sumiu.
    ended: Arc<Mutex<Option<Option<String>>>>,
    stats: Arc<Mutex<Stats>>,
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
        let ended: Arc<Mutex<Option<Option<String>>>> = Arc::default();
        let stats = Arc::default();
        let control = Arc::new(Control {
            messages: Mutex::new(channel().0),
            bitrate: AtomicU32::new(format.bitrate),
            stopping: AtomicBool::new(false),
        });
        let job = Job { format, origin, control: control.clone(), stats: Arc::clone(&stats) };
        let end = Arc::clone(&ended);
        RUNNING.fetch_add(1, Ordering::SeqCst);
        let thread = thread::spawn(move || {
            let _running = Running;
            let result = job.run(on_frame);
            if !job.is_stopping() {
                let reason = result.err().map(|error| error.to_string());
                *end.lock().unwrap_or_else(PoisonError::into_inner) = Some(reason);
            }
        });
        Self { control, thread: Some(thread), ended, stats }
    }

    /// Novo teto, em bits por segundo.
    pub fn set_bitrate(&self, bitrate: u32) {
        self.control.bitrate.store(bitrate, Ordering::Relaxed);
        self.control.send(Message::Bitrate(bitrate));
    }

    /// Alguém precisa de uma imagem completa para começar.
    pub fn request_keyframe(&self) {
        self.control.send(Message::Keyframe);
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
        // Nesta ordem: ou a tentativa que começa agora vê o sinal, ou recebe a mensagem.
        self.control.stopping.store(true, Ordering::SeqCst);
        self.control.send(Message::End);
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

    const fn returns(&self) -> &Sender<Picture> {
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
    control: Arc<Control>,
    stats: Arc<Mutex<Stats>>,
}

impl Job {
    fn is_stopping(&self) -> bool {
        self.control.stopping.load(Ordering::SeqCst)
    }

    fn run(&self, mut on_frame: impl FnMut(Encoded)) -> Result<()> {
        let _timer = PreciseTimer::start();
        let mut way = Way::first(&self.format.device);
        let (mut repeats, mut first) = (0, None);
        loop {
            let started = Instant::now();
            let Err(error) = self.attempt(way, &mut on_frame) else { return Ok(()) };
            if self.is_stopping() {
                return Ok(());
            }
            if started.elapsed() > HEALTHY && repeats < REPEATS {
                repeats += 1;
                continue;
            }
            // A primeira falha costuma ser a que explica o problema.
            let first = first.get_or_insert_with(|| error.to_string());
            match way.next() {
                Some(next) => way = next,
                None => return Err(std::mem::take(first).into()),
            }
        }
    }

    /// Uma transmissão inteira por este caminho.
    fn attempt(&self, way: Way, on_frame: &mut impl FnMut(Encoded)) -> Result<()> {
        let (messages, received) = channel();
        *self.control.messages.lock().unwrap_or_else(PoisonError::into_inner) = messages.clone();
        if self.is_stopping() {
            return Ok(());
        }
        let output = self.format.output;
        let (intake, encoder, codec) = self.open(way, &messages)?;
        let mut meter = (Instant::now(), 0_u32, Duration::ZERO);
        let result = encoder.run(&received, messages, intake.returns(), &mut |ready| {
            // Escolhido pela pessoa, o processador não diz nada sobre a placa.
            if self.format.device != Device::Processor {
                PROVEN.fetch_max(way as u8, Ordering::Relaxed);
            }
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
        // O motivo da falha vale mais que o de não conseguir parar.
        let stopped = intake.stop();
        result.and(stopped)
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

    fn settings(&self, codec: Codec, way: Way) -> Settings {
        let bitrate = self.control.bitrate.load(Ordering::Relaxed);
        Settings { codec, size: self.format.output, fps: self.fps(way), bitrate }
    }

    fn fps(&self, way: Way) -> u32 {
        let is_forced = way > Way::Card && self.format.device != Device::Processor;
        if is_forced { self.format.fps.min(SPARING_FPS) } else { self.format.fps }
    }

    /// A placa da tela só entra se a escolhida não codificar, e o processador, por último.
    fn open(&self, way: Way, messages: &Sender<Message>) -> Result<(Intake, Encoder, Codec)> {
        if way == Way::Card
            && let Some(adapter) = self.other_card()
            && let Ok(target) = create_device(Some(adapter))
            && let Ok((encoder, codec)) = self.choose_on(&target.0, false)
        {
            return Ok((self.intake(way, Some(target), messages)?, encoder, codec));
        }
        let intake = self.intake(way, None, messages)?;
        let chosen = match way {
            // O contexto não é usado: o codificador só precisa do dispositivo.
            Way::Card => self.choose_on(intake.device(), true),
            Way::Mixed => self.by_processor(Some(intake.device()), way),
            Way::Memory => self.by_processor(None, way),
        };
        match chosen {
            Ok((encoder, codec)) => Ok((intake, encoder, codec)),
            Err(error) => {
                let _ = intake.stop();
                Err(error)
            }
        }
    }

    fn intake(
        &self,
        way: Way,
        target: Option<capture::Device>,
        messages: &Sender<Message>,
    ) -> Result<Intake> {
        let (output, fps, is_plain) = (self.format.output, self.fps(way), way == Way::Memory);
        match &self.origin {
            Origin::Screen(source, region, mirror) => {
                let (region, hertz) = (*region, source.hertz);
                let (source, mirror) = (source.id, mirror.clone());
                let request =
                    Request { source, region, output, fps, hertz, target, is_plain, mirror };
                Capture::start(request, messages.clone()).map(Intake::Screen)
            }
            Origin::Camera(shared) => {
                let device = target.map_or_else(|| create_device(None), Ok);
                let device = device.map_err(at("abrir a placa"))?;
                let format = (output, fps);
                let tap = Tap::new(shared.clone(), device, format, is_plain, messages.clone());
                tap.map(Intake::Camera)
            }
        }
    }

    /// Todo programa mostra H.264, mesmo quando a pessoa prefere outro.
    fn by_processor(&self, device: Option<&ID3D11Device>, way: Way) -> Result<(Encoder, Codec)> {
        let settings = self.settings(Codec::H264, way);
        Ok((Encoder::software(device, &settings)?, Codec::H264))
    }

    fn choose_on(
        &self,
        device: &ID3D11Device,
        may_use_processor: bool,
    ) -> Result<(Encoder, Codec)> {
        let mut failure = "nenhum formato de vídeo em comum".into();
        for &codec in &self.format.codecs {
            match Encoder::new(device, self.settings(codec, Way::Card)) {
                Ok(encoder) => return Ok((encoder, codec)),
                Err(error) => failure = error,
            }
        }
        if may_use_processor && self.format.codecs.contains(&Codec::H264) {
            return self.by_processor(Some(device), Way::Card);
        }
        Err(failure)
    }
}
