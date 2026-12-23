//! Captura de um monitor ou janela, já recortada, no tamanho pedido e no ritmo certo.

use std::error::Error;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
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
use crate::gpu::{
    Area, Bridge, Converter, Framing, Link, Miniature, Pool, card_of, share_between_threads,
};
use crate::mirror::Mirror;
use crate::pace::{Decision, Pacer, capture_interval};
use crate::texture::{End, Marks};
use crate::{Region, Result, Screen, SourceId, sources as window};

/// Uma em cada etapa: codificando, na fila, segurada, guardada e duas de folga.
const TEXTURES: usize = 6;

/// Intervalo entre as conferências da janela.
const LOOK_EVERY: Duration = Duration::from_millis(100);
/// Quanto a janela pode ficar preta antes de o monitor entrar no lugar. Muitas abrem assim.
const PATIENCE: Duration = Duration::from_millis(500);
/// Quanto o monitor ainda espera depois que ela volta ao normal.
const GIVE_UP: Duration = Duration::from_secs(3);
/// Intervalo para procurar o preto, e para notar que ele acabou.
const SAMPLE_EVERY: Duration = Duration::from_millis(250);
const SAMPLE_BLACK: Duration = Duration::from_millis(30);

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
    /// Onde a própria pessoa vê o que está mandando.
    pub mirror: Option<Arc<Screen>>,
}

type Control = CaptureControl<Handler, HandlerError>;

pub struct Capture {
    control: Control,
    /// Vigia a janela que pode chegar preta. Descartar o aviso encerra.
    watch: Option<Sender<()>>,
    pub device: ID3D11Device,
    /// Por onde o codificador devolve as texturas.
    pub returns: Sender<ID3D11Texture2D>,
}

impl Capture {
    /// Manda os quadros para `frames` até [`Capture::stop`]. Se a fonte sumir, manda
    /// [`Message::End`].
    pub fn start(request: Request, frames: Sender<Message>) -> Result<Self> {
        let (opened, output) = channel();
        let interval = capture_interval(request.hertz, request.fps);
        let source = request.source;
        let start = Start::First { request, frames, opened };
        let control = match source {
            SourceId::Monitor(id) => {
                open(Monitor::from_raw_hmonitor(id as *mut c_void), interval, start)
            }
            SourceId::Window(id) => open(Window::from_raw_hwnd(id as *mut c_void), interval, start),
        }?;
        let output: Arc<Output> = output.recv()?;
        let (device, returns) = (output.device.0.clone(), lock(&output.pool).returns());
        let watch = match source {
            SourceId::Monitor(_) => None,
            SourceId::Window(id) => Some(watch(id, interval, output)),
        };
        Ok(Self { control, watch, device, returns })
    }

    pub fn stop(self) -> Result<()> {
        drop(self.watch);
        if self.control.is_finished() {
            // A janela fechou: a captura já acabou sozinha.
            return Ok(());
        }
        Ok(self.control.stop().map_err(|error| error.to_string())?)
    }
}

/// Um jogo em tela cheia exclusiva entrega a própria janela toda preta, mas aparece no monitor.
/// Enquanto for assim, a imagem vem dele, recortada na janela. Ao voltar ao normal, volta.
fn watch(window: isize, interval: Duration, output: Arc<Output>) -> Sender<()> {
    let (stop, stopped) = channel();
    thread::spawn(move || {
        let mut since = Instant::now();
        let mut other: Option<(isize, Control)> = None;
        while stopped.recv_timeout(LOOK_EVERY) == Err(RecvTimeoutError::Timeout) {
            output.exclusive.store(window::is_exclusive(window), Ordering::Relaxed);
            if output.uses_monitor() == other.is_some() {
                since = Instant::now();
            }
            let monitor = window::monitor_of(window);
            let has_moved = other.as_ref().is_some_and(|(at, _)| Some(*at) != monitor);
            if has_moved || (other.is_some() && since.elapsed() > GIVE_UP) {
                close(other.take());
            }
            if other.is_none() && output.uses_monitor() && since.elapsed() > PATIENCE {
                since = Instant::now();
                let start = Start::Instead { window, output: output.clone() };
                other = monitor.and_then(|id| {
                    let item = Monitor::from_raw_hmonitor(id as *mut c_void);
                    Some((id, open(item, interval, start).ok()?))
                });
            }
        }
        close(other);
    });
    stop
}

fn close(other: Option<(isize, Control)>) {
    if let Some((_, control)) = other
        && !control.is_finished()
    {
        let _ = control.stop();
    }
}

fn open<T>(item: T, interval: Duration, start: Start) -> Result<Control>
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

enum Start {
    First {
        request: Request,
        frames: Sender<Message>,
        opened: Sender<Arc<Output>>,
    },
    /// O monitor, no lugar desta janela.
    Instead {
        window: isize,
        output: Arc<Output>,
    },
}

/// Até o codificador. A janela e o monitor que a substitui dividem este caminho.
struct Output {
    device: Device,
    size: (u32, u32),
    frames: Sender<Message>,
    pool: Mutex<Pool>,
    pacer: Mutex<Pacer>,
    mirror: Mutex<Option<Mirror>>,
    /// A janela chegou toda preta.
    is_black: AtomicBool,
    /// Ela tomou o monitor só para si.
    exclusive: AtomicBool,
    /// O monitor já está mandando no lugar dela.
    replaced: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Output {
    fn uses_monitor(&self) -> bool {
        self.is_black.load(Ordering::Relaxed) || self.exclusive.load(Ordering::Relaxed)
    }

    fn send(&self, fill: impl FnOnce(&ID3D11Texture2D) -> Result<()>) -> Result<()> {
        let arrived = Instant::now();
        // Sem textura livre, o codificador está atrasado: melhor perder este quadro.
        let Some(texture) = lock(&self.pool).try_take() else {
            return Ok(());
        };
        fill(&texture)?;
        let mut mirror = lock(&self.mirror);
        if mirror.as_mut().is_some_and(|mirror| mirror.show(&texture).is_err()) {
            // Sem a prévia, a transmissão continua.
            *mirror = None;
        }
        drop(mirror);
        let frame = Frame { texture, arrived };
        let decision = lock(&self.pacer).decide(arrived);
        let _ = self.frames.send(match decision {
            Decision::Send => Message::Frame(frame),
            Decision::HoldUntil(until) => Message::Late(frame, until),
        });
        Ok(())
    }
}

/// Caminho da imagem até o codificador, feito para um recorte.
enum Route {
    Same(Converter),
    /// Por outra placa.
    Across(Box<Bridge>),
    /// Por outro dispositivo da mesma placa.
    Beside(Box<Link>),
}

struct Handler {
    output: Arc<Output>,
    device: Device,
    /// Como a imagem chega ao dispositivo do codificador.
    reach: Reach,
    region: Option<Region>,
    /// Refeito quando a janela muda de tamanho.
    route: Option<(Framing, Route)>,
    role: Role,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    Same,
    Across,
    Beside,
}

enum Role {
    Monitor,
    Window(Sampler),
    /// O monitor, no lugar desta janela.
    Instead(isize),
}

/// Parte da imagem escolhida, em pixels.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn area_of(region: Option<Region>, size: (u32, u32)) -> Area {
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
    fn send(&mut self, raw: &RawFrame, area: Area) -> Result<()> {
        let input = (raw.width(), raw.height());
        let framing = Framing { input, area, output: self.output.size };
        if self.route.as_ref().is_none_or(|(current, _)| *current != framing) {
            let (from, to) = ((&self.device.0, &self.device.1), &self.output.device);
            let to = (&to.0, &to.1);
            let route = match self.reach {
                Reach::Same => Route::Same(Converter::to_nv12(from.0, from.1, framing)?),
                Reach::Across => Route::Across(Box::new(Bridge::new(from, to, framing)?)),
                Reach::Beside => Route::Beside(Box::new(Link::new(from, to, framing)?)),
            };
            self.route = Some((framing, route));
        }
        let Some((_, route)) = &mut self.route else { return Ok(()) };
        let screen = raw.as_raw_texture();
        self.output.send(|texture| {
            match route {
                Route::Across(bridge) => bridge.carry(screen, texture)?,
                Route::Beside(link) => link.carry(screen, texture)?,
                Route::Same(converter) => converter.convert(screen, 0, texture)?,
            }
            Ok(())
        })
    }
}

impl GraphicsCaptureApiHandler for Handler {
    type Flags = Start;
    type Error = HandlerError;

    fn new(context: Context<Self::Flags>) -> Result<Self> {
        let device = (context.device, context.device_context);
        share_between_threads(&device.1)?;
        let (request, frames, opened) = match context.flags {
            Start::First { request, frames, opened } => (request, frames, opened),
            Start::Instead { window, output } => {
                let is_same_card = card_of(&device.0)? == card_of(&output.device.0)?;
                let reach = if is_same_card { Reach::Beside } else { Reach::Across };
                let role = Role::Instead(window);
                return Ok(Self { output, device, reach, region: None, route: None, role });
            }
        };
        let is_window = matches!(request.source, SourceId::Window(_));
        let reach = if request.target.is_some() { Reach::Across } else { Reach::Same };
        let target = request.target.unwrap_or_else(|| device.clone());
        let mirror = request.mirror.and_then(|screen| Mirror::new(&target, request.output, screen));
        let output = Arc::new(Output {
            size: request.output,
            frames,
            pool: Mutex::new(Pool::new(&target.0, request.output, TEXTURES)?),
            pacer: Mutex::new(Pacer::new(request.fps)),
            mirror: Mutex::new(mirror),
            // Até a primeira imagem provar o contrário.
            is_black: AtomicBool::new(is_window),
            exclusive: AtomicBool::new(false),
            replaced: AtomicBool::new(false),
            device: target,
        });
        opened.send(output.clone())?;
        let role = if is_window { Role::Window(Sampler::new(&device)) } else { Role::Monitor };
        Ok(Self { output, device, reach, region: request.region, route: None, role })
    }

    fn on_frame_arrived(&mut self, raw: &mut RawFrame, _: InternalCaptureControl) -> Result<()> {
        let size = (raw.width(), raw.height());
        let area = match &mut self.role {
            Role::Monitor => area_of(self.region, size),
            Role::Window(sampler) => {
                sampler.look(raw.as_raw_texture(), size, &self.output);
                if !self.output.uses_monitor() {
                    self.output.replaced.store(false, Ordering::Relaxed);
                } else if self.output.replaced.load(Ordering::Relaxed) {
                    return Ok(());
                }
                area_of(self.region, size)
            }
            Role::Instead(window) => {
                // Com algo na frente, os outros continuam na última imagem do jogo.
                let area = window::clear_area(*window).filter(|_| self.output.uses_monitor());
                let Some(area) = area else { return Ok(()) };
                self.output.replaced.store(true, Ordering::Relaxed);
                area.within(size)
            }
        };
        let sent = self.send(raw, area);
        // O que falhar no lugar da janela não derruba a transmissão.
        if matches!(self.role, Role::Instead(_)) { Ok(()) } else { sent }
    }

    fn on_closed(&mut self) -> Result<()> {
        if !matches!(self.role, Role::Instead(_)) {
            let _ = self.output.frames.send(Message::End);
        }
        Ok(())
    }
}

/// Confere, algumas vezes por segundo, se a janela chega toda preta.
struct Sampler {
    device: Device,
    marks: Option<Marks>,
    miniature: Option<((u32, u32), Arc<Miniature>)>,
    next: Option<Instant>,
    /// Quem espera a placa é outra thread: a captura não pode parar.
    checks: Option<Sender<(Arc<Miniature>, End)>>,
    is_busy: Arc<AtomicBool>,
}

impl Sampler {
    fn new(device: &Device) -> Self {
        let marks = Marks::new(&device.0, &device.1).ok();
        let (miniature, next, checks) = (None, None, None);
        Self { device: device.clone(), marks, miniature, next, checks, is_busy: Arc::default() }
    }

    /// Pede uma miniatura. A resposta chega a `output` quando a placa terminar.
    fn look(&mut self, screen: &ID3D11Texture2D, size: (u32, u32), output: &Arc<Output>) {
        let now = Instant::now();
        let is_early = self.next.is_some_and(|next| now < next);
        if is_early || self.is_busy.load(Ordering::Relaxed) {
            return;
        }
        // Preta, qualquer imagem nova pode ser a volta ao normal.
        let was_black = output.is_black.load(Ordering::Relaxed);
        self.next = Some(now + if was_black { SAMPLE_BLACK } else { SAMPLE_EVERY });
        if self.miniature.as_ref().is_none_or(|(input, _)| *input != size) {
            let made = Miniature::new(&self.device.0, &self.device.1, size).ok();
            self.miniature = made.map(|made| (size, Arc::new(made)));
        }
        let end = match (&self.miniature, &mut self.marks) {
            (Some((_, miniature)), Some(marks)) => {
                let end = miniature.take(screen).and_then(|()| marks.end());
                end.map(|end| (miniature.clone(), end))
            }
            _ => return self.give_up(output),
        };
        let Ok(check) = end else { return self.give_up(output) };
        let is_busy = &self.is_busy;
        let checks = self.checks.get_or_insert_with(|| {
            // Sem segurar o caminho, que acaba com a captura.
            let (output, is_busy) = (Arc::downgrade(output), is_busy.clone());
            let (checks, received) = channel::<(Arc<Miniature>, End)>();
            thread::spawn(move || {
                for (miniature, end) in received {
                    let answer = end.wait().and_then(|()| miniature.is_black());
                    if let (Ok(is_black), Some(output)) = (answer, output.upgrade()) {
                        output.is_black.store(is_black, Ordering::Relaxed);
                    }
                    is_busy.store(false, Ordering::Relaxed);
                }
            });
            checks
        });
        self.is_busy.store(true, Ordering::Relaxed);
        let _ = checks.send(check);
    }

    /// Sem como conferir, vale o que a janela mandar.
    fn give_up(&self, output: &Output) {
        output.is_black.store(false, Ordering::Relaxed);
    }
}
