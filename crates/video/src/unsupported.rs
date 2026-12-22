//! Provisório até a etapa do Linux: nada para compartilhar nem assistir.

use std::sync::Arc;

use crate::{
    Broadcast, CameraInfo, CameraTrouble, Codec, Device, Encoded, Packet, Preview, Quality, Screen,
    SharedTexture, Source, SourceId, Stats,
};

pub fn list() -> Vec<Source> {
    Vec::new()
}

pub fn preview(_: &Source, _: (u32, u32)) -> Option<Preview> {
    None
}

pub fn measure(_: SourceId) -> Option<(u32, u32)> {
    None
}

pub fn cards() -> Vec<String> {
    Vec::new()
}

pub fn playable() -> Vec<Codec> {
    Vec::new()
}

pub fn preferred_adapter() -> Option<i64> {
    None
}

pub fn adapter(_: &wgpu::Device) -> Option<i64> {
    None
}

pub fn import(_: &wgpu::Device, _: &SharedTexture, _: wgpu::Extent3d) -> Option<wgpu::Texture> {
    None
}

pub fn cameras() -> Vec<CameraInfo> {
    Vec::new()
}

pub struct Camera;

impl Camera {
    pub fn open(_: String, _: Quality, _: Arc<Screen>) -> Self {
        Self
    }

    pub fn output(&self) -> Option<(u32, u32)> {
        None
    }

    pub fn trouble(&self) -> Option<CameraTrouble> {
        Some(CameraTrouble::Failed("webcam ainda não disponível neste sistema".into()))
    }
}

pub struct Publisher;

impl Publisher {
    pub fn camera(
        _: &Camera,
        _: Vec<Codec>,
        _: u32,
        _: Device,
        _: impl FnMut(Encoded) + Send + 'static,
    ) -> Option<Self> {
        None
    }
    pub fn start(_: Broadcast, _: impl FnMut(Encoded) + Send + 'static) -> Self {
        Self
    }

    pub fn set_bitrate(&self, _: u32) {}

    pub fn request_keyframe(&self) {}

    #[allow(clippy::option_option)]
    pub fn ended(&self) -> Option<Option<String>> {
        Some(Some("captura de tela ainda não disponível neste sistema".into()))
    }

    pub fn stats(&self) -> Stats {
        Stats::default()
    }
}

#[derive(Clone)]
pub struct Viewer;

impl Viewer {
    pub fn start(_: Arc<Screen>, _: impl Fn() + Send + 'static) -> Self {
        Self
    }

    pub fn push(&self, _: Packet) {}
}
