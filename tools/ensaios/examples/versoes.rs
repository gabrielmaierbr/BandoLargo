//! Confere se esta versão conversa com uma anterior, pelos servidores de verdade.
//!
//! Compilar a `carga` da versão antiga em outra pasta (até a 0.11.1 ela se chama
//! `prototipo-carga`), e então: `cargo run --release -p ensaios --example versoes -- <exe antigo> <pasta vazia>`

use std::process::{Child, Command};
use std::thread;
use std::time::{Duration, Instant};

use bandolargo_network::{Identity, Key, MEETING_POINTS, Network, Room, STUN, Sink, Snapshot};
use bandolargo_storage::Store;

struct Deaf;

impl Sink for Deaf {
    fn voice(&mut self, _: u64, _: &[u8], _: u64) -> u32 {
        0
    }
}

fn network() -> Network {
    Network {
        meeting: MEETING_POINTS.map(str::to_owned).to_vec(),
        stun: vec![STUN.to_owned()],
        identity: Identity::from_seed(&Identity::new_seed().unwrap()).map(Into::into),
        ..Network::default()
    }
}

fn until<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(value) = check() {
            println!("  {what}: {:.1} s", start.elapsed().as_secs_f32());
            return value;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "não aconteceu: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

/// Ouve a pessoa da outra versão, e ela confirma que recebeu uma mensagem.
fn talk(room: &Room) {
    let person = |snapshot: Snapshot| snapshot.people.into_iter().find(|person| person.connected);
    let id = until("ligados", || person(room.snapshot())).id;
    until("voz dela", || person(room.snapshot()).filter(|person| person.voice_received > 50));
    let number = room.say(Some(id), "oi".into());
    room.say(None, "oi, todos".into());
    thread::sleep(Duration::from_millis(300));
    until("mensagens entregues", || {
        room.snapshot().undelivered.iter().all(|(late, _)| *late < number).then_some(())
    });
}

fn old(words: &[&str]) -> Child {
    let program = std::env::args().nth(1).expect("o programa antigo");
    Command::new(program).args(words).spawn().unwrap()
}

fn main() {
    let place = std::env::args().nth(2).expect("uma pasta vazia");
    println!("esta versão abre, a antiga entra");
    let room =
        Room::host("Ana", "Mistura", (false, false), network(), Box::new(|_| Box::new(Deaf)));
    let room = room.unwrap();
    let invite = until("convite", || room.snapshot().invite).to_string();
    let mut guest = old(&["entrar", "1", "9", &invite]);
    talk(&room);
    guest.wait().unwrap();
    room.close();

    println!("a antiga abre, esta versão entra");
    let mut host = old(&["abrir", "1", "16", &place]);
    let store = Store::at(std::path::Path::new(&place));
    let key: Key = until("sala dela", || store.load().rooms.first()?.key.parse().ok());
    let room =
        Room::join(key.invite, "Ana", (false, false), network(), Box::new(|_| Box::new(Deaf)));
    talk(&room);
    room.leave();
    host.wait().unwrap();
    println!("as duas versões se entendem");
}
