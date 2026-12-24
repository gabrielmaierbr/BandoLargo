//! O som aberto do lado de fora: igual ao de dentro, sem demora, e sem parar por causa de lixo. Este
//! arquivo é o programa e a cópia presa: por isso não usa a bancada comum de testes.

use std::time::{Duration, Instant};

use bandolargo_audio::block::Block;
use bandolargo_audio::codec::{VoiceDecoder, VoiceEncoder};
use bandolargo_audio::outside;

fn voice(frame: usize) -> Block {
    let mut block = Block { len: 480, ..Block::empty() };
    for (at, sample) in block.samples[..480].iter_mut().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let time = (frame * 480 + at) as f32 / 48_000.0;
        *sample = 0.4 * (time * 900.0).sin() * (time * 20.0).sin();
    }
    block
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some(outside::WORD) {
        return outside::serve();
    }
    let mut encoder = VoiceEncoder::new(64_000).unwrap();
    let packets: Vec<_> =
        (0..2000).map(|frame| encoder.encode(&voice(frame)).unwrap().to_vec()).collect();
    // Antes de ligar, é aqui dentro.
    let mut inside = VoiceDecoder::new(1).unwrap();
    let start = Instant::now();
    outside::enable();
    while !outside::is_ready() {
        assert!(start.elapsed() < Duration::from_secs(10), "não ficou pronta");
        std::thread::sleep(Duration::from_millis(1));
    }
    println!("pronta em {:?}", start.elapsed());
    let mut beside = VoiceDecoder::new(1).unwrap();
    let mut times = Vec::new();
    for (at, packet) in packets.iter().enumerate() {
        let wanted = if at % 50 == 7 { inside.conceal(480, 0) } else { inside.decode(packet, 0) };
        let start = Instant::now();
        let made = if at % 50 == 7 { beside.conceal(480, 0) } else { beside.decode(packet, 0) };
        times.push(start.elapsed());
        assert_eq!(made.unwrap().samples(), wanted.unwrap().samples(), "quadro {at}");
    }
    times.sort_unstable();
    println!(
        "ida e volta: metade em {:?}, 99% em {:?}, a pior {:?}",
        times[1000], times[1980], times[1999]
    );
    assert!(times[1000] < Duration::from_millis(1) && times[1980] < Duration::from_millis(5));

    // Lixo não a derruba, nem atrapalha a voz de outra pessoa.
    let mut other = VoiceDecoder::new(2).unwrap();
    let mut seed = 9_u32;
    for len in 0..1200_usize {
        let trash: Vec<u8> = (0..len)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            })
            .collect();
        let made = other.decode(&trash, 0).unwrap();
        assert!(made.samples().iter().all(|it| it.abs() <= 1.0));
    }
    assert_eq!(
        beside.decode(&packets[1999], 0).unwrap().samples(),
        inside.decode(&packets[1999], 0).unwrap().samples()
    );
    assert!(outside::is_ready());

    // Se cair, outra toma o lugar sozinha. Quem a derruba três vezes deixa de ser ouvido, e os outros
    // continuam.
    for round in 1..=3 {
        outside::crash();
        assert_eq!(other.decode(&packets[0], 0).unwrap().len, 0);
        let start = Instant::now();
        while !outside::is_ready() {
            assert!(start.elapsed() < Duration::from_secs(5), "não voltou");
            std::thread::sleep(Duration::from_millis(1));
        }
        println!("queda {round}: voltou em {:?}", start.elapsed());
        assert_eq!(beside.decode(&packets[10], 0).unwrap().len, 480);
    }
    assert_eq!(other.decode(&packets[0], 0).unwrap().len, 0);
}
