//! Transmissão de uma tela ou câmera: recebe, codifica e entrega cada quadro.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bandolargo_clock as clock;

use super::camera::Camera;
use super::cast::Cast;
use super::codec::Encoder;
use super::picks;
use super::picture::{Planar, Raw, Scaler};
use crate::pace::{Decision, Pacer};
use crate::{Broadcast, Codec, Device, Encoded, Region, Result, Stats};

/// Uma sendo codificada, na fila, segurada, guardada e uma de folga.
const PICTURES: usize = 5;

/// Imagem pronta para codificar, e quando chegou.
struct Picture {
    planar: Planar,
    arrived: Instant,
}

enum Message {
    Picture(Picture),
    /// Só vale se nenhuma outra chegar até o instante dado.
    Late(Picture, Instant),
    Bitrate(u32),
    Keyframe,
    End,
}

/// Leva as imagens captadas ao codificador, no tamanho e no ritmo certos. Descartar avisa que
/// acabaram.
pub struct Intake {
    messages: Sender<Message>,
    returned: Receiver<Planar>,
    created: usize,
    output: (u32, u32),
    region: Option<Region>,
    pacer: Pacer,
    scaler: Scaler,
}

impl Drop for Intake {
    fn drop(&mut self) {
        let _ = self.messages.send(Message::End);
    }
}

impl Intake {
    fn new(
        messages: Sender<Message>,
        (output, fps): ((u32, u32), u32),
        region: Option<Region>,
    ) -> (Self, Sender<Planar>) {
        let (returns, returned) = channel();
        let (pacer, scaler) = (Pacer::new(fps), Scaler::default());
        (Self { messages, returned, created: 0, output, region, pacer, scaler }, returns)
    }

    pub fn push(&mut self, raw: Raw<'_>) {
        let arrived = Instant::now();
        let mut planar = match self.returned.try_recv() {
            Ok(planar) => planar,
            Err(_) if self.created < PICTURES => {
                self.created += 1;
                Planar::new(self.output)
            }
            // O codificador está atrasado: melhor perder esta.
            Err(_) => return,
        };
        if self.scaler.convert(raw, self.region, &mut planar).is_err() {
            // A memória volta a ser criada quando precisar.
            self.created -= 1;
            return;
        }
        let picture = Picture { planar, arrived };
        let _ = self.messages.send(match self.pacer.decide(arrived) {
            Decision::Send => Message::Picture(picture),
            Decision::HoldUntil(until) => Message::Late(picture, until),
        });
    }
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

/// Como o vídeo sai.
struct Format {
    output: (u32, u32),
    fps: u32,
    codecs: Vec<Codec>,
    bitrate: u32,
}

impl Publisher {
    /// `on_frame` roda na thread da transmissão.
    pub fn start(wanted: Broadcast, on_frame: impl FnMut(Encoded) + Send + 'static) -> Self {
        let format = Format {
            output: wanted.output(),
            fps: wanted.quality.fps,
            codecs: wanted.codecs,
            bitrate: wanted.bitrate,
        };
        let (id, region, fps) = (wanted.source.id, wanted.region, format.fps);
        let open = move |mut intake: Intake| {
            let origin = picks::origin(id).ok_or("o sistema não mostra mais esta fonte")?;
            let mut size = (0, 0);
            Ok(Some(Cast::start(origin, fps, move |raw| {
                if size != raw.size {
                    size = raw.size;
                    picks::set_size(id, size);
                }
                intake.push(raw);
            })))
        };
        Self::run(format, region, open, on_frame)
    }

    /// O mesmo, com a imagem da webcam. `None` enquanto ela não abriu.
    pub fn camera(
        camera: &Camera,
        codecs: Vec<Codec>,
        bitrate: u32,
        _: Device,
        on_frame: impl FnMut(Encoded) + Send + 'static,
    ) -> Option<Self> {
        let format = Format { output: camera.output()?, fps: camera.quality.fps, codecs, bitrate };
        let shared = camera.shared.clone();
        let open = move |intake| {
            shared.connect(intake);
            Ok(None)
        };
        Some(Self::run(format, None, open, on_frame))
    }

    fn run(
        format: Format,
        region: Option<Region>,
        open: impl FnOnce(Intake) -> Result<Option<Cast>> + Send + 'static,
        on_frame: impl FnMut(Encoded) + Send + 'static,
    ) -> Self {
        let (messages, received) = channel();
        let ended: Arc<Mutex<Option<Option<String>>>> = Arc::default();
        let stats = Arc::<Mutex<Stats>>::default();
        let stopping = Arc::new(AtomicBool::new(false));
        let (intake, returns) = Intake::new(messages.clone(), (format.output, format.fps), region);
        let (end, stop, measures) = (ended.clone(), stopping.clone(), stats.clone());
        let thread = thread::spawn(move || {
            let result = open(intake).and_then(|cast| {
                let result = encode(&format, &received, &returns, &measures, on_frame);
                drop(cast);
                result
            });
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
    #[allow(clippy::option_option)]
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
            // Encerrar leva um instante. Quem descarta não espera.
            thread::spawn(move || thread.join());
        }
    }
}

/// O próximo aviso. Uma imagem segurada vira a próxima se o prazo dela passar.
fn next(
    received: &Receiver<Message>,
    held: &mut Option<(Picture, Instant)>,
    returns: &Sender<Planar>,
) -> Option<Message> {
    loop {
        let message = match held {
            None => received.recv().ok()?,
            Some((_, until)) => {
                match received.recv_timeout(until.saturating_duration_since(Instant::now())) {
                    Ok(message) => message,
                    Err(RecvTimeoutError::Disconnected) => return None,
                    Err(RecvTimeoutError::Timeout) => {
                        return held.take().map(|(picture, _)| Message::Picture(picture));
                    }
                }
            }
        };
        let is_picture = matches!(message, Message::Picture(_) | Message::Late(..));
        if is_picture && let Some((old, _)) = held.take() {
            let _ = returns.send(old.planar);
        }
        match message {
            Message::Late(picture, until) => *held = Some((picture, until)),
            message => return Some(message),
        }
    }
}

fn encode(
    format: &Format,
    received: &Receiver<Message>,
    returns: &Sender<Planar>,
    stats: &Mutex<Stats>,
    mut on_frame: impl FnMut(Encoded),
) -> Result<()> {
    if !format.codecs.contains(&Codec::H264) {
        return Err("nenhum formato de vídeo em comum".into());
    }
    let mut encoder = Encoder::new(format.output, format.fps, format.bitrate)?;
    let (mut held, mut last) = (None, None::<Planar>);
    let mut meter = (Instant::now(), 0_u32, Duration::ZERO);
    loop {
        let picture = match next(received, &mut held, returns) {
            None | Some(Message::End) => return Ok(()),
            Some(Message::Late(..)) => continue,
            Some(Message::Bitrate(bitrate)) => {
                encoder.set_bitrate(bitrate);
                continue;
            }
            Some(Message::Keyframe) => {
                encoder.request_keyframe();
                // Tela parada não gera imagem nova: repete a última.
                match last.take() {
                    Some(planar) => Picture { planar, arrived: Instant::now() },
                    None => continue,
                }
            }
            Some(Message::Picture(picture)) => picture,
        };
        let data = encoder.encode(&picture.planar)?;
        if let Some(previous) = last.replace(picture.planar) {
            let _ = returns.send(previous);
        }
        if data.is_empty() {
            continue;
        }
        meter.1 += 1;
        meter.2 += picture.arrived.elapsed();
        if meter.0.elapsed() >= Duration::from_secs(1) {
            #[allow(clippy::cast_precision_loss)]
            let fps = meter.1 as f32 / meter.0.elapsed().as_secs_f32();
            let now = Stats {
                size: format.output,
                codec: Some(Codec::H264),
                fps,
                delay: meter.2 / meter.1,
            };
            *stats.lock().unwrap_or_else(PoisonError::into_inner) = now;
            meter = (Instant::now(), 0, Duration::ZERO);
        }
        let age = clock::nanos(picture.arrived.elapsed());
        let captured_at = clock::now().saturating_sub(age);
        on_frame(Encoded { codec: Codec::H264, data: data.into(), captured_at });
    }
}
