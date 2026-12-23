//! O que está sendo enviado, para a própria pessoa ver.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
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
/// Com um jogo ocupando a placa, cada uma demora vários quadros. Esperar a anterior para pedir a
/// seguinte deixava a prévia aos trancos, e pedir mais que isto tirava quadros de quem assiste.
const AT_ONCE: usize = 2;

pub struct Mirror {
    /// Quem espera a placa é outra thread: a captura não pode parar.
    ready: Sender<(Arc<SharedTexture>, End)>,
    /// Quantas a placa ainda não terminou.
    waiting: Arc<AtomicUsize>,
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
        let waiting = Arc::new(AtomicUsize::new(0));
        let left = waiting.clone();
        thread::spawn(move || {
            for (texture, end) in pictures {
                if end.wait().is_ok() {
                    let frame = Frame { size, texture, captured_at: clock::now() };
                    screen.publish(frame, Duration::ZERO);
                }
                left.fetch_sub(1, Ordering::Relaxed);
            }
        });
        Some(Self {
            ready,
            waiting,
            ring: TextureRing::long(device, context).ok()?,
            converter: Converter::to_smaller_rgb(device, context, sent, size).ok()?,
            size,
            next: Instant::now(),
        })
    }

    /// `sent` é o quadro que vai para o codificador.
    pub fn show(&mut self, sent: &ID3D11Texture2D) -> Result<()> {
        let now = Instant::now();
        if now < self.next || self.waiting.load(Ordering::Relaxed) >= AT_ONCE {
            return Ok(());
        }
        self.next = now + INTERVAL;
        let converter = &self.converter;
        // Sem textura livre, a janela ainda desenha as anteriores.
        let written = self.ring.write_later(self.size, |to| converter.convert(sent, 0, to))?;
        if let Some(picture) = written {
            self.waiting.fetch_add(1, Ordering::Relaxed);
            let _ = self.ready.send(picture);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::gpu::create_device;
    use crate::{Broadcast, Codec, Publisher, Quality};

    /// Abra antes `cargo run --release -p prototipo-chamada --example jogo_simulado 40 1920 1080
    /// 24000`, que ocupa a placa inteira. Uma janela de mentira segura cada imagem por um tempo.
    #[test]
    #[ignore = "ocupa a placa de vídeo"]
    fn my_preview_keeps_up_with_a_heavy_game() {
        Screen::set_window_adapter(card_of(&create_device(None).unwrap().0).unwrap());
        let sources = crate::list();
        let game = sources.into_iter().find(|it| it.name.contains("simulado"));
        let mirror = Arc::<Screen>::default();
        let wanted = Broadcast {
            source: game.expect("abra o jogo simulado antes"),
            region: None,
            quality: Quality { height: Some(1080), fps: 60 },
            codecs: vec![Codec::H264],
            bitrate: 10_000_000,
            device: crate::Device::default(),
            mirror: Some(mirror.clone()),
        };
        let publisher = Publisher::start(wanted, |_| {});
        let started = Instant::now();
        let mut held: VecDeque<(Instant, Arc<Frame>)> = VecDeque::new();
        let (mut shown, mut last, mut longest) = (0, started, Duration::ZERO);
        while started.elapsed() < Duration::from_secs(8) {
            thread::sleep(Duration::from_millis(2));
            held.retain(|(at, _)| at.elapsed() < Duration::from_millis(100));
            let Some(frame) = mirror.latest() else { continue };
            if held.back().is_some_and(|(_, old)| Arc::ptr_eq(old, &frame)) {
                continue;
            }
            held.push_back((Instant::now(), frame));
            // O começo não conta.
            if started.elapsed() > Duration::from_secs(2) {
                shown += 1;
                longest = longest.max(last.elapsed());
            }
            last = Instant::now();
        }
        println!("prévia: {:.1} por segundo, maior espera {longest:?}", f64::from(shown) / 6.0);
        println!("enviado: {:?}", publisher.stats());
        drop(publisher);
        crate::settle(Duration::from_secs(3));
        assert!(shown > 6 * 20, "{shown}");
    }
}
