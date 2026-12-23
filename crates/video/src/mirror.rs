//! O que está sendo enviado, para a própria pessoa ver.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bandolargo_clock as clock;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;

use crate::capture::Device;
use crate::codec::reduced;
use crate::gpu::{Converter, card_of};
use crate::texture::TextureRing;
use crate::{Frame, Result, Screen};

/// Basta para reconhecer o que os outros veem, sem pesar na placa.
const LARGEST: (u32, u32) = (1280, 720);
const INTERVAL: Duration = Duration::from_millis(32);

pub struct Mirror {
    screen: Arc<Screen>,
    ring: TextureRing,
    converter: Converter,
    size: (u32, u32),
    next: Instant,
}

impl Mirror {
    /// `None` quando a janela é desenhada por outra placa, que não abriria a imagem.
    pub fn new((device, context): &Device, sent: (u32, u32), screen: Arc<Screen>) -> Option<Self> {
        if Screen::window_adapter()? != card_of(device).ok()? {
            return None;
        }
        let size = reduced(sent, LARGEST);
        Some(Self {
            screen,
            ring: TextureRing::new(device, context).ok()?,
            converter: Converter::to_smaller_rgb(device, context, sent, size).ok()?,
            size,
            next: Instant::now(),
        })
    }

    /// `sent` é o quadro que vai para o codificador.
    pub fn show(&mut self, sent: &ID3D11Texture2D) -> Result<()> {
        let now = Instant::now();
        if now < self.next {
            return Ok(());
        }
        self.next = now + INTERVAL;
        let converter = &self.converter;
        // Sem textura livre, a janela ainda desenha as anteriores.
        if let Some(texture) = self.ring.write(self.size, |to| converter.convert(sent, 0, to))? {
            let frame = Frame { size: self.size, texture, captured_at: clock::now() };
            self.screen.publish(frame, Duration::ZERO);
        }
        Ok(())
    }
}
