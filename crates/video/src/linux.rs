//! Tela, webcam e vídeo no Linux e no Mac.
//!
//! A imagem vem pela memória. A placa de vídeo a codifica em H.264, que todos os programas entendem, ou
//! o processador, se não houver uma que saiba, e ele a decodifica. A janela a desenha com a placa, pelo Vulkan ou pelo Metal.

#[cfg_attr(target_os = "macos", path = "mac/camera.rs")]
mod camera;
mod card;
#[cfg_attr(target_os = "macos", path = "mac/cast.rs")]
mod cast;
mod codec;
#[cfg_attr(target_os = "macos", path = "mac/picks.rs")]
mod picks;
mod picture;
mod player;
mod publisher;
#[cfg(all(test, target_os = "linux"))]
mod source;
mod viewer;

use crate::{Codec, Preview, Source};

pub use camera::{Camera, cameras};
pub use picks::{list, measure, pick};
pub use picture::{SharedTexture, import, refresh};
pub use player::Player;
pub use publisher::Publisher;
pub use viewer::Viewer;

/// Formatos que este computador consegue mostrar.
pub fn playable() -> Vec<Codec> {
    vec![Codec::H264]
}

/// Com mais de uma, o programa usa a primeira que aceitar: não há o que escolher.
pub const fn cards() -> Vec<String> {
    Vec::new()
}

pub const fn preferred_adapter() -> Option<i64> {
    None
}

/// Quem decodifica é o processador: tanto faz a placa da janela.
pub const fn adapter(_: &wgpu::Device) -> Option<i64> {
    None
}

/// Imagem reduzida do que foi escolhido, que cabe em `limit`. Espera o primeiro quadro.
pub fn preview(source: &Source, limit: (u32, u32)) -> Option<Preview> {
    let (sender, first) = std::sync::mpsc::sync_channel(1);
    let origin = picks::origin(source.id)?;
    let id = source.id;
    let cast = cast::Cast::start(origin, 30, move |raw| {
        picks::set_size(id, raw.size);
        let _ = sender.try_send(raw.to_preview(limit));
    });
    let preview = first.recv_timeout(std::time::Duration::from_secs(3)).ok();
    drop(cast);
    preview
}

/// Aqui quem codifica é o processador, e sair no meio não prende nada.
pub const fn settle(_: std::time::Duration) {}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::thread::sleep;
    use std::time::Duration;

    use super::*;
    use crate::{Broadcast, Device, Packet, Quality, Region, Screen};

    /// Outro programa mostra um vídeo pelo PipeWire, e ele é captado, codificado, decodificado e
    /// publicado.
    #[test]
    #[ignore = "precisa do PipeWire"]
    fn what_another_program_shows_reaches_the_window() {
        let id = picks::keep(false, source::show(), (0, 0), None);
        let mut source = list().remove(0);
        assert_eq!((source.id, measure(id)), (id, None));
        let picture = preview(&source, (480, 270)).expect("nenhuma imagem");
        assert_eq!(picture.size, (480, 270));
        // A metade da direita é vermelha.
        assert_eq!(picture.pixels[479 * 4..480 * 4], [220, 0, 0, 255]);
        source.size = measure(id).unwrap();
        assert_eq!(source.size, (1280, 720));

        let half = Region { x: 0.5, y: 0.0, width: 0.5, height: 1.0 };
        for (region, height, size) in [
            (None, None, (1280, 720)),
            (None, Some(480), (852, 480)),
            (Some(half), None, (640, 720)),
        ] {
            let quality = Quality { height, fps: 60 };
            let screen = Arc::new(Screen::default());
            let mine = Arc::new(Screen::default());
            let sent = Arc::new(AtomicU32::new(0));
            let count = sent.clone();
            let viewer = Viewer::start(screen.clone(), || {});
            let keep = viewer.clone();
            let wanted = Broadcast {
                source: source.clone(),
                region,
                quality,
                codecs: vec![Codec::Av1, Codec::H264],
                bitrate: 4_000_000,
                device: Device::Automatic,
                mirror: Some(mine.clone()),
            };
            assert_eq!(wanted.output(), size);
            let publisher = Publisher::start(wanted, move |encoded| {
                viewer.push(Packet {
                    codec: encoded.codec,
                    data: encoded.data,
                    is_keyframe: count.fetch_add(1, Ordering::Relaxed) == 0,
                    contiguous: true,
                    captured_at: encoded.captured_at,
                });
            });
            sleep(Duration::from_millis(3500));
            assert_eq!((publisher.ended(), screen.failure()), (None, None));
            println!("{size:?}: envio {:?}, recepção {:?}", publisher.stats(), screen.stats());
            let frame = screen.latest().expect("nada apareceu");
            assert_eq!(frame.size, size);
            let corner = (size.0 as usize - 8) * 4;
            let red = &frame.texture.pixels()[corner..corner + 3];
            assert!(red[0].abs_diff(220) < 12 && red[1] < 14 && red[2] < 14, "{red:?}");
            assert!(screen.stats().fps > 45.0);
            // A própria pessoa vê o mesmo, reduzido.
            let frame = mine.latest().expect("sem prévia");
            assert!(frame.size.0 <= 960 && frame.size.1 <= 540, "{:?}", frame.size);
            let end = frame.size.0 as usize * 4;
            assert_eq!(frame.texture.pixels()[end - 4..end], [220, 0, 0, 255]);
            // Um pedido durante a transmissão, e a taxa.
            publisher.set_bitrate(1_000_000);
            publisher.request_keyframe();
            sleep(Duration::from_millis(500));
            assert!(screen.stats().fps > 10.0 && sent.load(Ordering::Relaxed) > 40);
            drop((publisher, keep));
        }
        let gone = Broadcast {
            source: Source { id: crate::SourceId::Window(999), ..source },
            region: None,
            quality: Quality { height: None, fps: 30 },
            codecs: vec![Codec::H264],
            bitrate: 1_000_000,
            device: Device::Automatic,
            mirror: None,
        };
        let publisher = Publisher::start(gone, |_| {});
        sleep(Duration::from_millis(200));
        assert!(matches!(publisher.ended(), Some(Some(_))));
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::sync::Arc;
    use std::thread::sleep;
    use std::time::Duration;

    use super::*;
    use crate::{Broadcast, Device, Packet, Quality, Screen};

    /// A tela é captada, codificada, decodificada e publicada, como em uma chamada.
    #[test]
    #[ignore = "usa a tela deste computador"]
    fn the_screen_reaches_the_window() {
        let source = list().into_iter().find(|it| it.is_primary).expect("nenhuma tela");
        assert_eq!(measure(source.id), Some(source.size));
        let picture = preview(&source, (480, 270)).expect("nenhuma imagem");
        assert!(picture.pixels.len() == (picture.size.0 * picture.size.1 * 4) as usize);
        let screen = Arc::new(Screen::default());
        let viewer = Viewer::start(screen.clone(), || {});
        let keep = viewer.clone();
        let wanted = Broadcast {
            source,
            region: None,
            quality: Quality { height: Some(720), fps: 30 },
            codecs: vec![Codec::H264],
            bitrate: 4_000_000,
            device: Device::Automatic,
            mirror: None,
        };
        let size = wanted.output();
        let mut is_first = true;
        let publisher = Publisher::start(wanted, move |encoded| {
            viewer.push(Packet {
                codec: encoded.codec,
                data: encoded.data,
                is_keyframe: std::mem::take(&mut is_first),
                contiguous: true,
                captured_at: encoded.captured_at,
            });
        });
        sleep(Duration::from_secs(5));
        println!("{size:?}: envio {:?}, recepção {:?}", publisher.stats(), screen.stats());
        assert_eq!((publisher.ended(), screen.failure()), (None, None));
        assert_eq!(screen.latest().expect("nada apareceu").size, size);
        drop((publisher, keep));
    }
}
