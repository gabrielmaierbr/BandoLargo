//! Tela, som dos programas e webcam no Mac, pelo ScreenCaptureKit e pelo AVFoundation. Vazio nos outros
//! sistemas.
#![cfg(target_os = "macos")]
#![allow(unsafe_code)] // Chamadas às bibliotecas da Apple.

mod camera;
mod screen;
pub mod sound;
mod video;

pub use camera::{Eye, Lens, Trouble, eyes};
pub use screen::{Capture, Listening, Shown, Target, can_capture, shown};
pub use video::Coder;

use objc2_core_media::CMSampleBuffer;
use objc2_core_video::{
    CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetHeight,
    CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress,
    CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress, kCVPixelFormatType_32BGRA,
};

/// Uma imagem do sistema, em BGRA. Só vale enquanto quem a recebe não volta.
#[derive(Clone, Copy)]
pub struct Image<'a> {
    pub data: &'a [u8],
    /// Bytes entre o começo de duas linhas.
    pub pitch: usize,
    pub size: (u32, u32),
}

/// Mostra a `see` a imagem de uma amostra. Sem imagem, nada mudou na tela.
fn with_image(sample: &CMSampleBuffer, see: &mut dyn FnMut(Image<'_>)) {
    // SAFETY: a amostra vive durante a chamada. A memória fica presa enquanto é lida.
    unsafe {
        let Some(buffer) = sample.image_buffer() else { return };
        if CVPixelBufferGetPixelFormatType(&buffer) != kCVPixelFormatType_32BGRA
            || CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags::ReadOnly) != 0
        {
            return;
        }
        let start = CVPixelBufferGetBaseAddress(&buffer).cast::<u8>().cast_const();
        let pitch = CVPixelBufferGetBytesPerRow(&buffer);
        let (width, height) = (CVPixelBufferGetWidth(&buffer), CVPixelBufferGetHeight(&buffer));
        let size = u32::try_from(width).ok().zip(u32::try_from(height).ok());
        if let Some(size) = size.filter(|_| !start.is_null() && width > 0 && height > 0) {
            let data = std::slice::from_raw_parts(start, pitch * height);
            see(Image { data, pitch, size });
        }
        CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags::ReadOnly);
    }
}
