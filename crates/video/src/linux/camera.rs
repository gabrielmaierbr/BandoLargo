//! Webcam, pelo Video4Linux.

use std::io::ErrorKind;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use bandolargo_clock as clock;
use v4l::buffer::Type;
use v4l::frameinterval::FrameIntervalEnum;
use v4l::framesize::FrameSizeEnum;
use v4l::io::traits::CaptureStream;
use v4l::prelude::MmapStream;
use v4l::video::Capture;
use v4l::video::capture::Parameters;
use v4l::{Device as Raw4, Format, FourCC};
use yuv::{YuvPackedImage, YuvRange, YuvStandardMatrix};
use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

use super::picture::{Order, Raw, Ring};
use super::publisher::Intake;
use crate::codec::{CameraInfo, CameraTrouble};
use crate::{Frame, Quality, Result, Screen};

/// Sem imagem por este tempo, a câmera parou.
const TIMEOUT: Duration = Duration::from_secs(3);
const BUFFERS: u32 = 4;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// O que a thread da câmera divide com quem a usa.
#[derive(Default)]
pub struct Shared {
    closed: AtomicBool,
    /// Tamanho da imagem, depois de aberta.
    size: Mutex<Option<(u32, u32)>>,
    trouble: Mutex<Option<CameraTrouble>>,
    intake: Mutex<Option<Intake>>,
}

impl Shared {
    /// Passa a mandar as imagens também para o codificador, no lugar do anterior.
    pub fn connect(&self, intake: Intake) {
        *lock(&self.intake) = Some(intake);
    }
}

/// Câmera ligada. Descartar a desliga.
pub struct Camera {
    pub(crate) shared: Arc<Shared>,
    pub(crate) quality: Quality,
}

/// Câmeras do computador. Cada uma pode aparecer várias vezes no sistema: só vale a que dá imagem.
pub fn cameras() -> Vec<CameraInfo> {
    let mut nodes = v4l::context::enum_devices();
    nodes.sort_by_key(v4l::context::Node::index);
    let found = nodes.iter().filter_map(|node| {
        let device = Raw4::with_path(node.path()).ok()?;
        choose_mode(&device, Quality { height: Some(720), fps: 30 }).ok()?;
        let id = node.path().to_str()?.to_owned();
        Some(CameraInfo { name: node.name().unwrap_or_else(|| id.clone()), id })
    });
    found.collect()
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
                *lock(&mine.trouble) = Some(explain(&*error));
            }
            *lock(&mine.intake) = None;
        });
        Self { shared, quality }
    }

    /// Tamanho do vídeo a enviar. `None` enquanto a câmera não abriu.
    pub fn output(&self) -> Option<(u32, u32)> {
        lock(&self.shared.size).map(|size| {
            let (width, height) = self.quality.output(size);
            // Os codificadores trabalham em blocos. Fora disto, sobraria uma faixa na borda.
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
        // A thread percebe na próxima imagem e desliga o aparelho.
        self.shared.closed.store(true, Ordering::Relaxed);
    }
}

fn explain(error: &(dyn std::error::Error + Send + Sync + 'static)) -> CameraTrouble {
    const BUSY: i32 = 16;
    const NO_DEVICE: i32 = 19;
    let Some(error) = error.downcast_ref::<std::io::Error>() else {
        return CameraTrouble::Failed(error.to_string());
    };
    match (error.kind(), error.raw_os_error()) {
        (ErrorKind::PermissionDenied, _) => CameraTrouble::Blocked,
        (_, Some(BUSY)) => CameraTrouble::Busy,
        (ErrorKind::NotFound, _) | (_, Some(NO_DEVICE)) => CameraTrouble::Gone,
        (ErrorKind::TimedOut, _) => CameraTrouble::Gone,
        _ => CameraTrouble::Failed(error.to_string()),
    }
}

/// Como a câmera entrega cada imagem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Jpeg,
    Yuyv,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Mode {
    kind: Kind,
    size: (u32, u32),
    /// Numerador e denominador do intervalo entre imagens.
    interval: (u32, u32),
}

impl Mode {
    fn fps(&self) -> f64 {
        f64::from(self.interval.1) / f64::from(self.interval.0.max(1))
    }

    /// Quanto falta para o pedido. O ritmo vale mais que o tamanho.
    fn distance(&self, quality: Quality) -> (u64, u64, bool) {
        let wanted = f64::from(quality.fps);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let slow = ((wanted - self.fps()).max(0.0) * 10.0) as u64;
        let lines = u64::from(quality.height.unwrap_or(u32::MAX));
        let height = u64::from(self.size.1);
        // Pequena demais perde nitidez. Grande demais só gasta.
        let size = if height < lines { (lines - height) * 4 } else { height - lines };
        (slow, size, self.kind == Kind::Yuyv)
    }
}

fn modes(device: &Raw4) -> std::io::Result<Vec<Mode>> {
    let mut modes = Vec::new();
    for format in device.enum_formats()? {
        let kind = match &format.fourcc.repr {
            b"MJPG" | b"JPEG" => Kind::Jpeg,
            b"YUYV" => Kind::Yuyv,
            _ => continue,
        };
        for size in device.enum_framesizes(format.fourcc)? {
            let sizes: Vec<_> = match size.size {
                FrameSizeEnum::Discrete(size) => vec![(size.width, size.height)],
                // Aceita qualquer tamanho até um limite.
                FrameSizeEnum::Stepwise(limit) => [(1920, 1080), (1280, 720), (640, 480)]
                    .into_iter()
                    .filter(|size| size.0 <= limit.max_width && size.1 <= limit.max_height)
                    .collect(),
            };
            for size in sizes {
                let intervals = device.enum_frameintervals(format.fourcc, size.0, size.1);
                let mut found = intervals.unwrap_or_default().into_iter().map(|it| {
                    let fastest = match it.interval {
                        FrameIntervalEnum::Discrete(interval) => interval,
                        FrameIntervalEnum::Stepwise(limit) => limit.min,
                    };
                    (fastest.numerator, fastest.denominator)
                });
                let first = found.next().unwrap_or((1, 30));
                let all = std::iter::once(first).chain(found);
                modes.extend(all.map(|interval| Mode { kind, size, interval }));
            }
        }
    }
    Ok(modes)
}

fn choose_mode(device: &Raw4, quality: Quality) -> Result<Mode> {
    let modes = modes(device)?;
    let best = modes.into_iter().min_by_key(|mode| mode.distance(quality));
    Ok(best.ok_or("a câmera não oferece nenhum formato conhecido")?)
}

fn run(id: &str, quality: Quality, shared: &Shared, screen: &Screen) -> Result<()> {
    let device = Raw4::with_path(Path::new(id))?;
    let mode = choose_mode(&device, quality)?;
    let fourcc = FourCC::new(if mode.kind == Kind::Jpeg { b"MJPG" } else { b"YUYV" });
    let format = device.set_format(&Format::new(mode.size.0, mode.size.1, fourcc))?;
    if format.fourcc != fourcc {
        return Err("a câmera recusou o formato".into());
    }
    let interval = v4l::Fraction::new(mode.interval.0, mode.interval.1);
    // Algumas câmeras só têm um ritmo, e recusam qualquer pedido.
    let _ = device.set_params(&Parameters::new(interval));
    let mut stream = MmapStream::with_buffers(&device, Type::VideoCapture, BUFFERS)?;
    stream.set_timeout(TIMEOUT);
    let size = (format.width, format.height);
    let (mut ring, mut failures) = (Ring::new(), 0);
    while !shared.closed.load(Ordering::Relaxed) {
        let (bytes, about) = stream.next()?;
        let used = bytes.get(..about.bytesused as usize).filter(|used| !used.is_empty());
        let captured_at = clock::now();
        let decode = |pixels: &mut [u8]| {
            let bytes = used.unwrap_or(bytes);
            match mode.kind {
                Kind::Jpeg => decode_jpeg(bytes, size, pixels),
                Kind::Yuyv => decode_yuyv(bytes, format.stride, size, pixels),
            }
        };
        let texture = match ring.write(size, decode) {
            Ok(Some(texture)) => texture,
            // A janela ainda usa todas: esta fica para trás.
            Ok(None) => continue,
            // Uma imagem estragada no cabo é comum. Muitas seguidas, não.
            Err(error) if failures > 30 => return Err(error),
            Err(_) => {
                failures += 1;
                continue;
            }
        };
        failures = 0;
        *lock(&shared.size) = Some(size);
        if let Some(intake) = &mut *lock(&shared.intake) {
            let pitch = size.0 as usize * 4;
            intake.push(Raw { data: texture.pixels(), pitch, size, order: Order::Rgbx });
        }
        let delay = Duration::from_nanos(clock::now().saturating_sub(captured_at));
        screen.publish(Frame { size, texture, captured_at }, delay);
    }
    Ok(())
}

fn decode_jpeg(bytes: &[u8], size: (u32, u32), pixels: &mut [u8]) -> Result<()> {
    let options = DecoderOptions::new_fast().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(bytes), options);
    decoder.decode_headers().map_err(|error| error.to_string())?;
    let found = decoder.dimensions().ok_or("imagem sem tamanho")?;
    if found != (size.0 as usize, size.1 as usize) {
        return Err("a imagem veio em outro tamanho".into());
    }
    Ok(decoder.decode_into(pixels).map_err(|error| error.to_string())?)
}

fn decode_yuyv(bytes: &[u8], stride: u32, size: (u32, u32), pixels: &mut [u8]) -> Result<()> {
    let image = YuvPackedImage {
        yuy: bytes,
        yuy_stride: stride.max(size.0 * 2),
        width: size.0,
        height: size.1,
    };
    let (range, matrix) = (YuvRange::Limited, YuvStandardMatrix::Bt601);
    Ok(yuv::yuyv422_to_rgba(&image, pixels, size.0 * 4, range, matrix)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_the_pace_and_then_the_size() {
        let mode =
            |kind, height, fps| Mode { kind, size: (height * 16 / 9, height), interval: (1, fps) };
        let all = [
            mode(Kind::Yuyv, 1080, 5),
            mode(Kind::Yuyv, 480, 30),
            mode(Kind::Jpeg, 1080, 30),
            mode(Kind::Jpeg, 720, 30),
            mode(Kind::Jpeg, 720, 60),
            mode(Kind::Yuyv, 720, 30),
        ];
        let best = |height, fps| {
            let quality = Quality { height: Some(height), fps };
            *all.iter().min_by_key(|mode| mode.distance(quality)).unwrap()
        };
        assert_eq!(best(1080, 30), all[2]);
        assert_eq!(best(720, 60), all[4]);
        assert_eq!(best(480, 30), all[1]);
        // Entre iguais, a que gasta menos o cabo.
        assert_eq!(best(720, 30), all[3]);
    }
}
