//! Tela e som da tela entre três pessoas, com quadros de mentira.

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use bandolargo_clock as clock;
use bandolargo_network::{
    Codec, Event, Network, PeerId, Person, Picture, Room, Sink, Sinks, Stream,
};

#[derive(Default)]
struct Received {
    pictures: Vec<Picture>,
    sounds: usize,
    voices: usize,
}

type Shared = Arc<Mutex<Received>>;

struct Eye(Shared);

impl Sink for Eye {
    fn voice(&mut self, _: u64, _: &[u8], _: u64) -> u32 {
        self.0.lock().unwrap().voices += 1;
        0
    }

    fn sound(&mut self, _: u64, packet: &[u8], _: u64) {
        assert_eq!(packet, [9; 80]);
        self.0.lock().unwrap().sounds += 1;
    }

    fn picture(&mut self, picture: Picture) {
        self.0.lock().unwrap().pictures.push(picture);
    }
}

fn sinks(received: &Shared) -> Sinks {
    let received = received.clone();
    Box::new(move |_| Box::new(Eye(received.clone())))
}

fn until<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let limit = Instant::now() + Duration::from_secs(12);
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(Instant::now() < limit, "não aconteceu: {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn person(room: &Room, id: PeerId) -> Option<Person> {
    room.snapshot().people.into_iter().find(|person| person.id == id)
}

/// H.264 com cabeçalhos quando é completo. O conteúdo não importa para a rede.
fn picture(is_keyframe: bool, len: usize) -> Arc<[u8]> {
    let mut data = Vec::new();
    if is_keyframe {
        data.extend([0, 0, 0, 1, 0x67, 0x64, 0, 0x28, 1, 2, 3]);
        data.extend([0, 0, 0, 1, 0x68, 0xEE, 1, 2]);
    }
    data.extend([0, 0, 0, 1, if is_keyframe { 0x65 } else { 0x41 }]);
    data.extend(std::iter::repeat_n(0xAB, len));
    data.into()
}

const STREAM: Stream = Stream { size: (1920, 1080), fps: 60, has_sound: true };
const BITRATE: u32 = 6_000_000;

#[test]
fn screen_goes_only_to_who_is_watching() {
    let boxes: [Shared; 3] = Default::default();
    let network = Network::default;
    let host = Room::host("Ana", "Sala", (false, false), network(), sinks(&boxes[0])).unwrap();
    let invite = until("convite", || host.snapshot().invite);
    let join = |name, index: usize| {
        Room::join(invite.clone(), name, (false, false), network(), sinks(&boxes[index]))
    };
    let (bia, leo) = (join("Bia", 1), join("Leo", 2));
    let rooms = [&host, &bia, &leo];
    until("todos conectados", || {
        rooms
            .iter()
            .all(|room| {
                let people = room.snapshot().people;
                people.len() == 2 && people.iter().all(|person| person.connected)
            })
            .then_some(())
    });
    let id = |room: &Room, name: &str| {
        room.snapshot().people.iter().find(|person| person.name == name).unwrap().id
    };
    let (ana_id, bia_id) = (id(&bia, "Ana"), id(&host, "Bia"));

    // Bia, uma convidada, compartilha. Todos ficam sabendo, mas ninguém recebe sem pedir.
    host.set_plays(vec![Codec::H264]);
    bia.share(Some(STREAM), BITRATE);
    until("aviso", || person(&leo, bia_id)?.stream.filter(|stream| *stream == STREAM));
    until("formatos", || (person(&bia, ana_id)?.plays == [Codec::H264]).then_some(()));
    assert_eq!(bia.snapshot().video_limit, None);
    host.watch(bia_id, true);
    until("espectadora", || person(&bia, ana_id)?.watches_me.then_some(()));
    until("pedido de imagem", || {
        std::iter::from_fn(|| bia.poll()).any(|e| e == Event::KeyframeWanted).then_some(())
    });

    let media = bia.media();
    let started = clock::now();
    for index in 0..120 {
        media.picture(clock::now(), Codec::H264, picture(index == 0, 9_000));
        media.sound(clock::now(), &[9; 80]);
        media.voice(clock::now(), &[7; 40]);
        thread::sleep(Duration::from_millis(16));
    }
    until("quadros", || (boxes[0].lock().unwrap().pictures.len() >= 118).then_some(()));
    {
        let ana = boxes[0].lock().unwrap();
        assert!(ana.pictures[0].is_keyframe && !ana.pictures[1].is_keyframe);
        assert!(ana.pictures.iter().all(|picture| picture.contiguous));
        assert!(ana.pictures.iter().all(|picture| picture.captured_at + 50_000_000 > started));
        assert!(ana.pictures[1].data.len() >= 9_000 && ana.sounds >= 118);
        let leo = boxes[2].lock().unwrap();
        assert!(leo.pictures.is_empty() && leo.sounds == 0 && leo.voices >= 118);
    }
    let limit = until("banda", || bia.snapshot().video_limit);
    assert!((300_000..=BITRATE).contains(&limit), "{limit}");

    // Quem perdeu um quadro pede uma imagem completa.
    host.media().ask_keyframe(bia_id);
    until("novo pedido", || {
        std::iter::from_fn(|| bia.poll()).any(|e| e == Event::KeyframeWanted).then_some(())
    });

    // Sem espectadores, nada mais é enviado. No fim, todos são avisados.
    host.watch(bia_id, false);
    until("sem espectadores", || {
        (bia.snapshot().video_limit.is_none() && !person(&bia, ana_id)?.watches_me).then_some(())
    });
    bia.share(None, 0);
    until("fim", || person(&leo, bia_id)?.stream.is_none().then_some(()));
    until("aviso do fim", || {
        std::iter::from_fn(|| host.poll()).any(|e| e == Event::ShareEnded(bia_id)).then_some(())
    });
}
