//! Webcam: lê a imagem pelo Media Foundation, mostra a prévia e alimenta o codificador.
//!
//! A imagem vem em RGB pela memória. Uma câmera entrega pouco, e assim qualquer formato dela
//! serve, em qualquer placa.
#![allow(unsafe_code)]

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use bandolargo_clock as clock;
use windows::Win32::Foundation::E_ACCESSDENIED;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::core::{GUID, HSTRING, Interface, PWSTR};

use crate::capture::Device;
use crate::codec::{CameraInfo, CameraTrouble};
use crate::encoder::{Frame as RawFrame, Message, Picture, at, start_media_foundation};
use crate::frame::{Frame, Screen};
use crate::gpu::{Area, Converter, Framing, Pool, create_device, create_picture};
use crate::pace::{Decision, Pacer};
use crate::plain::Fitter;
use crate::texture::TextureRing;
use crate::{Quality, Result};

const STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0.cast_unsigned();
/// Uma em cada etapa do codificador, e uma de folga.
const TEXTURES: usize = 5;
/// Tempo para a janela dizer em qual placa desenha.
const ADAPTER_LIMIT: Duration = Duration::from_secs(2);
/// Nos testes, um vídeo faz o papel da câmera.
const FILE: &str = "file:";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// O que a thread da câmera divide com quem a usa.
#[derive(Default)]
pub struct Shared {
    closed: AtomicBool,
    /// Tamanho da imagem, depois de aberta.
    size: Mutex<Option<(u32, u32)>>,
    /// Quadros por segundo que a câmera entrega.
    fps: AtomicU32,
    trouble: Mutex<Option<CameraTrouble>>,
    outlet: Mutex<Option<Outlet>>,
}

/// Câmera ligada. Descartar a desliga.
pub struct Camera {
    pub(crate) shared: Arc<Shared>,
    pub(crate) quality: Quality,
}

/// Câmeras do computador.
pub fn cameras() -> Vec<CameraInfo> {
    let list = || -> Result<Vec<CameraInfo>> {
        start_media_foundation()?;
        let info = |device: &IMFActivate| {
            Some(CameraInfo {
                id: text(device, &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK)?,
                name: text(device, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)?,
            })
        };
        Ok(devices()?.iter().filter_map(info).collect())
    };
    list().unwrap_or_default()
}

fn text(device: &IMFActivate, key: &GUID) -> Option<String> {
    let (mut text, mut len) = (PWSTR::null(), 0);
    // SAFETY: o texto devolvido é lido uma vez e liberado em seguida.
    unsafe {
        device.GetAllocatedString(key, &raw mut text, &raw mut len).ok()?;
        let copy = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast_const().cast()));
        copy
    }
}

pub fn attributes(count: u32) -> Result<IMFAttributes> {
    let mut attributes = None;
    // SAFETY: o resultado é conferido.
    unsafe { MFCreateAttributes(&raw mut attributes, count)? };
    attributes.ok_or_else(|| "o Windows não criou os atributos".into())
}

fn devices() -> Result<Vec<IMFActivate>> {
    let kind = attributes(1)?;
    // SAFETY: a lista devolvida tem `count` posições. Cada item é tomado uma vez e a memória da
    // lista é liberada em seguida.
    unsafe {
        kind.SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )?;
        let (mut list, mut count) = (std::ptr::null_mut(), 0);
        MFEnumDeviceSources(&kind, &raw mut list, &raw mut count)?;
        let found = (0..count as usize).filter_map(|index| list.add(index).read()).collect();
        CoTaskMemFree(Some(list.cast_const().cast()));
        Ok(found)
    }
}

impl Camera {
    /// Liga a câmera e mostra a imagem em `screen`. `id` vem de [`cameras`].
    pub fn open(id: String, quality: Quality, screen: Arc<Screen>) -> Self {
        let shared = Arc::new(Shared::default());
        let mine = shared.clone();
        thread::spawn(move || {
            if let Err(error) = run(&id, quality, &mine, &screen)
                && !mine.closed.load(Ordering::Relaxed)
            {
                *lock(&mine.trouble) = Some(explain(error));
            }
        });
        Self { shared, quality }
    }

    /// Tamanho do vídeo a enviar. `None` enquanto a câmera não abriu.
    pub fn output(&self) -> Option<(u32, u32)> {
        lock(&self.shared.size).map(|size| {
            let (width, height) = self.quality.output(size);
            // As placas codificam em blocos. Fora disto, sobraria uma faixa na borda.
            (width & !7, height & !7)
        })
    }

    /// Por que a câmera parou ou não abriu.
    pub fn trouble(&self) -> Option<CameraTrouble> {
        lock(&self.shared.trouble).clone()
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        // A thread percebe no próximo quadro e desliga o aparelho.
        self.shared.closed.store(true, Ordering::Relaxed);
    }
}

fn explain(error: Box<dyn std::error::Error + Send + Sync>) -> CameraTrouble {
    match error.downcast_ref::<windows::core::Error>().map(windows::core::Error::code) {
        Some(E_ACCESSDENIED) => CameraTrouble::Blocked,
        Some(MF_E_VIDEO_RECORDING_DEVICE_PREEMPTED | MF_E_HW_MFT_FAILED_START_STREAMING) => {
            CameraTrouble::Busy
        }
        Some(MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED | MF_E_NOT_FOUND) => CameraTrouble::Gone,
        _ => CameraTrouble::Failed(error.to_string()),
    }
}

/// Aparelho aberto. Descartar apaga a luz dele.
struct Source {
    reader: IMFSourceReader,
    device: Option<IMFMediaSource>,
    /// Um arquivo entrega tudo de uma vez: segue a hora de cada quadro.
    paced_from: Option<Instant>,
    fps: u32,
}

impl Drop for Source {
    fn drop(&mut self) {
        if let Some(device) = &self.device {
            // SAFETY: última chamada ao aparelho.
            let _ = unsafe { device.Shutdown() };
        }
    }
}

impl Source {
    fn open(id: &str, quality: Quality) -> Result<Self> {
        let options = attributes(3)?;
        // SAFETY: os objetos vivem durante cada chamada.
        unsafe {
            // Converte qualquer formato da câmera para RGB.
            options.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
            options.SetUINT32(&MF_LOW_LATENCY, 1)?;
            let file = id.strip_prefix(FILE).filter(|_| cfg!(debug_assertions));
            let mut source = if let Some(path) = file {
                let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), &options)?;
                Self { reader, device: None, paced_from: Some(Instant::now()), fps: 0 }
            } else {
                let link = &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK;
                let all = devices()?;
                let chosen = all.iter().find(|device| text(device, link).as_deref() == Some(id));
                let chosen = chosen.ok_or(windows::core::Error::from(MF_E_NOT_FOUND))?;
                let device: IMFMediaSource = chosen.ActivateObject()?;
                let reader = MFCreateSourceReaderFromMediaSource(&device, &options);
                let reader = reader.inspect_err(|_| {
                    let _ = device.Shutdown();
                })?;
                Self { reader, device: Some(device), paced_from: None, fps: 0 }
            };
            source.fps = source.choose_mode(quality)?;
            Ok(source)
        }
    }

    /// O modo da câmera mais perto do pedido, entregue em RGB. Devolve o ritmo dele.
    fn choose_mode(&self, quality: Quality) -> Result<u32> {
        // SAFETY: percorre os modos até o aparelho avisar que acabaram.
        unsafe {
            let modes: Vec<_> = (0..)
                .map_while(|index| self.reader.GetNativeMediaType(STREAM, index).ok())
                .filter_map(|kind| Some((mode_of(&kind)?, kind)))
                .collect();
            let best = modes.iter().min_by_key(|(mode, _)| mode.distance(quality));
            let (mode, native) = best.ok_or("a câmera não oferece nenhum formato")?;
            self.reader
                .SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0.cast_unsigned(), false)?;
            self.reader.SetStreamSelection(STREAM, true)?;
            self.reader.SetCurrentMediaType(STREAM, None, native)?;
            let rgb = MFCreateMediaType()?;
            rgb.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            rgb.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            rgb.SetUINT64(&MF_MT_FRAME_SIZE, native.GetUINT64(&MF_MT_FRAME_SIZE)?)?;
            self.reader.SetCurrentMediaType(STREAM, None, &rgb)?;
            Ok(mode.fps)
        }
    }

    /// Tamanho da imagem e distância entre as linhas, quando a memória não a informa.
    fn layout(&self) -> Result<((u32, u32), i32)> {
        // SAFETY: só consulta o formato atual.
        unsafe {
            let kind = self.reader.GetCurrentMediaType(STREAM)?;
            let size = pair(kind.GetUINT64(&MF_MT_FRAME_SIZE)?);
            let stride = kind.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(u32::cast_signed);
            Ok((size, stride.unwrap_or_else(|_| size.0.cast_signed() * 4)))
        }
    }

    /// Espera o próximo quadro. `None` quando não veio imagem desta vez.
    fn read(&mut self) -> Result<Option<IMFSample>> {
        let (mut flags, mut time, mut sample) = (0, 0, None);
        // SAFETY: as variáveis vivem durante a chamada.
        unsafe {
            self.reader.ReadSample(
                STREAM,
                0,
                None,
                Some(&raw mut flags),
                Some(&raw mut time),
                Some(&raw mut sample),
            )?;
        }
        let ended = MF_SOURCE_READERF_ENDOFSTREAM.0 | MF_SOURCE_READERF_ERROR.0;
        if flags & ended.cast_unsigned() != 0 {
            return Err(windows::core::Error::from(MF_E_VIDEO_RECORDING_DEVICE_INVALIDATED).into());
        }
        if let Some(start) = self.paced_from {
            let due = start + Duration::from_nanos(u64::try_from(time).unwrap_or(0) * 100);
            thread::sleep(due.saturating_duration_since(Instant::now()));
        }
        Ok(sample)
    }
}

pub const fn pair(both: u64) -> (u32, u32) {
    ((both >> 32) as u32, (both & 0xFFFF_FFFF) as u32)
}

/// O que a câmera sabe entregar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Mode {
    size: (u32, u32),
    fps: u32,
    /// Vem comprimida, e abrir custa processador.
    packed: bool,
}

fn mode_of(kind: &IMFMediaType) -> Option<Mode> {
    // SAFETY: só consulta o objeto.
    unsafe {
        let size = pair(kind.GetUINT64(&MF_MT_FRAME_SIZE).ok()?);
        let (count, seconds) = pair(kind.GetUINT64(&MF_MT_FRAME_RATE).ok()?);
        let subtype = kind.GetGUID(&MF_MT_SUBTYPE).ok()?;
        let packed =
            ![MFVideoFormat_NV12, MFVideoFormat_YUY2, MFVideoFormat_RGB32].contains(&subtype);
        Some(Mode { size, fps: (count + seconds / 2) / seconds.max(1), packed })
    }
}

impl Mode {
    /// Menor é melhor: primeiro o ritmo, depois o tamanho, a forma e o custo.
    fn distance(self, wanted: Quality) -> (u32, u32, bool, bool) {
        let (width, height) = self.size;
        let slow = wanted.fps.saturating_sub(self.fps);
        // Abaixo de 24 a imagem engasga. Pouca diferença não vale perder tamanho.
        let slow = if self.fps >= 24 && slow <= 6 { 0 } else { slow };
        let is_wide = width * 9 >= height * 15;
        (slow, wanted.height.unwrap_or(height).abs_diff(height), !is_wide, self.packed)
    }
}

fn run(id: &str, quality: Quality, shared: &Shared, screen: &Screen) -> Result<()> {
    start_media_foundation()?;
    let mut source = Source::open(id, quality)?;
    let (mut size, mut stride) = source.layout()?;
    shared.fps.store(source.fps, Ordering::Relaxed);
    *lock(&shared.size) = Some(size);
    let started = Instant::now();
    let mut mirror: Option<Mirror> = None;
    let mut pixels = Vec::new();
    while !shared.closed.load(Ordering::Relaxed) {
        let Some(sample) = source.read()? else { continue };
        let arrived = Instant::now();
        let now = source.layout()?;
        if now != (size, stride) {
            (size, stride) = now;
            *lock(&shared.size) = Some(size);
        }
        copy_pixels(&sample, size, stride, &mut pixels)?;
        if mirror.is_none()
            && (Screen::window_adapter().is_some() || started.elapsed() > ADAPTER_LIMIT)
        {
            mirror = Some(Mirror::new()?);
        }
        if let Some(mirror) = &mut mirror {
            mirror.show(&pixels, size, arrived, screen)?;
        }
        let mut outlet = lock(&shared.outlet);
        if let Some(Err(error)) = outlet.as_mut().map(|it| it.push(&pixels, size, arrived)) {
            // A câmera continua, e a transmissão tenta outro caminho.
            if let Some(outlet) = outlet.take() {
                let _ = outlet.frames.send(Message::Failed(error));
            }
        }
    }
    Ok(())
}

/// Linhas seguidas, de cima para baixo, sem transparência.
pub fn copy_pixels(
    sample: &IMFSample,
    (width, height): (u32, u32),
    stride: i32,
    pixels: &mut Vec<u8>,
) -> Result<()> {
    let (line, lines) = (width as usize * 4, height as usize);
    pixels.resize(line * lines, 0);
    let mut copy = |first: *const u8, pitch: i32| {
        for (row, target) in pixels.chunks_exact_mut(line).enumerate() {
            // SAFETY: a memória mapeada tem `lines` linhas, separadas por `pitch` bytes a partir
            // da primeira. Com `pitch` negativo, a primeira é a última na memória.
            let from = unsafe {
                std::slice::from_raw_parts(first.offset(row as isize * pitch as isize), line)
            };
            for (from, target) in from.as_chunks::<4>().0.iter().zip(target.as_chunks_mut().0) {
                *target = [from[0], from[1], from[2], 255];
            }
        }
    };
    // SAFETY: a memória só é lida entre o mapeamento e a devolução.
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        if let Ok(plane) = buffer.cast::<IMF2DBuffer>() {
            let (mut first, mut pitch) = (std::ptr::null_mut(), 0);
            plane.Lock2D(&raw mut first, &raw mut pitch)?;
            copy(first, pitch);
            plane.Unlock2D()?;
            return Ok(());
        }
        let (mut start, mut len) = (std::ptr::null_mut(), 0);
        buffer.Lock(&raw mut start, None, Some(&raw mut len))?;
        let needed = stride.unsigned_abs() as usize * lines;
        let is_whole = len as usize >= needed && stride.unsigned_abs() as usize >= line;
        if is_whole {
            let skip = if stride < 0 { stride.unsigned_abs() as usize * (lines - 1) } else { 0 };
            copy(start.add(skip), stride);
        }
        buffer.Unlock()?;
        if is_whole { Ok(()) } else { Err("a câmera entregou uma imagem incompleta".into()) }
    }
}

/// Grava a imagem inteira em uma textura do mesmo tamanho.
pub fn upload(context: &ID3D11DeviceContext, target: &ID3D11Texture2D, pixels: &[u8], width: u32) {
    // SAFETY: `pixels` tem todas as linhas da textura, cada uma com `width` pontos.
    unsafe {
        context.UpdateSubresource(target, 0, None, pixels.as_ptr().cast(), width * 4, 0);
    }
}

/// A própria pessoa se vendo, na placa que desenha a janela.
struct Mirror {
    context: ID3D11DeviceContext,
    ring: TextureRing,
}

impl Mirror {
    fn new() -> Result<Self> {
        let (device, context) = create_device(Screen::window_adapter())?;
        Ok(Self { ring: TextureRing::new(&device, &context)?, context })
    }

    fn show(
        &mut self,
        pixels: &[u8],
        size: (u32, u32),
        arrived: Instant,
        screen: &Screen,
    ) -> Result<()> {
        let texture = self.ring.write(size, |target| {
            upload(&self.context, target, pixels, size.0);
            Ok(())
        })?;
        // A janela ainda usa todas as texturas: este quadro fica para trás.
        let Some(texture) = texture else { return Ok(()) };
        let delay = arrived.elapsed();
        let captured_at = clock::now().saturating_sub(clock::nanos(delay));
        screen.publish(Frame { size, texture, captured_at }, delay);
        Ok(())
    }
}

/// O centro da imagem, na forma de `output`: corta uns pontos em vez de deixar faixas.
fn filling((width, height): (u32, u32), output: (u32, u32)) -> Area {
    let scaled = |by: u32, over: u32, of: u32| {
        u32::try_from(u64::from(of) * u64::from(by) / u64::from(over.max(1))).unwrap_or(of)
    };
    let area = Area {
        x: 0,
        y: 0,
        width: scaled(output.0, output.1, height).min(width),
        height: scaled(output.1, output.0, width).min(height),
    };
    let (x, y) = ((width - area.width) / 2, (height - area.height) / 2);
    Area { x, y, ..area }.within((width, height))
}

/// Como a imagem da câmera vira vídeo.
enum Route {
    Card(ID3D11Texture2D, Converter),
    Plain(Box<Fitter>),
}

/// Saída para um codificador, na placa dele.
struct Outlet {
    device: Device,
    pool: Pool,
    output: (u32, u32),
    /// Refeito se a câmera mudar de tamanho.
    route: Option<((u32, u32), Route)>,
    /// Só quando a câmera é bem mais rápida que o pedido. A variação normal dela faria o ritmo
    /// descartar quadros bons.
    pacer: Option<Pacer>,
    frames: Sender<Message>,
}

impl Outlet {
    fn push(&mut self, pixels: &[u8], size: (u32, u32), arrived: Instant) -> Result<()> {
        // Sem textura livre, o codificador está atrasado: melhor perder este quadro.
        let Some(mut picture) = self.pool.try_take() else { return Ok(()) };
        if self.route.as_ref().is_none_or(|(old, ..)| *old != size) {
            let framing =
                Framing { input: size, area: filling(size, self.output), output: self.output };
            let (device, context) = &self.device;
            let route = match &picture {
                Picture::Memory(_) => Route::Plain(Box::new(Fitter::new(framing))),
                Picture::Card(_) => {
                    let converter = Converter::to_nv12(device, context, framing);
                    let converter = converter.map_err(at("converter as cores"))?;
                    Route::Card(create_picture(device, size)?, converter)
                }
            };
            self.route = Some((size, route));
        }
        match (&mut self.route, &mut picture) {
            (Some((_, Route::Card(from, converter))), Picture::Card(to)) => {
                upload(&self.device.1, from, pixels, size.0);
                converter.convert(from, 0, to).map_err(at("converter a imagem"))?;
            }
            (Some((_, Route::Plain(fitter))), Picture::Memory(to)) => {
                fitter.convert(pixels, size.0 as usize * 4, to)?;
            }
            _ => return Err("a imagem veio pelo caminho errado".into()),
        }
        let frame = RawFrame { picture, arrived };
        let _ = self.frames.send(match self.pacer.as_mut().map(|pacer| pacer.decide(arrived)) {
            None | Some(Decision::Send) => Message::Frame(frame),
            Some(Decision::HoldUntil(until)) => Message::Late(frame, until),
        });
        Ok(())
    }
}

/// Câmera ligada a um codificador. Uma de cada vez.
pub struct Tap {
    shared: Arc<Shared>,
    pub device: ID3D11Device,
    pub returns: Sender<Picture>,
}

impl Tap {
    pub fn new(
        shared: Arc<Shared>,
        device: Device,
        (output, fps): ((u32, u32), u32),
        is_plain: bool,
        frames: Sender<Message>,
    ) -> Result<Self> {
        let pool = if is_plain {
            Pool::in_memory(TEXTURES)
        } else {
            Pool::new(&device.0, output, TEXTURES).map_err(at("reservar as imagens"))?
        };
        let (encoder_device, returns) = (device.0.clone(), pool.returns());
        let is_faster = shared.fps.load(Ordering::Relaxed) > fps + 6;
        let pacer = is_faster.then(|| Pacer::new(fps));
        let outlet = Outlet { device, pool, output, route: None, pacer, frames };
        *lock(&shared.outlet) = Some(outlet);
        Ok(Self { shared, device: encoder_device, returns })
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        *lock(&self.shared.outlet) = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Vídeos com os cantos vermelho, verde, azul e branco, feitos por `tools/camera-test.ps1`.
    #[test]
    #[ignore = "precisa dos vídeos de tools/camera-test.ps1"]
    fn every_camera_format_arrives_upright_and_in_color() {
        start_media_foundation().unwrap();
        for name in ["h264.mp4", "mjpeg.avi", "yuy2.avi", "rgb.avi"] {
            let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/camera/");
            let quality = Quality { height: Some(720), fps: 30 };
            let mut source = Source::open(&format!("{FILE}{folder}{name}"), quality).unwrap();
            let (size, stride) = source.layout().unwrap();
            assert_eq!((size, source.fps), ((1280, 720), 30), "{name}");
            let sample = std::iter::from_fn(|| Some(source.read().unwrap())).flatten().next();
            let mut pixels = Vec::new();
            copy_pixels(&sample.unwrap(), size, stride, &mut pixels).unwrap();
            let at = |x: usize, y: usize| <[u8; 4]>::try_from(&pixels[(y * 1280 + x) * 4..][..4]);
            for ((x, y), expected) in [
                ((100, 100), [0, 0, 255, 255]),
                ((1180, 100), [0, 255, 0, 255]),
                ((100, 620), [255, 0, 0, 255]),
                ((1180, 620), [255, 255, 255, 255]),
            ] {
                let seen = at(x, y).unwrap();
                let near = seen.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 40);
                assert!(near, "{name} em {x},{y}: {seen:?}, esperado {expected:?}");
            }
        }
    }

    #[test]
    fn shape_is_kept_by_trimming_the_edges() {
        assert_eq!(filling((1280, 720), (1280, 720)), Area::whole((1280, 720)));
        let trimmed = Area { x: 4, y: 0, width: 1272, height: 720 };
        assert_eq!(filling((1280, 720), (848, 480)), trimmed);
        assert_eq!(filling((640, 480), (640, 480)), Area::whole((640, 480)));
    }

    #[test]
    fn picks_the_mode_closest_to_the_wish() {
        let mode = |width, height, fps, packed| Mode { size: (width, height), fps, packed };
        let modes = [
            mode(640, 480, 30, false),
            mode(1280, 720, 10, false),
            mode(1280, 720, 30, true),
            mode(1280, 960, 30, true),
            mode(1920, 1080, 5, false),
            mode(1920, 1080, 30, true),
        ];
        let best = |height, fps| {
            let wanted = Quality { height: Some(height), fps };
            *modes.iter().min_by_key(|mode| mode.distance(wanted)).unwrap()
        };
        assert_eq!(best(720, 30), modes[2]);
        assert_eq!(best(1080, 30), modes[5]);
        assert_eq!(best(480, 30), modes[0]);
        // Sem 60, vale o mais rápido que houver no tamanho certo.
        assert_eq!(best(720, 60), modes[2]);
        // Sem compressão ganha quando o resto empata.
        let plain = mode(1280, 720, 30, false);
        let wanted = Quality { height: Some(720), fps: 30 };
        assert!(plain.distance(wanted) < modes[2].distance(wanted));
    }
}
