//! O que está sendo enviado, para a própria pessoa ver.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use bandolargo_clock as clock;
use windows::Win32::Graphics::Direct3D11::ID3D11Texture2D;

use crate::capture::Device;
use crate::codec::reduced;
use crate::gpu::{Converter, card_of};
use crate::texture::{End, SharedTexture, TextureRing};
use crate::{Frame, Result, Screen};

/// Basta para reconhecer o que os outros veem, sem pesar na placa.
const LARGEST: (u32, u32) = (1280, 720);
/// Uns 30 por segundo, com folga para a variação da chegada.
const INTERVAL: Duration = Duration::from_millis(26);

pub struct Mirror {
    /// Quem espera a placa é outra thread: a captura não pode parar.
    ready: Sender<(Arc<SharedTexture>, End)>,
    /// A placa ainda não terminou a anterior.
    is_late: Arc<AtomicBool>,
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
        let (ready, pictures) = channel::<(Arc<SharedTexture>, End)>();
        let is_late = Arc::new(AtomicBool::new(false));
        let late = is_late.clone();
        thread::spawn(move || {
            for (texture, end) in pictures {
                if end.wait().is_ok() {
                    let frame = Frame { size, texture, captured_at: clock::now() };
                    screen.publish(frame, Duration::ZERO);
                }
                late.store(false, Ordering::Relaxed);
            }
        });
        Some(Self {
            ready,
            is_late,
            ring: TextureRing::new(device, context).ok()?,
            converter: Converter::to_smaller_rgb(device, context, sent, size).ok()?,
            size,
            next: Instant::now(),
        })
    }

    /// `sent` é o quadro que vai para o codificador.
    pub fn show(&mut self, sent: &ID3D11Texture2D) -> Result<()> {
        let now = Instant::now();
        if now < self.next || self.is_late.load(Ordering::Relaxed) {
            return Ok(());
        }
        self.next = now + INTERVAL;
        let converter = &self.converter;
        // Sem textura livre, a janela ainda desenha as anteriores.
        let written = self.ring.write_later(self.size, |to| converter.convert(sent, 0, to))?;
        if let Some(picture) = written {
            self.is_late.store(true, Ordering::Relaxed);
            let _ = self.ready.send(picture);
        }
        Ok(())
    }
}
