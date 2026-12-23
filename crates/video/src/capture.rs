//! Captura de um monitor ou janela, já recortada, no tamanho pedido e no ritmo certo.
//!
//! No Windows 10, onde a captura comum desenha uma borda amarela, a imagem vem da duplicação do
//! monitor. A borda só volta enquanto uma janela compartilhada estiver coberta por outra.

use std::error::Error;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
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

use crate::duplicate::Duplicate;
use crate::encoder::{Frame, Message, Picture, at};
use crate::gpu::{
    Area, Bridge, Converter, Framing, Link, Miniature, Pool, card_of, share_between_threads,
};
use crate::mirror::Mirror;
use crate::pace::{Decision, Pacer, capture_interval};
use crate::plain::Plain;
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
#[derive(Clone)]
pub struct Request {
    pub source: SourceId,
    pub region: Option<Region>,
    pub output: (u32, u32),
    pub fps: u32,
    pub hertz: u32,
    /// Entrega os quadros em outra placa, em vez da que comanda a tela.
    pub target: Option<Device>,
    /// Sem a placa para converter: a imagem segue pela memória.
    pub is_plain: bool,
    /// Onde a própria pessoa vê o que está mandando.
    pub mirror: Option<Arc<Screen>>,
}

type Control = CaptureControl<Handler, HandlerError>;

pub struct Capture {
    engine: Engine,
    pub device: ID3D11Device,
    /// Por onde o codificador devolve as texturas.
    pub returns: Sender<Picture>,
}

enum Engine {
    Windows {
        control: Control,
        /// Vigia a janela que pode chegar preta. Descartar o aviso encerra.
        watch: Option<Sender<()>>,
    },
    Duplicate {
        stopping: Arc<AtomicBool>,
        thread: JoinHandle<()>,
    },
}

/// Sem uma opção para tirar a borda, o Windows sempre a desenha.
fn has_yellow_edge() -> bool {
    let is_forced = cfg!(debug_assertions) && std::env::var_os("BANDO_DUPLICATE").is_some();
    is_forced || !matches!(GraphicsCaptureApi::is_border_settings_supported(), Ok(true))
}

impl Capture {
    /// Manda os quadros para `frames` até [`Capture::stop`]. Se a fonte sumir, manda
    /// [`Message::End`].
    pub fn start(request: Request, frames: Sender<Message>) -> Result<Self> {
        // A duplicação é a única que continua quando um jogo toma o monitor só para si.
        let is_monitor = matches!(request.source, SourceId::Monitor(_));
        if (is_monitor || has_yellow_edge())
            // Onde a duplicação não funciona, melhor com a borda do que sem imagem.
            && let Ok(capture) = Self::duplicate(request.clone(), frames.clone())
        {
            return Ok(capture);
        }
        // Cada computador antigo aceita um dos dois jeitos, ou os dois.
        Self::by_windows(request.clone(), frames.clone())
            .or_else(|error| Self::duplicate(request, frames).map_err(|_| error))
    }

    fn duplicate(request: Request, frames: Sender<Message>) -> Result<Self> {
        let (opened, output) = channel();
        let stopping = Arc::new(AtomicBool::new(false));
        let stop = stopping.clone();
        let thread = thread::spawn(move || {
            let mut copy = match Copy::open(request, frames, stop) {
                Ok(copy) => copy,
                Err(error) => return drop(opened.send(Err(error.to_string()))),
            };
            let output = copy.painter.output.clone();
            let _ = opened.send(Ok(output.clone()));
            // Sem a fonte, a transmissão acaba.
            let _ = output.frames.send(copy.run().map_or_else(Message::Failed, |()| Message::End));
        });
        let output: Arc<Output> = output.recv()??;
        let (device, returns) = (output.device.0.clone(), lock(&output.pool).returns());
        Ok(Self { engine: Engine::Duplicate { stopping, thread }, device, returns })
    }

    fn by_windows(request: Request, frames: Sender<Message>) -> Result<Self> {
        let (opened, output) = channel();
        let interval = capture_interval(request.hertz, request.fps);
        let (source, region) = (request.source, request.region);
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
            SourceId::Window(id) => Some(watch(id, region, interval, output)),
        };
        Ok(Self { engine: Engine::Windows { control, watch }, device, returns })
    }

    pub fn stop(self) -> Result<()> {
        match self.engine {
            Engine::Windows { control, watch } => {
                drop(watch);
                if control.is_finished() {
                    // A janela fechou: a captura já acabou sozinha.
                    return Ok(());
                }
                Ok(control.stop().map_err(|error| error.to_string())?)
            }
            Engine::Duplicate { stopping, thread } => {
                stopping.store(true, Ordering::Relaxed);
                thread.join().map_err(|_| "a cópia do monitor falhou".into())
            }
        }
    }
}

/// Quem manda a imagem no lugar da janela.
enum Stand {
    Windows(Control),
    Copy { stopping: Arc<AtomicBool>, thread: JoinHandle<()> },
}

impl Stand {
    fn copy(
        window: isize,
        monitor: isize,
        region: Option<Region>,
        interval: Duration,
        output: Arc<Output>,
    ) -> Result<Self> {
        let source = SourceId::Window(window);
        let stopping = Arc::new(AtomicBool::new(false));
        let stop = stopping.clone();
        let (opened, answer) = channel();
        let thread = thread::spawn(move || {
            let copy = Duplicate::open(monitor)
                .and_then(|duplicate| Copy::new(duplicate, output, source, region, interval, stop));
            let mut copy = match copy {
                Ok(copy) => Copy { is_stand: true, ..copy },
                Err(error) => return drop(opened.send(Err(error.to_string()))),
            };
            let _ = opened.send(Ok(()));
            // O que falhar aqui não derruba a transmissão.
            let _ = copy.run();
        });
        answer.recv()??;
        Ok(Self::Copy { stopping, thread })
    }

    fn close(self) {
        match self {
            Self::Windows(control) => close(control),
            Self::Copy { stopping, thread } => {
                stopping.store(true, Ordering::Relaxed);
                let _ = thread.join();
            }
        }
    }
}

/// Um jogo em tela cheia exclusiva entrega a própria janela toda preta, mas aparece no monitor.
/// Enquanto for assim, a imagem vem dele, recortada na janela. Ao voltar ao normal, volta.
fn watch(
    window: isize,
    region: Option<Region>,
    interval: Duration,
    output: Arc<Output>,
) -> Sender<()> {
    let (stop, stopped) = channel();
    thread::spawn(move || {
        let mut since = Instant::now();
        let mut other: Option<(isize, Stand)> = None;
        while stopped.recv_timeout(LOOK_EVERY) == Err(RecvTimeoutError::Timeout) {
            let is_exclusive = window::is_exclusive(window);
            output.exclusive.store(is_exclusive, Ordering::Relaxed);
            if output.uses_monitor() == other.is_some() {
                since = Instant::now();
            }
            let monitor = window::monitor_of(window);
            let has_moved = other.as_ref().is_some_and(|(at, _)| Some(*at) != monitor);
            if (has_moved || since.elapsed() > GIVE_UP)
                && let Some((_, stand)) = other.take()
            {
                stand.close();
            }
            if other.is_none() && output.uses_monitor() && since.elapsed() > PATIENCE {
                since = Instant::now();
                other = monitor.and_then(|id| {
                    // A captura comum do monitor para enquanto o jogo o toma.
                    let copy = || Stand::copy(window, id, region, interval, output.clone()).ok();
                    let stand = is_exclusive.then(copy).flatten().or_else(|| {
                        let start = Start::Instead { window, output: output.clone() };
                        let item = Monitor::from_raw_hmonitor(id as *mut c_void);
                        open(item, interval, start).ok().map(Stand::Windows)
                    });
                    Some((id, stand?))
                });
            }
        }
        if let Some((_, stand)) = other {
            stand.close();
        }
    });
    stop
}

/// O monitor duplicado, inteiro ou recortado em uma janela.
struct Copy {
    duplicate: Duplicate,
    painter: Painter,
    source: SourceId,
    region: Option<Region>,
    interval: Duration,
    stopping: Arc<AtomicBool>,
    /// A própria janela, enquanto outra a cobre.
    covered: Option<Control>,
    /// Desde quando ela está coberta, ou já não está.
    since: Option<Instant>,
    /// Só no lugar da captura da janela, enquanto o jogo toma o monitor.
    is_stand: bool,
}

impl Copy {
    fn open(request: Request, frames: Sender<Message>, stopping: Arc<AtomicBool>) -> Result<Self> {
        let source = request.source;
        let monitor = match source {
            SourceId::Monitor(id) => id,
            SourceId::Window(id) => window::monitor_of(id).ok_or("a janela está minimizada")?,
        };
        let duplicate = Duplicate::open(monitor)?;
        let (region, interval) = (request.region, capture_interval(request.hertz, request.fps));
        let device = duplicate.device.clone();
        let output = Arc::new(Output::new(request, &device, frames, false)?);
        Self::new(duplicate, output, source, region, interval, stopping)
    }

    fn new(
        duplicate: Duplicate,
        output: Arc<Output>,
        source: SourceId,
        region: Option<Region>,
        interval: Duration,
        stopping: Arc<AtomicBool>,
    ) -> Result<Self> {
        let painter = Painter::new(output, duplicate.device.clone())?;
        let (covered, since, is_stand) = (None, None, false);
        Ok(Self {
            duplicate,
            painter,
            source,
            region,
            interval,
            stopping,
            covered,
            since,
            is_stand,
        })
    }

    fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::Relaxed)
    }

    fn run(&mut self) -> Result<()> {
        let mut monitor = self.monitor();
        while !self.is_stopping() {
            if let SourceId::Window(id) = self.source {
                if !window::exists(id) {
                    break;
                }
                let now = self.monitor();
                if now.is_some() && now != monitor {
                    // Foi para outro monitor, que pode ser de outra placa.
                    monitor = now;
                    self.duplicate = Duplicate::open(now.unwrap_or_default())?;
                    let output = self.painter.output.clone();
                    self.painter = Painter::new(output, self.duplicate.device.clone())?;
                }
            }
            let started = Instant::now();
            let (picture, is_lost) = self.duplicate.next()?;
            if is_lost {
                let stopping = self.stopping.clone();
                self.duplicate.recover(|| stopping.load(Ordering::Relaxed))?;
                continue;
            }
            let size = self.duplicate.size();
            let area = match self.source {
                SourceId::Monitor(_) => Some(area_of(self.region, size)),
                SourceId::Window(id) => {
                    let area = window::clear_area(id);
                    if !self.is_stand {
                        self.watch(id, area.is_none());
                    }
                    // De volta ao normal, a própria janela já se mostra.
                    let area =
                        area.filter(|_| !self.is_stand || self.painter.output.uses_monitor());
                    area.map(|area| part_of(self.region, area).within(size))
                }
            };
            if let (Some(picture), Some(area)) = (picture, area)
                && self.covered.is_none()
            {
                if self.is_stand && self.painter.output.uses_monitor() {
                    self.painter.output.replaced.store(true, Ordering::Relaxed);
                }
                self.painter.send(&picture, size, area)?;
                // O que mudar enquanto isso vem junto na próxima.
                thread::sleep(self.interval.saturating_sub(started.elapsed()));
            }
        }
        if let Some(control) = self.covered.take() {
            close(control);
        }
        Ok(())
    }

    fn monitor(&self) -> Option<isize> {
        match self.source {
            SourceId::Monitor(id) => Some(id),
            SourceId::Window(id) => window::monitor_of(id),
        }
    }

    /// Coberta, a janela só se mostra pela captura comum. Minimizada, por nenhuma.
    fn watch(&mut self, id: isize, is_hidden: bool) {
        let is_covered = is_hidden && self.monitor().is_some();
        if is_covered == self.covered.is_some() {
            self.since = None;
            return;
        }
        if self.since.get_or_insert_with(Instant::now).elapsed() < PATIENCE {
            return;
        }
        self.since = None;
        if let Some(control) = self.covered.take() {
            close(control);
        } else {
            let start = Start::Covered { output: self.painter.output.clone(), region: self.region };
            let item = Window::from_raw_hwnd(id as *mut c_void);
            self.covered = open(item, self.interval, start).ok();
        }
    }
}

fn close(control: Control) {
    if !control.is_finished() {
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
    /// A janela, enquanto outra a cobre no monitor.
    Covered {
        output: Arc<Output>,
        region: Option<Region>,
    },
}

/// Até o codificador. A janela e o monitor que a substitui dividem este caminho.
struct Output {
    device: Device,
    size: (u32, u32),
    is_plain: bool,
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
    fn new(
        request: Request,
        device: &Device,
        frames: Sender<Message>,
        may_be_black: bool,
    ) -> Result<Self> {
        let target = request.target.unwrap_or_else(|| device.clone());
        let is_plain = request.is_plain;
        let mirror = request.mirror.filter(|_| !is_plain);
        let mirror = mirror.and_then(|screen| Mirror::new(&target, request.output, screen));
        let pool = if is_plain {
            Pool::in_memory(TEXTURES)
        } else {
            Pool::new(&target.0, request.output, TEXTURES).map_err(at("reservar as imagens"))?
        };
        Ok(Self {
            size: request.output,
            is_plain,
            frames,
            pool: Mutex::new(pool),
            pacer: Mutex::new(Pacer::new(request.fps)),
            mirror: Mutex::new(mirror),
            // Até a primeira imagem provar o contrário.
            is_black: AtomicBool::new(may_be_black),
            exclusive: AtomicBool::new(false),
            replaced: AtomicBool::new(false),
            device: target,
        })
    }

    fn uses_monitor(&self) -> bool {
        self.is_black.load(Ordering::Relaxed) || self.exclusive.load(Ordering::Relaxed)
    }

    /// Outro já manda a imagem no lugar desta captura.
    fn is_replaced(&self) -> bool {
        if !self.uses_monitor() {
            self.replaced.store(false, Ordering::Relaxed);
        }
        self.replaced.load(Ordering::Relaxed)
    }

    fn send(&self, fill: impl FnOnce(&mut Picture) -> Result<()>) -> Result<()> {
        let arrived = Instant::now();
        // Sem textura livre, o codificador está atrasado: melhor perder este quadro.
        let Some(mut picture) = lock(&self.pool).try_take() else {
            return Ok(());
        };
        fill(&mut picture)?;
        let mut mirror = lock(&self.mirror);
        if let (Some(shown), Picture::Card(texture)) = (mirror.as_mut(), &picture)
            && shown.show(texture).is_err()
        {
            // Sem a prévia, a transmissão continua.
            *mirror = None;
        }
        drop(mirror);
        let frame = Frame { picture, arrived };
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
    /// Pela memória, até o fim.
    Plain(Box<Plain>),
}

/// Leva cada imagem de um dispositivo ao codificador.
struct Painter {
    output: Arc<Output>,
    device: Device,
    /// Como a imagem chega ao dispositivo do codificador.
    reach: Reach,
    /// Refeito quando a janela muda de tamanho.
    route: Option<(Framing, Route)>,
}

struct Handler {
    painter: Painter,
    region: Option<Region>,
    role: Role,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    Same,
    Across,
    Beside,
}

enum Role {
    /// O que vier, sem conferir.
    Plain,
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

/// A mesma parte, dentro de uma janela que está em `area` do monitor.
fn part_of(region: Option<Region>, area: Area) -> Area {
    let part = area_of(region, (area.width, area.height));
    Area { x: area.x + part.x, y: area.y + part.y, ..part }
}

impl Painter {
    fn new(output: Arc<Output>, device: Device) -> Result<Self> {
        let reach = if device.0 == output.device.0 {
            Reach::Same
        } else if card_of(&device.0)? == card_of(&output.device.0)? {
            Reach::Beside
        } else {
            Reach::Across
        };
        Ok(Self { output, device, reach, route: None })
    }

    fn send(&mut self, screen: &ID3D11Texture2D, input: (u32, u32), area: Area) -> Result<()> {
        let framing = Framing { input, area, output: self.output.size };
        if self.route.as_ref().is_none_or(|(current, _)| *current != framing) {
            let (from, to) = ((&self.device.0, &self.device.1), &self.output.device);
            let to = (&to.0, &to.1);
            let made = match self.reach {
                _ if self.output.is_plain => {
                    Route::Plain(Box::new(Plain::new(&self.device, framing)?))
                }
                Reach::Same => Route::Same(
                    Converter::to_nv12(from.0, from.1, framing)
                        .map_err(at("converter as cores"))?,
                ),
                Reach::Across => Route::Across(Box::new(
                    Bridge::new(from, to, framing).map_err(at("passar a outra placa"))?,
                )),
                Reach::Beside => Route::Beside(Box::new(
                    Link::new(from, to, framing).map_err(at("passar dentro da placa"))?,
                )),
            };
            let route = made;
            self.route = Some((framing, route));
        }
        let Some((_, route)) = &mut self.route else { return Ok(()) };
        self.output.send(|picture| {
            match (route, picture) {
                (Route::Across(bridge), Picture::Card(to)) => bridge.carry(screen, to),
                (Route::Beside(link), Picture::Card(to)) => link.carry(screen, to),
                (Route::Same(converter), Picture::Card(to)) => converter.convert(screen, 0, to),
                (Route::Plain(plain), Picture::Memory(to)) => return plain.carry(screen, to),
                _ => return Err("a imagem veio pelo caminho errado".into()),
            }
            .map_err(at("converter a imagem"))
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
                let painter = Painter::new(output, device)?;
                return Ok(Self { painter, region: None, role: Role::Instead(window) });
            }
            Start::Covered { output, region } => {
                let painter = Painter::new(output, device)?;
                return Ok(Self { painter, region, role: Role::Plain });
            }
        };
        let (region, is_window) = (request.region, matches!(request.source, SourceId::Window(_)));
        let output = Arc::new(Output::new(request, &device, frames, is_window)?);
        opened.send(output.clone())?;
        let role = if is_window { Role::Window(Sampler::new(&device)) } else { Role::Plain };
        Ok(Self { painter: Painter::new(output, device)?, region, role })
    }

    fn on_frame_arrived(&mut self, raw: &mut RawFrame, _: InternalCaptureControl) -> Result<()> {
        let size = (raw.width(), raw.height());
        let area = match &mut self.role {
            Role::Plain => area_of(self.region, size),
            Role::Window(sampler) => {
                sampler.look(raw.as_raw_texture(), size, &self.painter.output);
                if self.painter.output.is_replaced() {
                    return Ok(());
                }
                area_of(self.region, size)
            }
            Role::Instead(window) => {
                // Com algo na frente, os outros continuam na última imagem do jogo.
                let area =
                    window::clear_area(*window).filter(|_| self.painter.output.uses_monitor());
                let Some(area) = area else { return Ok(()) };
                self.painter.output.replaced.store(true, Ordering::Relaxed);
                area.within(size)
            }
        };
        let sent = self.painter.send(raw.as_raw_texture(), size, area);
        // O que falhar no lugar da janela não derruba a transmissão.
        if let (Err(error), false) = (sent, matches!(self.role, Role::Instead(_))) {
            // O codificador ainda espera imagens: sem este aviso, esperaria para sempre.
            let _ = self.painter.output.frames.send(Message::Failed(error));
            return Err("a captura parou".into());
        }
        Ok(())
    }

    fn on_closed(&mut self) -> Result<()> {
        if !matches!(self.role, Role::Instead(_)) {
            let _ = self.painter.output.frames.send(Message::End);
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
