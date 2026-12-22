//! Windows Graphics Capture, com o quadro na placa de vídeo ou copiado para a memória.

use std::error::Error;
use std::sync::Arc;
use std::time::Instant;

use windows_capture::capture::{CaptureControl, Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame as RawFrame;
use windows_capture::graphics_capture_api::{GraphicsCaptureApi, InternalCaptureControl};
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
};

use super::{CaptureError, Path};
use crate::frame::{Frame, Pixels, Shared};
use crate::gpu::TextureRing;

type HandlerError = Box<dyn Error + Send + Sync>;

struct Handler {
    shared: Arc<Shared>,
    /// `None` quando os quadros passam pela memória.
    ring: Option<TextureRing>,
    spare: Vec<u8>,
}

impl GraphicsCaptureApiHandler for Handler {
    type Flags = (Arc<Shared>, Path);
    type Error = HandlerError;

    fn new(context: Context<Self::Flags>) -> Result<Self, Self::Error> {
        let (shared, path) = context.flags;
        let ring = match path {
            Path::Gpu => TextureRing::new(&context.device, &context.device_context)
                .inspect_err(report_fallback)
                .ok(),
            Path::Memory => None,
        };
        Ok(Self { shared, ring, spare: Vec::new() })
    }

    fn on_frame_arrived(
        &mut self,
        raw: &mut RawFrame,
        _control: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        let arrived = Instant::now();
        let Some(pixels) = self.pixels(raw)? else { return Ok(()) };
        let frame = Frame { width: raw.width(), height: raw.height(), pixels, arrived };
        if let Some(bytes) = self.shared.publish(frame, arrived.elapsed()) {
            self.spare = bytes;
        }
        Ok(())
    }
}

impl Handler {
    /// `None` quando a janela está atrasada e o quadro deve ser descartado.
    fn pixels(&mut self, raw: &mut RawFrame) -> Result<Option<Pixels>, HandlerError> {
        if self.shared.is_gpu_rejected() {
            self.ring = None;
        }
        if let Some(ring) = &mut self.ring {
            match ring.copy(raw.as_raw_texture(), (raw.width(), raw.height())) {
                Ok(texture) => return Ok(texture.map(Pixels::Gpu)),
                Err(error) => {
                    report_fallback(&error);
                    self.ring = None;
                }
            }
        }
        let mut buffer = raw.buffer()?;
        let mut bytes = std::mem::take(&mut self.spare);
        bytes.clear();
        bytes.extend_from_slice(buffer.as_raw_buffer());
        Ok(Some(Pixels::Memory { row_pitch: buffer.row_pitch(), bytes }))
    }
}

fn report_fallback(error: &windows::core::Error) {
    eprintln!("captura pela GPU indisponível, usando a memória: {error}");
}

pub struct Capture(CaptureControl<Handler, HandlerError>);

impl Capture {
    pub fn start(shared: Arc<Shared>, path: Path) -> Result<Self, CaptureError> {
        let monitor = Monitor::primary().map_err(failed)?;
        let settings = Settings::new(
            monitor,
            CursorCaptureSettings::Default,
            border_settings(),
            SecondaryWindowSettings::Default,
            MinimumUpdateIntervalSettings::Default,
            DirtyRegionSettings::Default,
            ColorFormat::Bgra8,
            (shared, path),
        );
        Handler::start_free_threaded(settings).map(Self).map_err(failed)
    }

    /// A captura pode acabar sozinha, por exemplo se o monitor for desligado.
    pub fn is_finished(&self) -> bool {
        self.0.is_finished()
    }

    pub fn stop(self) -> Result<(), CaptureError> {
        self.0.stop().map_err(failed)
    }
}

/// Sem a borda amarela que o Windows desenha em volta da tela capturada.
///
/// O Windows 10 não permite retirá-la. Lá será preciso capturar por Desktop Duplication.
fn border_settings() -> DrawBorderSettings {
    match GraphicsCaptureApi::is_border_settings_supported() {
        Ok(true) => DrawBorderSettings::WithoutBorder,
        _ => DrawBorderSettings::Default,
    }
}

fn failed(error: impl std::fmt::Display) -> CaptureError {
    CaptureError::Failed(error.to_string())
}
