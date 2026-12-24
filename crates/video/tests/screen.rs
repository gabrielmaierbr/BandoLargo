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
    let mirror = None;
    let wanted = Broadcast { source, region, quality, codecs, bitrate, device, mirror };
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

/// Finge as falhas das placas antigas. Um processo para cada, porque o programa se lembra do
/// caminho que funcionou: `BANDO_FAULT=codificar`, `calar` ou `converter,codificar`.
#[test]
#[ignore = "precisa de placa de vídeo, área de trabalho e BANDO_FAULT"]
fn sharing_survives_a_card_that_fails() {
    let fault = std::env::var("BANDO_FAULT").expect("defina BANDO_FAULT");
    Screen::set_window_adapter(preferred_adapter().unwrap());
    let source = list().into_iter().next().unwrap();
    let quality = Quality { height: Some(720), fps: 60 };
    let size = quality.output(source.size);
    // A segunda já começa pelo caminho certo.
    for limit in [Duration::from_secs(8), Duration::from_secs(2)] {
        let screen = Arc::new(Screen::default());
        let viewer = Viewer::start(screen.clone(), || {});
        let count = Arc::new(AtomicU64::new(0));
        let counter = count.clone();
        let wanted = Broadcast {
            source: source.clone(),
            region: None,
            quality,
            codecs: playable(),
            bitrate: 5_000_000,
            device: Device::Automatic,
            mirror: None,
        };
        let publisher = Publisher::start(wanted, move |encoded| {
            let is_keyframe = counter.fetch_add(1, Ordering::Relaxed) == 0;
            let (codec, data, captured_at) = (encoded.codec, encoded.data, encoded.captured_at);
            viewer.push(Packet { codec, data, is_keyframe, contiguous: true, captured_at });
        });
        let start = std::time::Instant::now();
        while screen.latest().is_none() {
            assert_eq!(publisher.ended(), None);
            assert!(start.elapsed() < limit, "{fault}: {:?}", screen.failure());
            std::thread::sleep(Duration::from_millis(5));
        }
        println!("{fault}: primeira imagem em {:?}", start.elapsed());
        std::thread::sleep(Duration::from_secs(2));
        let sent = publisher.stats();
        println!("  {} quadros, {sent:?}", count.load(Ordering::Relaxed));
        assert_eq!((screen.latest().unwrap().size, publisher.ended()), (size, None));
        assert!(sent.codec.is_none_or(|codec| codec == Codec::H264));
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

/// Quanto do processador este programa usou, em segundos.
fn processor_time() -> f64 {
    let output = std::process::Command::new("powershell")
        .args(["-NoProfile", "-Command"])
        .arg(format!("[int](1000 * (Get-Process -Id {}).CPU)", std::process::id()))
        .output()
        .unwrap();
    let milliseconds: f64 = String::from_utf8_lossy(&output.stdout).trim().parse().unwrap();
    milliseconds / 1000.0
}

/// Antes, abrir o jogo simulado a 100 ou mais quadros por segundo.
#[test]
#[ignore = "precisa de placa de vídeo e do jogo simulado"]
fn high_rates_in_every_format() {
    let source = list().into_iter().find(|it| it.name.contains("simulado")).expect("abra o jogo");
    for codec in [Codec::H264, playable()[0]] {
        for (height, fps) in [(1080, 75), (1080, 90), (1440, 75), (1440, 90)] {
            let quality = Quality { height: Some(height), fps };
            let (size, frames) = watch(&source, None, quality, codec, Device::Automatic);
            println!("{height}p{fps} {codec:?}: {size:?}, {frames} quadros em 3 s");
            // Os primeiros instantes são de preparo.
            assert!(frames > u64::from(fps) * 2, "{height}p{fps} {codec:?}: {frames}");
        }
    }
}

/// Mede resoluções altas e várias telas assistidas ao mesmo tempo. Antes, em outra janela:
/// `cargo run --release -p ensaios --example jogo_simulado 90 3840 2160`
///
/// Quem assiste a três telas decodifica três vezes. Aqui são cópias da mesma, o que dá o mesmo
/// trabalho sem precisar de três computadores enviando.
#[test]
#[ignore = "precisa de placa de vídeo e do jogo simulado em 4K"]
fn high_resolutions_and_several_screens() {
    Screen::set_window_adapter(preferred_adapter().unwrap());
    let source = list().into_iter().find(|it| it.name.contains("simulado")).expect("abra o jogo");
    println!("fonte {:?}", source.size);
    let av1 = playable()[0];
    let mut cases = vec![(1440, Codec::H264, 1), (2160, Codec::H264, 1)];
    for viewers in [1, 3, 4] {
        cases.extend([(1080, av1, viewers), (1440, av1, viewers), (2160, av1, viewers)]);
    }
    for (height, codec, count) in cases {
        let quality = Quality { height: Some(height), fps: 60 };
        let screens: Vec<_> = (0..count).map(|_| Arc::new(Screen::default())).collect();
        let asked = Arc::new(AtomicBool::new(false));
        let start = |screen: &Arc<Screen>| {
            let ask = asked.clone();
            Viewer::start(screen.clone(), move || ask.store(true, Ordering::Relaxed))
        };
        let viewers: Vec<_> = screens.iter().map(start).collect();
        let (bytes, frames) = (Arc::new(AtomicU64::new(0)), AtomicU64::new(0));
        let total = bytes.clone();
        let wanted = Broadcast {
            source: source.clone(),
            region: None,
            quality,
            codecs: vec![codec],
            bitrate: quality.bitrate(source.size, codec),
            device: Device::Automatic,
            mirror: None,
        };
        let publisher = Publisher::start(wanted, move |encoded| {
            let is_keyframe = frames.fetch_add(1, Ordering::Relaxed) == 0;
            total.fetch_add(encoded.data.len() as u64, Ordering::Relaxed);
            for viewer in &viewers {
                viewer.push(Packet {
                    codec: encoded.codec,
                    data: encoded.data.clone(),
                    is_keyframe,
                    contiguous: true,
                    captured_at: encoded.captured_at,
                });
            }
        });
        std::thread::sleep(Duration::from_millis(1500));
        let (before, sent) = (processor_time(), bytes.load(Ordering::Relaxed));
        let since = std::time::Instant::now();
        std::thread::sleep(Duration::from_millis(3000));
        let time = since.elapsed().as_secs_f64();
        let used = 100.0 * (processor_time() - before) / since.elapsed().as_secs_f64();
        #[allow(clippy::cast_precision_loss)]
        let rate = (bytes.load(Ordering::Relaxed) - sent) as f64 * 8e-6 / time;
        let out = publisher.stats();
        let seen: Vec<_> = screens.iter().map(|screen| screen.stats()).collect();
        let slowest = seen.iter().map(|stats| stats.fps).fold(f32::MAX, f32::min);
        let delay = seen.iter().map(|stats| stats.delay).max().unwrap();
        println!(
            "{height}p60 {codec:?} x{count}: envia {:.1} FPS em {:?}, vê {slowest:.1} FPS, atraso \
             {delay:?}, {rate:.1} Mbps, {used:.0}% de um núcleo",
            out.fps, out.delay
        );
        assert_eq!((publisher.ended(), out.size), (None, quality.output(source.size)));
        assert!(screens.iter().all(|screen| screen.failure().is_none()));
    }
}
