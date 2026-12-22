//! Da captura à textura da janela, com a placa de vídeo de verdade.
#![cfg(windows)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use bandolargo_video::{
    Broadcast, Camera, CameraTrouble, Codec, Device, Packet, Publisher, Quality, Region, Screen,
    Source, Viewer, cards, list, playable, preferred_adapter,
};

/// Transmite por `seconds` e mostra. Devolve o tamanho visto e quantos quadros passaram.
fn watch(
    source: &Source,
    region: Option<Region>,
    quality: Quality,
    codec: Codec,
    device: Device,
) -> ((u32, u32), u64) {
    Screen::set_window_adapter(preferred_adapter().unwrap());
    let screen = Arc::new(Screen::default());
    let asked = Arc::new(AtomicBool::new(false));
    let ask = asked.clone();
    let viewer = Viewer::start(screen.clone(), move || ask.store(true, Ordering::Relaxed));
    let count = Arc::new(AtomicU64::new(0));
    let (counter, bytes) = (count.clone(), Arc::new(AtomicU64::new(0)));
    let total = bytes.clone();
    let bitrate = quality.bitrate(source.size, codec);
    let (source, codecs) = (source.clone(), vec![codec]);
    let wanted = Broadcast { source, region, quality, codecs, bitrate, device };
    let publisher = Publisher::start(wanted, move |encoded| {
        let index = counter.fetch_add(1, Ordering::Relaxed);
        total.fetch_add(encoded.data.len() as u64, Ordering::Relaxed);
        viewer.push(Packet {
            codec: encoded.codec,
            data: encoded.data,
            is_keyframe: index == 0,
            contiguous: true,
            captured_at: encoded.captured_at,
        });
    });
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(100));
        if asked.swap(false, Ordering::Relaxed) {
            publisher.request_keyframe();
        }
    }
    assert_eq!(publisher.ended(), None);
    let frame = screen.latest().unwrap_or_else(|| panic!("nenhuma imagem: {:?}", screen.failure()));
    println!(
        "{codec:?} {quality:?}: envio {:?}, recepção {:?}, {} kbps",
        publisher.stats(),
        screen.stats(),
        bytes.load(Ordering::Relaxed) * 8 / 3000,
    );
    (frame.size, count.load(Ordering::Relaxed))
}

#[test]
#[ignore = "precisa de placa de vídeo e área de trabalho"]
fn screen_reaches_the_window_in_every_format() {
    let source = list().into_iter().next().unwrap();
    for codec in playable() {
        for (height, fps) in [(Some(1080), 60), (Some(720), 30), (Some(1080), 15), (None, 60)] {
            let quality = Quality { height, fps };
            let (size, frames) = watch(&source, None, quality, codec, Device::Automatic);
            assert_eq!(size, quality.output(source.size));
            assert!(frames <= u64::from(fps) * 3 + 10, "{frames}");
        }
    }
    let region = Region { x: 0.25, y: 0.25, width: 0.5, height: 0.25 };
    let quality = Quality { height: Some(1080), fps: 60 };
    let (size, _) = watch(&source, Some(region), quality, Codec::H264, Device::Automatic);
    assert_eq!(size, quality.output((source.size.0 / 2, source.size.1 / 4)));
}

#[test]
#[ignore = "precisa de placa de vídeo e de alguma janela aberta"]
fn window_is_shared_alone() {
    let source = list().into_iter().find(|source| source.process.is_some()).unwrap();
    let quality = Quality { height: Some(720), fps: 60 };
    let (size, _) = watch(&source, None, quality, Codec::H264, Device::Automatic);
    assert_eq!(size, quality.output(source.size));
}

#[test]
#[ignore = "precisa de placa de vídeo e área de trabalho"]
fn processor_and_named_card_work_too() {
    let source = list().into_iter().next().unwrap();
    let quality = Quality { height: Some(1080), fps: 60 };
    let mut devices = vec![Device::Processor, Device::Card("placa que não existe".into())];
    devices.extend(cards().into_iter().map(Device::Card));
    for device in devices {
        println!("{device:?}");
        let (size, frames) = watch(&source, None, quality, Codec::H264, device);
        assert_eq!(size, quality.output(source.size));
        assert!(frames > 0);
    }
}

/// Um vídeo faz o papel da webcam. Ver `tools/camera-test.ps1`.
#[test]
#[ignore = "precisa de placa de vídeo e dos vídeos de tools/camera-test.ps1"]
fn camera_shows_to_me_and_to_the_others() {
    Screen::set_window_adapter(preferred_adapter().unwrap());
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/camera/");
    let mut devices = vec![(Device::Automatic, Codec::H264), (Device::Processor, Codec::H264)];
    devices.extend(playable().contains(&Codec::Av1).then_some((Device::Automatic, Codec::Av1)));
    for (device, codec) in devices {
        let (mine, theirs) = (Arc::new(Screen::default()), Arc::new(Screen::default()));
        let quality = Quality { height: Some(480), fps: 30 };
        let camera = Camera::open(format!("file:{folder}mjpeg.avi"), quality, mine.clone());
        let wait = std::time::Instant::now();
        while camera.output().is_none() {
            assert!(wait.elapsed() < Duration::from_secs(5), "{:?}", camera.trouble());
            std::thread::sleep(Duration::from_millis(5));
        }
        let viewer = Viewer::start(theirs.clone(), || {});
        let count = Arc::new(AtomicU64::new(0));
        let counter = count.clone();
        let publisher =
            Publisher::camera(&camera, vec![codec], 1_500_000, device.clone(), move |encoded| {
                let is_keyframe = counter.fetch_add(1, Ordering::Relaxed) == 0;
                let (codec, data, captured_at) = (encoded.codec, encoded.data, encoded.captured_at);
                viewer.push(Packet { codec, data, is_keyframe, contiguous: true, captured_at });
            });
        let publisher = publisher.unwrap();
        std::thread::sleep(Duration::from_millis(2500));
        assert_eq!((publisher.ended(), camera.trouble()), (None, None));
        let count = count.load(Ordering::Relaxed);
        println!("{device:?} {codec:?}: {count} quadros, envio {:?}", publisher.stats());
        println!("  eu {:?}, os outros {:?}", mine.stats(), theirs.stats());
        // Para os outros, no tamanho pedido. Para mim, como a câmera entrega.
        assert_eq!(theirs.latest().expect("os outros não viram").size, (848, 480));
        assert_eq!(mine.latest().unwrap().size, (1280, 720));
        assert!(count > 45, "{count}");
        // Parar de enviar não desliga a prévia.
        drop(publisher);
        std::thread::sleep(Duration::from_millis(300));
        let before = mine.latest().unwrap().captured_at;
        std::thread::sleep(Duration::from_millis(200));
        assert!(mine.latest().unwrap().captured_at > before);
    }
    let gone = Camera::open("não existe".into(), Quality { height: None, fps: 30 }, Arc::default());
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(gone.trouble(), Some(CameraTrouble::Gone));
}
