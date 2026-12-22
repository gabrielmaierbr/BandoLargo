//! Windows Graphics Capture com cópia para a memória.
//!
//! É o caminho alternativo do plano, medido antes de tentar textura compartilhada.

use std::error::Error;
use std::sync::Arc;
use std::time::Instant;

use windows_capture::capture::{CaptureControl, Context, GraphicsCaptureApiHandler};
use windows_capture::frame::Frame as RawFrame;
use windows_capture::graphics_capture_api::InternalCaptureControl;
use windows_capture::monitor::Monitor;
use windows_capture::settings::{
    ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
    MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
};

use super::CaptureError;
use crate::frame::{Frame, Shared};

type HandlerError = Box<dyn Error + Send + Sync>;

struct Handler {
    shared: Arc<Shared>,
    sequence: u64,
    spare: Vec<u8>,
}

impl GraphicsCaptureApiHandler for Handler {
    type Flags = Arc<Shared>;
    type Error = HandlerError;

    fn new(context: Context<Self::Flags>) -> Result<Self, Self::Error> {
        Ok(Self { shared: context.flags, sequence: 0, spare: Vec::new() })
    }

    fn on_frame_arrived(
        &mut self,
        raw: &mut RawFrame,
        _control: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        let arrived = Instant::now();
        let mut buffer = raw.buffer()?;
        let (width, height, row_pitch) = (buffer.width(), buffer.height(), buffer.row_pitch());
        let mut pixels = std::mem::take(&mut self.spare);
        pixels.clear();
        pixels.extend_from_slice(buffer.as_raw_buffer());

        self.sequence += 1;
        let frame = Frame { sequence: self.sequence, width, height, row_pitch, pixels, arrived };
        self.spare = self.shared.publish(frame, arrived.elapsed()).unwrap_or_default();
        Ok(())
    }
}

pub struct Capture(CaptureControl<Handler, HandlerError>);

impl Capture {
    pub fn start(shared: Arc<Shared>) -> Result<Self, CaptureError> {
        let monitor = Monitor::primary().map_err(failed)?;
        let settings = Settings::new(
            monitor,
            CursorCaptureSettings::Default,
            DrawBorderSettings::Default,
            SecondaryWindowSettings::Default,
            MinimumUpdateIntervalSettings::Default,
            DirtyRegionSettings::Default,
            ColorFormat::Bgra8,
            shared,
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

fn failed(error: impl std::fmt::Display) -> CaptureError {
    CaptureError::Failed(error.to_string())
}
