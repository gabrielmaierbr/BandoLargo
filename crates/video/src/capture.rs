//! Captura de um monitor ou janela, já recortada, no tamanho pedido e no ritmo certo.

use std::error::Error;
use std::ffi::c_void;
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D};
use windows_capture::capture::{CaptureControl, Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame as RawFrame;
use windows_capture::graphics_capture_api::{GraphicsCaptureApi, InternalCaptureControl};
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    GraphicsCaptureItemType, MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
};
use windows_capture::window::Window;

use crate::encoder::{Frame, Message};
use crate::gpu::{Area, Bridge, Converter, Framing, Pool, share_between_threads};
use crate::pace::{Decision, Pacer, capture_interval};
use crate::{Region, Result, SourceId};

/// Uma em cada etapa: codificando, na fila, segurada, guardada e duas de folga.
const TEXTURES: usize = 6;

type HandlerError = Box<dyn Error + Send + Sync>;
/// Dispositivo e contexto do Direct3D.
pub type Device = (ID3D11Device, ID3D11DeviceContext);

/// O que capturar e como entregar.
pub struct Request {
    pub source: SourceId,
    pub region: Option<Region>,
    pub output: (u32, u32),
    pub fps: u32,
    pub hertz: u32,
    /// Entrega os quadros em outra placa, em vez da que comanda a tela.
    pub target: Option<Device>,
}

pub struct Capture {
    control: CaptureControl<Handler, HandlerError>,
    pub device: ID3D11Device,
    /// Por onde o codificador devolve as texturas.
    pub returns: Sender<ID3D11Texture2D>,
}

impl Capture {
    /// Manda os quadros para `frames` até [`Capture::stop`]. Se a fonte sumir, manda
    /// [`Message::End`].
    pub fn start(request: Request, frames: Sender<Message>) -> Result<Self> {
        let (opened, device) = channel();
        let interval = capture_interval(request.hertz, request.fps);
        let source = request.source;
        let start = Start { request, frames, opened };
        let control = match source {
            SourceId::Monitor(id) => {
                open(Monitor::from_raw_hmonitor(id as *mut c_void), interval, start)
            }
            SourceId::Window(id) => open(Window::from_raw_hwnd(id as *mut c_void), interval, start),
        }?;
        let (device, returns) = device.recv()?;
        Ok(Self { control, device, returns })
    }

    pub fn stop(self) -> Result<()> {
        if self.control.is_finished() {
            // A janela fechou: a captura já acabou sozinha.
            return Ok(());
        }
        Ok(self.control.stop().map_err(|error| error.to_string())?)
    }
}

fn open<T>(
    item: T,
    interval: Duration,
    start: Start,
) -> Result<CaptureControl<Handler, HandlerError>>
where
    T: TryInto<GraphicsCaptureItemType> + Send + 'static,
{
    let settings = Settings::new(
        item,
        CursorCaptureSettings::Default,
        border(),
        SecondaryWindowSettings::Default,
        update_interval(interval),
        DirtyRegionSettings::Default,
        ColorFormat::Bgra8,
        start,
    );
    Handler::start_free_threaded(settings).map_err(|error| error.to_string().into())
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
    request: Request,
    frames: Sender<Message>,
    opened: Sender<(ID3D11Device, Sender<ID3D11Texture2D>)>,
}

/// Caminho da imagem até o codificador, feito para um tamanho de entrada.
enum Route {
    Same(Converter),
    /// Por outra placa.
    Across(Box<Bridge>),
}

struct Handler {
    frames: Sender<Message>,
    pool: Pool,
    device: Device,
    target: Option<Device>,
    region: Option<Region>,
    output: (u32, u32),
    /// Refeito quando a janela muda de tamanho.
    route: Option<((u32, u32), Route)>,
    pacer: Pacer,
}

/// Parte da imagem escolhida, em pixels.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn area_of(region: Option<Region>, size: (u32, u32)) -> Area {
    let Some(region) = region else { return Area::whole(size) };
    let at = |fraction: f32, whole: u32| (fraction.clamp(0.0, 1.0) * whole as f32).round() as u32;
    Area {
        x: at(region.x, size.0),
        y: at(region.y, size.1),
        width: at(region.width, size.0),
        height: at(region.height, size.1),
    }
    .within(size)
}

impl Handler {
    fn route(&mut self, input: (u32, u32)) -> Result<&Route> {
        if self.route.as_ref().is_none_or(|(size, _)| *size != input) {
            let framing = Framing { input, area: area_of(self.region, input), output: self.output };
            let (device, context) = &self.device;
            let route = match &self.target {
                Some((other, target)) => Route::Across(Box::new(Bridge::new(
                    (device, context),
                    (other, target),
                    framing,
                )?)),
                None => Route::Same(Converter::to_nv12(device, context, framing)?),
            };
            self.route = Some((input, route));
        }
        Ok(&self.route.as_ref().ok_or("sem caminho até o codificador")?.1)
    }
}

impl GraphicsCaptureApiHandler for Handler {
    type Flags = Start;
    type Error = HandlerError;

    fn new(context: Context<Self::Flags>) -> Result<Self> {
        let Start { request, frames, opened } = context.flags;
        let device = (context.device, context.device_context);
        share_between_threads(&device.1)?;
        let encoder_device = request.target.as_ref().map_or(&device.0, |(target, _)| target);
        let pool = Pool::new(encoder_device, request.output, TEXTURES)?;
        opened.send((encoder_device.clone(), pool.returns()))?;
        Ok(Self {
            frames,
            pool,
            device,
            target: request.target,
            region: request.region,
            output: request.output,
            route: None,
            pacer: Pacer::new(request.fps),
        })
    }

    fn on_frame_arrived(&mut self, raw: &mut RawFrame, _: InternalCaptureControl) -> Result<()> {
        let arrived = Instant::now();
        // Sem textura livre, o codificador está atrasado: melhor perder este quadro.
        let Some(texture) = self.pool.try_take() else {
            return Ok(());
        };
        match self.route((raw.width(), raw.height()))? {
            Route::Across(bridge) => bridge.carry(raw.as_raw_texture(), &texture)?,
            Route::Same(converter) => converter.convert(raw.as_raw_texture(), 0, &texture)?,
        }
        let frame = Frame { texture, arrived };
        let _ = self.frames.send(match self.pacer.decide(arrived) {
            Decision::Send => Message::Frame(frame),
            Decision::HoldUntil(until) => Message::Late(frame, until),
        });
        Ok(())
    }

    fn on_closed(&mut self) -> Result<()> {
        let _ = self.frames.send(Message::End);
        Ok(())
    }
}
