//! Recebe a tela pelo ScreenCaptureKit.

use nekoyobu_mac::{Capture, Image, Target};

use super::picture::{Order, Raw};

/// De onde a imagem vem.
pub type Origin = Target;

/// Captura em andamento. Descartar encerra.
pub struct Cast(#[allow(dead_code)] Capture);

pub fn raw(image: Image<'_>) -> Raw<'_> {
    Raw { data: image.data, pitch: image.pitch, size: image.size, order: Order::Bgrx }
}

impl Cast {
    /// `on_frame` roda em uma thread do sistema e precisa ser breve: a imagem é dele. Ele é
    /// descartado quando a captura acaba, por pedido, porque a janela fechou ou por uma falha.
    pub fn start(
        origin: Origin,
        fps: u32,
        mut on_frame: impl FnMut(Raw<'_>) + Send + 'static,
    ) -> Self {
        Self(Capture::start(origin, fps, move |image| {
            let raw = raw(image);
            if raw.is_whole() {
                on_frame(raw);
            }
        }))
    }
}
