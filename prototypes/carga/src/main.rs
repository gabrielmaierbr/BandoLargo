//! Pessoas de mentira para encher uma sala: falam o tempo todo e assistem a quem compartilhar.
//!
//! - `carga abrir <pessoas> <segundos> <pasta Data>`: abre uma sala pelo ponto de encontro e a
//!   guarda em “Minhas salas” do programa daquela pasta, que pode então entrar nela.
//! - `carga entrar <pessoas> <segundos> <convite>`: entra em uma sala aberta.
//!
//! No fim, conta o que cada uma recebeu da pessoa de verdade, que se chama como não começar com
//! “Robô”.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::thread;
use std::time::{Duration, Instant};

use bandolargo_clock as clock;
use bandolargo_network::{
    Codec, Event, Feed, Invite, Network, PeerId, Person, Picture, Room, Sink, Sinks,
};
use bandolargo_storage::{SavedRoom, Settings, Store};

const SERVER: &str = "bandolargo-servidor.gmaier.com.br";
const VOICE: Duration = Duration::from_millis(20);

#[derive(Default)]
struct Eyes {
    pictures: AtomicU64,
    bytes: AtomicU64,
    broken: AtomicU64,
    /// Soma dos atrasos dos quadros, em microssegundos.
    delay: AtomicU64,
}

struct Seat(Arc<Eyes>);

impl Sink for Seat {
    fn voice(&mut self, _: u64, _: &[u8], _: u64) -> u32 {
        0
    }

    fn picture(&mut self, _: Feed, picture: Picture) {
        let delay = clock::now().saturating_sub(picture.captured_at) / 1000;
        self.0.pictures.fetch_add(1, Relaxed);
        self.0.bytes.fetch_add(picture.data.len() as u64, Relaxed);
        self.0.delay.fetch_add(delay, Relaxed);
        self.0.broken.fetch_add(u64::from(!picture.contiguous), Relaxed);
    }
}

struct Robot {
    room: Room,
    eyes: Arc<Eyes>,
    /// Voz recebida e perdida até começar a contar.
    before: (u32, u32),
}

/// Um segundo de voz de mentira, muito baixa, para não tocar alto em quem mede.
fn speech() -> Vec<Vec<u8>> {
    let mut encoder =
        opus::Encoder::new(48_000, opus::Channels::Mono, opus::Application::Voip).unwrap();
    encoder.set_bitrate(opus::Bitrate::Bits(40_000)).unwrap();
    let sample = |index: usize| {
        #[allow(clippy::cast_precision_loss)]
        let time = index as f32 / 48_000.0;
        let tone = |hertz: f32| (time * hertz * std::f32::consts::TAU).sin();
        // Um tom que sobe e desce de volume, como sílabas.
        (tone(170.0) + 0.6 * tone(510.0) + 0.3 * tone(1900.0)) * tone(3.0).abs() * 0.001
    };
    let samples: Vec<_> = (0..48_000).map(sample).collect();
    samples.chunks(960).map(|block| encoder.encode_vec_float(block, 1200).unwrap()).collect()
}

fn network() -> Network {
    Network {
        meeting: vec![SERVER.to_owned()],
        stun: Some("stun.cloudflare.com:3478".to_owned()),
        ..Network::default()
    }
}

fn robot(open: impl FnOnce(Sinks) -> Room) -> Robot {
    let eyes = Arc::<Eyes>::default();
    let seats = eyes.clone();
    let room = open(Box::new(move |_: PeerId| Box::new(Seat(seats.clone()))));
    room.set_plays(vec![Codec::Av1, Codec::H264]);
    Robot { room, eyes, before: (0, 0) }
}

fn real(room: &Room) -> Option<Person> {
    room.snapshot().people.into_iter().find(|person| !person.name.starts_with("Robô"))
}

fn main() {
    let words: Vec<_> = std::env::args().skip(1).collect();
    let [how, people, seconds, place] = &words[..] else {
        return eprintln!("abrir|entrar <pessoas> <segundos> <pasta Data|convite>");
    };
    let count: usize = people.parse().expect("quantas pessoas");
    let seconds = Duration::from_secs(seconds.parse().expect("quantos segundos"));
    let mut robots = Vec::new();
    let invite: Invite = if how == "abrir" {
        let host = robot(|sinks| {
            Room::host("Robô 0", "Sala cheia", (false, false), network(), sinks).unwrap()
        });
        let limit = Instant::now() + Duration::from_secs(10);
        let key = loop {
            if let Some(key) = host.room.snapshot().key {
                break key;
            }
            assert!(Instant::now() < limit, "o ponto de encontro não respondeu");
            thread::sleep(Duration::from_millis(50));
        };
        let store = Store::at(std::path::Path::new(place));
        let mut settings: Settings = store.load();
        settings.rooms = vec![SavedRoom {
            name: "Sala cheia".to_owned(),
            key: key.to_string(),
            ..SavedRoom::default()
        }];
        store.save(&settings).unwrap();
        robots.push(host);
        key.invite
    } else {
        place.parse().expect("convite")
    };
    while robots.len() < count {
        let name = format!("Robô {}", robots.len());
        robots.push(robot(|sinks| {
            Room::join(invite.clone(), &name, (false, false), network(), sinks)
        }));
        // Uma pessoa por vez, como na vida real.
        thread::sleep(Duration::from_millis(150));
    }
    println!("{count} pessoas de mentira");

    let speech = speech();
    let (start, mut next) = (Instant::now(), Instant::now());
    let mut counted = None;
    for index in 0.. {
        let now = Instant::now();
        if now.duration_since(start) > seconds {
            break;
        }
        for (shift, robot) in robots.iter().enumerate() {
            // Cada uma em um ponto da fala.
            let packet = &speech[(index + shift * 7) % speech.len()];
            robot.room.media().voice(clock::now(), packet);
        }
        if index % 25 == 0 {
            for robot in &robots {
                while let Some(event) = robot.room.poll() {
                    if let Event::ShareStarted(feed, id) = event {
                        robot.room.watch(feed, id, true);
                    }
                }
            }
            // Só conta depois que a pessoa de verdade está ligada a todas, e se estabilizou.
            let ready = robots.iter().all(|it| real(&it.room).is_some_and(|it| it.connected));
            if ready && counted.is_none() {
                println!("todas ligadas à pessoa de verdade em {:?}", start.elapsed());
                counted = Some(now + Duration::from_secs(3));
            }
            if counted.is_some_and(|at| (at..at + Duration::from_millis(500)).contains(&now)) {
                for robot in &mut robots {
                    let person = real(&robot.room).unwrap();
                    robot.before = (person.voice_received, person.voice_lost);
                    for count in [
                        &robot.eyes.pictures,
                        &robot.eyes.bytes,
                        &robot.eyes.broken,
                        &robot.eyes.delay,
                    ] {
                        count.store(0, Relaxed);
                    }
                }
            }
        }
        next += VOICE;
        thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    let Some(since) = counted else { return println!("a pessoa de verdade não apareceu") };
    report(&robots, since.elapsed());
    for robot in robots {
        robot.room.leave();
    }
}

#[allow(clippy::cast_precision_loss)]
fn report(robots: &[Robot], time: Duration) {
    let seconds = time.as_secs_f64();
    println!("contando {seconds:.0} s");
    let (mut voices, mut lost, mut worst) = (0, 0, 0);
    for robot in robots {
        let Some(person) = real(&robot.room) else { continue };
        let missing = person.voice_lost.saturating_sub(robot.before.1);
        voices += person.voice_received.saturating_sub(robot.before.0);
        lost += missing;
        worst = worst.max(missing);
    }
    println!("voz dela: {voices} pacotes recebidos, {lost} perdidos, no pior {worst}");
    let load = |count: &AtomicU64| count.load(Relaxed) as f64;
    let rates: Vec<_> = robots.iter().map(|it| load(&it.eyes.pictures) / seconds).collect();
    if rates.iter().sum::<f64>() > 0.0 {
        let least = rates.iter().copied().fold(f64::MAX, f64::min);
        let total: f64 = robots.iter().map(|it| load(&it.eyes.bytes)).sum();
        let broken: f64 = robots.iter().map(|it| load(&it.eyes.broken)).sum();
        let delays = robots.iter().map(|it| load(&it.eyes.delay) / load(&it.eyes.pictures).max(1.));
        println!(
            "tela dela: no pior {least:.1} FPS, {:.1} Mbps para cada, {broken} falhas, atraso {:.0} \
             ms no pior",
            total * 8e-6 / seconds / robots.len() as f64,
            delays.fold(0.0, f64::max) / 1000.0
        );
    }
}
