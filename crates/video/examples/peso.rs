//! Transmite o primeiro monitor, ou uma janela, por um tempo, para medir de fora quanto a placa trabalha.
//! `peso <av1|h264> <altura> <fps> <Mbps> <prévia 0|1> <segundos> <monitor|parte do nome da janela>`
#[cfg(windows)]
fn main() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    use bandolargo_video::{
        Broadcast, Codec, Device, Publisher, Quality, Screen, list, preferred_adapter,
    };
    let all: Vec<_> = std::env::args().skip(1).collect();
    let number = |at: usize| all[at].parse::<u32>().unwrap();
    Screen::set_window_adapter(preferred_adapter().unwrap());
    let codec = if all[0] == "av1" { Codec::Av1 } else { Codec::H264 };
    let bytes = Arc::new(AtomicU64::new(0));
    let total = bytes.clone();
    let wanted = Broadcast {
        source: list()
            .into_iter()
            .find(|it| all[6] == "monitor" || it.name.contains(&all[6]))
            .unwrap(),
        region: None,
        quality: Quality { height: Some(number(1)), fps: number(2) },
        codecs: vec![codec],
        bitrate: number(3) * 1_000_000,
        device: Device::Automatic,
        mirror: (number(4) == 1).then(Arc::default),
    };
    eprintln!(
        "{} {:?}",
        wanted.source.name.chars().take(14).collect::<String>(),
        wanted.source.size
    );
    let publisher = Publisher::start(wanted, move |encoded| {
        total.fetch_add(encoded.data.len() as u64, Ordering::Relaxed);
    });
    let seconds = u64::from(number(5));
    std::thread::sleep(Duration::from_secs(seconds));
    println!(
        "{:?} {:?} {} kbps",
        publisher.stats(),
        publisher.ended(),
        bytes.load(Ordering::Relaxed) * 8 / 1000 / seconds
    );
    drop(publisher);
    bandolargo_video::settle(Duration::from_secs(3));
}
#[cfg(not(windows))]
fn main() {}
