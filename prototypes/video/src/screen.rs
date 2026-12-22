//! Captura do monitor principal, já convertida para o codificador e no ritmo pedido.

use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D};
use windows_capture::capture::{CaptureControl, Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame as RawFrame;
use windows_capture::graphics_capture_api::{GraphicsCaptureApi, InternalCaptureControl};
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
};

use crate::Result;
use crate::encoder::{Frame, Message};
use crate::gpu::{Bridge, Converter, Pool, share_between_threads};
use crate::pace::{Decision, Pacer, capture_interval};

/// Uma em cada etapa: codificando, na fila, segurada, guardada e duas de folga.
const TEXTURES: usize = 6;

type HandlerError = Box<dyn Error + Send + Sync>;

pub struct Screen {
    capture: CaptureControl<Handler, HandlerError>,
    pub device: ID3D11Device,
    /// Por onde o codificador devolve as texturas.
    pub returns: Sender<ID3D11Texture2D>,
    pub size: (u32, u32),
    /// Atualizações do monitor por segundo.
    pub hertz: u32,
    skipped: Arc<AtomicU32>,
}

impl Screen {
    /// Manda os quadros para `frames` até [`Screen::stop`].
    ///
    /// `every_update` recebe todas as atualizações do monitor, para comparar o custo.
    /// `target` entrega os quadros em outra placa, em vez da que comanda a tela.
    pub fn start(
        fps: u32,
        every_update: bool,
        frames: Sender<Message>,
        target: Option<Device>,
    ) -> Result<Self> {
        let monitor = Monitor::primary()?;
        let size = size_of(&monitor)?;
        let hertz = monitor.refresh_rate().unwrap_or(0);
        let interval = if every_update { Duration::ZERO } else { capture_interval(hertz, fps) };
        let skipped = Arc::new(AtomicU32::new(0));
        let (opened, device) = channel();
        let capture = Handler::start_free_threaded(Settings::new(
            monitor,
            CursorCaptureSettings::Default,
            border(),
            SecondaryWindowSettings::Default,
            update_interval(interval),
            DirtyRegionSettings::Default,
            ColorFormat::Bgra8,
            Start { frames, size, fps, target, opened, skipped: skipped.clone() },
        ))?;
        let (device, returns) = device.recv()?;
        Ok(Self { capture, device, returns, size, hertz, skipped })
    }

    /// Quadros perdidos porque o codificador não devolveu texturas a tempo.
    pub fn skipped(&self) -> u32 {
        self.skipped.load(Ordering::Relaxed)
    }

    pub fn stop(self) -> Result<()> {
        Ok(self.capture.stop().map_err(|error| error.to_string())?)
    }
}

/// Dispositivo e contexto do Direct3D.
pub type Device = (ID3D11Device, ID3D11DeviceContext);

/// Tamanho do vídeo do monitor principal.
pub fn size() -> Result<(u32, u32)> {
    size_of(&Monitor::primary()?)
}

fn size_of(monitor: &Monitor) -> Result<(u32, u32)> {
    // O NV12 guarda a cor em blocos de dois por dois.
    Ok((monitor.width()? & !1, monitor.height()? & !1))
}

/// Sem a borda amarela, onde o Windows permite tirá-la.
fn border() -> DrawBorderSettings {
    match GraphicsCaptureApi::is_border_settings_supported() {
        Ok(true) => DrawBorderSettings::WithoutBorder,
        _ => DrawBorderSettings::Default,
    }
}

fn update_interval(interval: Duration) -> MinimumUpdateIntervalSettings {
    match GraphicsCaptureApi::is_minimum_update_interval_supported() {
        // Zero seria o padrão do Windows, que não serve em 144 Hz.
        Ok(true) => MinimumUpdateIntervalSettings::Custom(interval.max(Duration::from_millis(1))),
        _ => MinimumUpdateIntervalSettings::Default,
    }
}

struct Start {
    frames: Sender<Message>,
    size: (u32, u32),
    fps: u32,
    target: Option<Device>,
    opened: Sender<(ID3D11Device, Sender<ID3D11Texture2D>)>,
    skipped: Arc<AtomicU32>,
}

struct Handler {
    frames: Sender<Message>,
    pool: Pool,
    converter: Converter,
    bridge: Option<Bridge>,
    pacer: Pacer,
    skipped: Arc<AtomicU32>,
}

impl GraphicsCaptureApiHandler for Handler {
    type Flags = Start;
    type Error = HandlerError;

    fn new(context: Context<Self::Flags>) -> Result<Self> {
        let Start { frames, size, fps, target, opened, skipped } = context.flags;
        let (device, context) = (context.device, context.device_context);
        share_between_threads(&context)?;
        let converter = Converter::to_nv12(&device, &context, size)?;
        let bridge = match &target {
            Some((other, target)) => Some(Bridge::new((&device, &context), (other, target), size)?),
            None => None,
        };
        let device = target.map_or(device, |(device, _)| device);
        let pool = Pool::new(&device, size, TEXTURES)?;
        opened.send((device, pool.returns()))?;
        Ok(Self { frames, pool, converter, bridge, pacer: Pacer::new(fps), skipped })
    }

    fn on_frame_arrived(&mut self, raw: &mut RawFrame, _: InternalCaptureControl) -> Result<()> {
        let arrived = Instant::now();
        // Sem textura livre, o codificador está atrasado: melhor perder este quadro.
        let Some(texture) = self.pool.try_take() else {
            self.skipped.fetch_add(1, Ordering::Relaxed);
            return Ok(());
        };
        if let Some(bridge) = &self.bridge {
            bridge.carry(raw.as_raw_texture(), &texture)?;
        } else {
            self.converter.convert(raw.as_raw_texture(), 0, &texture)?;
        }
        let frame = Frame { texture, arrived };
        let _ = self.frames.send(match self.pacer.decide(arrived) {
            Decision::Send => Message::Frame(frame),
            Decision::HoldUntil(until) => Message::Late(frame, until),
        });
        Ok(())
    }
}
