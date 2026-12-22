//! De onde vêm os quadros: tela ou entrada padrão.

use std::error::Error;
use std::io::{ErrorKind, Read};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D};
use windows_capture::capture::{Context, GraphicsCaptureApiHandler};
use windows_capture::d3d11::create_d3d_device;
use windows_capture::frame::Frame as RawFrame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings as CaptureSettings,
};

use crate::Result;
use crate::container::Writer;
use crate::encoder::{Encoder, Frame, Message, Settings};
use crate::gpu::{Converter, Pool, nv12_len, share_between_threads, upload};
use crate::options::{Input, Options};
use crate::report::Report;

/// Um sendo codificado, um na fila e dois de folga.
const TEXTURES: usize = 4;
const TIMEOUT: Duration = Duration::from_secs(5);

pub fn run(options: &Options) -> Result<Report> {
    match options.input {
        Input::Screen => from_screen(options),
        Input::Stdin { width, height } => from_stdin(options, (width, height)),
    }
}

/// Codifica na thread atual até chegar o fim dos quadros.
fn encode(
    options: &Options,
    size: (u32, u32),
    device: &ID3D11Device,
    returns: &Sender<ID3D11Texture2D>,
    (sender, receiver): (Sender<Message>, &Receiver<Message>),
) -> Result<Report> {
    let settings = Settings { codec: options.codec, size, fps: options.fps, mbps: options.mbps };
    let writer = options
        .save
        .as_ref()
        .map(|path| Writer::create(path, options.codec, size, options.fps))
        .transpose()?;
    Encoder::new(device, settings)?.run(receiver, sender, returns, writer)
}

fn from_stdin(options: &Options, size: (u32, u32)) -> Result<Report> {
    let (device, context) = create_d3d_device()?;
    share_between_threads(&context)?;
    let pool = Pool::new(&device, size, TEXTURES)?;
    let returns = pool.returns();
    let (sender, receiver) = channel();
    let frames = sender.clone();
    let interval = options.paced.then(|| Duration::from_secs(1) / options.fps);
    let reader = thread::spawn(move || {
        let result = read_frames(&context, &pool, size, interval, &frames);
        let _ = frames.send(Message::End);
        result
    });
    let report = encode(options, size, &device, &returns, (sender, &receiver))?;
    reader.join().map_err(|_| "a leitura parou")??;
    Ok(report)
}

fn read_frames(
    context: &ID3D11DeviceContext,
    pool: &Pool,
    size: (u32, u32),
    interval: Option<Duration>,
    frames: &Sender<Message>,
) -> Result<()> {
    let mut data = vec![0; nv12_len(size)];
    let mut input = std::io::stdin().lock();
    let mut next = Instant::now();
    loop {
        match input.read_exact(&mut data) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => return Ok(()),
            Err(error) => return Err(error.into()),
        }
        let texture = pool.take(TIMEOUT).ok_or("o codificador parou de devolver texturas")?;
        if let Some(interval) = interval {
            thread::sleep(next.saturating_duration_since(Instant::now()));
            next = next.max(Instant::now()) + interval;
        }
        let arrived = Instant::now();
        upload(context, &texture, size, &data);
        if frames.send(Message::Frame(Frame { texture, arrived })).is_err() {
            return Ok(());
        }
    }
}

type HandlerError = Box<dyn Error + Send + Sync>;

struct Start {
    frames: Sender<Message>,
    size: (u32, u32),
    opened: Sender<(ID3D11Device, Sender<ID3D11Texture2D>)>,
}

struct Handler {
    frames: Sender<Message>,
    pool: Pool,
    converter: Converter,
    dropped: u32,
}

impl GraphicsCaptureApiHandler for Handler {
    type Flags = Start;
    type Error = HandlerError;

    fn new(context: Context<Self::Flags>) -> std::result::Result<Self, Self::Error> {
        let Start { frames, size, opened } = context.flags;
        let (device, context) = (context.device, context.device_context);
        share_between_threads(&context)?;
        let pool = Pool::new(&device, size, TEXTURES)?;
        let converter = Converter::new(&device, &context, size)?;
        opened.send((device, pool.returns()))?;
        Ok(Self { frames, pool, converter, dropped: 0 })
    }

    fn on_frame_arrived(
        &mut self,
        raw: &mut RawFrame,
        _control: InternalCaptureControl,
    ) -> std::result::Result<(), Self::Error> {
        let arrived = Instant::now();
        let Some(texture) = self.pool.try_take() else {
            self.dropped += 1;
            return Ok(());
        };
        self.converter.convert(raw.as_raw_texture(), &texture)?;
        let _ = self.frames.send(Message::Frame(Frame { texture, arrived }));
        Ok(())
    }
}

fn from_screen(options: &Options) -> Result<Report> {
    let monitor = Monitor::primary()?;
    let size = (monitor.width()?, monitor.height()?);
    let (sender, receiver) = channel();
    let (opened, device) = channel();
    let capture = Handler::start_free_threaded(CaptureSettings::new(
        monitor,
        CursorCaptureSettings::Default,
        DrawBorderSettings::WithoutBorder,
        SecondaryWindowSettings::Default,
        MinimumUpdateIntervalSettings::Default,
        DirtyRegionSettings::Default,
        ColorFormat::Bgra8,
        Start { frames: sender.clone(), size, opened },
    ))?;
    let (device, returns) = device.recv()?;
    let (frames, run_for) = (sender.clone(), options.run_for);
    let stopper = thread::spawn(move || {
        thread::sleep(run_for);
        let handler = capture.callback();
        let result = capture.stop().map_err(|error| error.to_string());
        let _ = frames.send(Message::End);
        result.map(|()| handler.lock().dropped)
    });
    let mut report = encode(options, size, &device, &returns, (sender, &receiver))?;
    report.dropped = stopper.join().map_err(|_| "a captura parou")??;
    Ok(report)
}
