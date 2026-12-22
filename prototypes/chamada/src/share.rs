//! Compartilha o monitor principal: captura, codifica e entrega à conexão.

use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use prototipo_video::encoder::{Encoder, Frame, Message, Settings};
use prototipo_video::gpu::{Converter, Pool, share_between_threads};
use prototipo_video::pace::{Decision, Pacer};
use prototipo_video::{Codec, Result};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame as RawFrame;
use windows_capture::graphics_capture_api::{GraphicsCaptureApi, InternalCaptureControl};
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings as CaptureSettings,
};

use crate::clock;
use crate::session::Command;
use crate::state::State;

/// Uma em cada etapa: codificando, na fila, segurada, guardada e duas de folga.
const TEXTURES: usize = 6;
const FPS: u32 = 60;
const START_MBPS: u32 = 6;

/// Encerra o compartilhamento ao ser descartado.
pub struct Share {
    messages: Sender<Message>,
    thread: JoinHandle<()>,
}

impl Share {
    /// Falhou ou terminou por conta própria.
    pub fn is_over(&self) -> bool {
        self.thread.is_finished()
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        let _ = self.messages.send(Message::End);
    }
}

/// Começa a compartilhar no primeiro formato de `codecs` que a placa codificar.
pub fn start(codecs: Vec<Codec>, commands: Sender<Command>, state: Arc<State>) -> Share {
    let (messages, received) = channel();
    let ending = messages.clone();
    let thread = thread::spawn(move || {
        let result = run(&codecs, messages, &received, &commands, &state);
        // Ao desligar, a conexão fecha antes do compartilhamento. Isso não é falha.
        if let Err(error) = result
            && !state.ended.load(Ordering::Relaxed)
        {
            state.update(|details| details.screen_error = Some(error.to_string()));
        }
        let _ = commands.send(Command::Sharing(None));
        state.update(|details| details.encoder = None);
    });
    Share { messages: ending, thread }
}

fn run(
    codecs: &[Codec],
    messages: Sender<Message>,
    received: &std::sync::mpsc::Receiver<Message>,
    commands: &Sender<Command>,
    state: &Arc<State>,
) -> Result<()> {
    let monitor = Monitor::primary()?;
    state.set_monitor_hertz(monitor.refresh_rate().unwrap_or(0));
    // O NV12 guarda a cor em blocos de dois por dois.
    let size = (monitor.width()? & !1, monitor.height()? & !1);
    let border = match GraphicsCaptureApi::is_border_settings_supported() {
        Ok(true) => DrawBorderSettings::WithoutBorder,
        _ => DrawBorderSettings::Default,
    };
    let (opened, device) = channel();
    let capture = Handler::start_free_threaded(CaptureSettings::new(
        monitor,
        CursorCaptureSettings::Default,
        border,
        SecondaryWindowSettings::Default,
        every_update(),
        DirtyRegionSettings::Default,
        ColorFormat::Bgra8,
        Start { frames: messages.clone(), size, opened, state: state.clone() },
    ))?;
    let (device, returns) = device.recv()?;
    let result = open(&device, codecs, size).and_then(|(encoder, codec)| {
        state.update(|details| {
            details.encoder = Some(encoder.name().to_owned());
            details.screen_error = None;
        });
        commands.send(Command::Sharing(Some(messages.clone())))?;
        encoder.run(received, messages, &returns, &mut |output| {
            state.sent_frame(output.arrived.elapsed());
            Ok(commands.send(Command::Video(clock::at(output.arrived), codec, output.data))?)
        })
    });
    capture.stop().map_err(|error| error.to_string())?;
    result
}

/// Recebe todas as atualizações do monitor. Quem escolhe os 60 por segundo é o [`Pacer`].
fn every_update() -> MinimumUpdateIntervalSettings {
    match GraphicsCaptureApi::is_minimum_update_interval_supported() {
        Ok(true) => MinimumUpdateIntervalSettings::Custom(Duration::from_millis(1)),
        _ => MinimumUpdateIntervalSettings::Default,
    }
}

fn open(device: &ID3D11Device, codecs: &[Codec], size: (u32, u32)) -> Result<(Encoder, Codec)> {
    let mut failure = "nenhum formato de vídeo em comum".into();
    for &codec in codecs {
        match Encoder::new(device, Settings { codec, size, fps: FPS, mbps: START_MBPS }) {
            Ok(encoder) => return Ok((encoder, codec)),
            Err(error) => failure = error,
        }
    }
    Err(failure)
}

struct Start {
    frames: Sender<Message>,
    size: (u32, u32),
    opened: Sender<(ID3D11Device, Sender<ID3D11Texture2D>)>,
    state: Arc<State>,
}

struct Handler {
    frames: Sender<Message>,
    pool: Pool,
    converter: Converter,
    pacer: Pacer,
    state: Arc<State>,
}

impl GraphicsCaptureApiHandler for Handler {
    type Flags = Start;
    type Error = Box<dyn Error + Send + Sync>;

    fn new(context: Context<Self::Flags>) -> Result<Self> {
        let Start { frames, size, opened, state } = context.flags;
        let (device, context) = (context.device, context.device_context);
        share_between_threads(&context)?;
        let pool = Pool::new(&device, size, TEXTURES)?;
        let converter = Converter::to_nv12(&device, &context, size)?;
        opened.send((device, pool.returns()))?;
        Ok(Self { frames, pool, converter, pacer: Pacer::new(FPS), state })
    }

    fn on_frame_arrived(&mut self, raw: &mut RawFrame, _: InternalCaptureControl) -> Result<()> {
        let arrived = Instant::now();
        // Sem textura livre, o codificador está atrasado: melhor perder este quadro.
        let Some(texture) = self.pool.try_take() else {
            self.state.frames_skipped.fetch_add(1, Ordering::Relaxed);
            return Ok(());
        };
        self.converter.convert(raw.as_raw_texture(), 0, &texture)?;
        let frame = Frame { texture, arrived };
        let _ = self.frames.send(match self.pacer.decide(arrived) {
            Decision::Send => Message::Frame(frame),
            Decision::HoldUntil(until) => Message::Late(frame, until),
        });
        Ok(())
    }
}
