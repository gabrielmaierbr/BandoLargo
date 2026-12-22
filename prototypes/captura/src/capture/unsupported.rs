use std::sync::Arc;

use super::{CaptureError, Path};
use crate::frame::Shared;

/// Linux usará o portal ScreenCast com PipeWire.
pub struct Capture;

impl Capture {
    pub fn start(_shared: Arc<Shared>, _path: Path) -> Result<Self, CaptureError> {
        Err(CaptureError::Unsupported)
    }

    pub fn is_finished(&self) -> bool {
        true
    }

    pub fn stop(self) -> Result<(), CaptureError> {
        Ok(())
    }
}
