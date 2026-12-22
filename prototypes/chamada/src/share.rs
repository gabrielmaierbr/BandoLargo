//! Compartilha o monitor principal: captura, codifica e entrega à conexão.

use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::Instant;

use prototipo_video::encoder::{Encoder, Frame, Message, Settings};
use prototipo_video::gpu::{Converter, Pool, share_between_threads};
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

const TEXTURES: usize = 5;
const FPS: u32 = 60;
const START_MBPS: u32 = 6;

/// Encerra o compartilhamento ao ser descartado.
pub struct Share(Sender<Message>);

impl Drop for Share {
    fn drop(&mut self) {
        let _ = self.0.send(Message::End);
    }
}

/// Começa a compartilhar no primeiro formato de `codecs` que a placa codificar.
pub fn start(codecs: Vec<Codec>, commands: Sender<Command>, state: Arc<State>) -> Share {
    let (messages, received) = channel();
    let share = Share(messages.clone());
    thread::spawn(move || {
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
    share
}

fn run(
    codecs: &[Codec],
    messages: Sender<Message>,
    received: &std::sync::mpsc::Receiver<Message>,
    commands: &Sender<Command>,
    state: &State,
) -> Result<()> {
    let monitor = Monitor::primary()?;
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
        MinimumUpdateIntervalSettings::Default,
        DirtyRegionSettings::Default,
        ColorFormat::Bgra8,
        Start { frames: messages.clone(), size, opened },
    ))?;
    let (device, returns) = device.recv()?;
    let result = open(&device, codecs, size).and_then(|(encoder, codec)| {
        state.update(|details| {
            details.encoder = Some(encoder.name().to_owned());
            details.screen_error = None;
        });
        commands.send(Command::Sharing(Some(messages.clone())))?;
        encoder.run(received, messages, &returns, &mut |output| {
            Ok(commands.send(Command::Video(clock::at(output.arrived), codec, output.data))?)
        })
    });
    capture.stop().map_err(|error| error.to_string())?;
    result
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
}

struct Handler {
    frames: Sender<Message>,
    pool: Pool,
    converter: Converter,
}

impl GraphicsCaptureApiHandler for Handler {
    type Flags = Start;
    type Error = Box<dyn Error + Send + Sync>;

    fn new(context: Context<Self::Flags>) -> Result<Self> {
        let Start { frames, size, opened } = context.flags;
        let (device, context) = (context.device, context.device_context);
        share_between_threads(&context)?;
        let pool = Pool::new(&device, size, TEXTURES)?;
        let converter = Converter::to_nv12(&device, &context, size)?;
        opened.send((device, pool.returns()))?;
        Ok(Self { frames, pool, converter })
    }

    fn on_frame_arrived(&mut self, raw: &mut RawFrame, _: InternalCaptureControl) -> Result<()> {
        let arrived = Instant::now();
        // Sem textura livre, o codificador está atrasado: melhor perder este quadro.
        if let Some(texture) = self.pool.try_take() {
            self.converter.convert(raw.as_raw_texture(), 0, &texture)?;
            let _ = self.frames.send(Message::Frame(Frame { texture, arrived }));
        }
        Ok(())
    }
}
