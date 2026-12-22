//! Captura, codificação e exibição da tela, do começo ao fim na placa de vídeo.

mod codec;
mod frame;

#[cfg(windows)]
mod camera;
#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod decoder;
#[cfg(windows)]
mod encoder;
#[cfg(windows)]
mod gpu;
#[cfg(windows)]
mod nvenc;
#[cfg(windows)]
mod pace;
#[cfg(windows)]
mod publisher;
#[cfg(windows)]
mod software;
#[cfg(windows)]
mod sources;
#[cfg(windows)]
mod texture;
#[cfg(windows)]
mod timer;
#[cfg(windows)]
mod viewer;

#[cfg(windows)]
pub use camera::{Camera, cameras};
#[cfg(windows)]
pub use publisher::{Publisher, cards, playable, preferred_adapter};
#[cfg(windows)]
pub use sources::{list, measure, preview};
#[cfg(windows)]
pub use texture::{adapter, import};
#[cfg(windows)]
pub use viewer::Viewer;

#[cfg(not(windows))]
mod unsupported;
#[cfg(not(windows))]
pub use unsupported::{
    Camera, Publisher, Viewer, adapter, cameras, cards, import, list, measure, playable,
    preferred_adapter, preview,
};

pub use codec::{
    Broadcast, CameraInfo, CameraTrouble, Codec, Device, Encoded, Packet, Preview, Quality, Region,
    Source, SourceId, Stats, region_size,
};
pub use frame::{Frame, Screen, SharedTexture};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
