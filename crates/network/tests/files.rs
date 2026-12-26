//! Arquivos de verdade entre salas neste computador.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use nekoyobu_meeting_point::Server;
use nekoyobu_network::{Event, FileId, Network, Phase, Room, Sink, Sinks, Transfer, TransferState};

/// Nos Macs emprestados do GitHub, uma espera de 10 ms dura 35: o relógio do computador virtual é
/// grosso, e o ritmo destes testes vem de esperas curtas.
const SLACK: u32 = if cfg!(target_os = "macos") { 3 } else { 1 };

/// Quando cada pacote de voz chegou.
type Heard = Arc<Mutex<Vec<Instant>>>;

struct Ear(Heard);

impl Sink for Ear {
    fn voice(&mut self, _: u64, _: &[u8], _: u64) -> u32 {
        self.0.lock().unwrap().push(Instant::now());
        0
    }
}

fn sinks(heard: &Heard) -> Sinks {
    let heard = heard.clone();
    Box::new(move |_| Box::new(Ear(heard.clone())))
}

fn until<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let limit = Instant::now() + Duration::from_secs(40);
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(Instant::now() < limit, "não aconteceu: {what}");
        thread::sleep(Duration::from_millis(2));
    }
}

/// Ana, a anfitriã, e os outros, todos ligados entre si.
fn rooms(names: &[&str], heard: &Heard) -> Vec<Room> {
    static SERVER: LazyLock<Server> = LazyLock::new(Server::start);
    let network = || Network { meeting: vec![SERVER.address.clone()], ..Network::default() };
    let mut rooms =
        vec![Room::host("Ana", "Sala", (false, false), network(), sinks(heard)).unwrap()];
    let invite = until("convite", || rooms[0].snapshot().invite);
    for name in names {
        rooms.push(Room::join(invite.clone(), name, (false, false), network(), sinks(heard)));
    }
    until("todos ligados", || {
        let is_ready = |room: &Room| {
            let people = room.snapshot().people;
            people.len() == names.len() && people.iter().all(|person| person.connected)
        };
        rooms.iter().all(is_ready).then_some(())
    });
    rooms
}

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("turma-rede-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    /// Conteúdo que não se repete em blocos, para um fora do lugar aparecer.
    fn file(&self, name: &str, size: usize) -> PathBuf {
        let path = self.0.join(name);
        let mut state = 1_u64;
        let bytes: Vec<u8> = (0..size.div_ceil(8))
            .flat_map(|_| {
                state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                state.to_be_bytes()
            })
            .take(size)
            .collect();
        fs::write(&path, bytes).unwrap();
        path
    }

    fn names(&self) -> Vec<String> {
        let entries = fs::read_dir(&self.0).unwrap();
        let mut names: Vec<_> = entries
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn offered(room: &Room) -> (FileId, String, u64, bool) {
    until("oferta", || match room.poll()? {
        Event::FileOffered { id, name, size, private, .. } => Some((id, name, size, private)),
        _ => None,
    })
}

fn transfer(room: &Room, id: FileId) -> Option<Transfer> {
    room.snapshot().transfers.into_iter().find(|transfer| transfer.id == id)
}

fn reaches(room: &Room, id: FileId, state: &TransferState) -> Transfer {
    until(&format!("{state:?}"), || transfer(room, id).filter(|it| it.state == *state))
}

fn same(a: &Path, b: &Path) -> bool {
    fs::read(a).unwrap() == fs::read(b).unwrap()
}

#[test]
fn each_person_decides_and_gets_the_same_bytes() {
    let home = Folder::new("todos");
    let rooms = rooms(&["Bia", "Leo"], &Heard::default());
    let source = home.file("mapa.zip", 3_000_001);
    let mine = rooms[1].offer_file(None, source.clone(), 3_000_001, 0);
    let (at_ana, name, size, private) = offered(&rooms[0]);
    assert_eq!((name.as_str(), size, private), ("mapa.zip", 3_000_001, false));
    let (at_leo, ..) = offered(&rooms[2]);
    // Nada anda sem alguém aceitar.
    thread::sleep(Duration::from_millis(200));
    assert!(rooms[1].snapshot().transfers.iter().all(|it| it.state == TransferState::Offered));
    rooms[2].stop_file(at_leo);
    rooms[0].take_file(at_ana, home.0.join("copia.zip"), false);
    let kept = reaches(&rooms[0], at_ana, &TransferState::Kept);
    assert_eq!((kept.done, kept.path.as_deref()), (3_000_001, Some(&*home.0.join("copia.zip"))));
    assert!(same(&source, &home.0.join("copia.zip")));
    until("fim para quem mandou", || {
        let all: Vec<_> = rooms[1].snapshot().transfers;
        let mut states: Vec<_> = all.iter().map(|it| format!("{:?}", it.state)).collect();
        states.sort();
        (all.iter().all(|it| it.id == mine) && states == ["Kept", "Refused"]).then_some(())
    });

    // Em particular, só uma pessoa fica sabendo. Vazio também é um arquivo.
    let leo = rooms[0].snapshot().people.iter().find(|p| p.name == "Leo").unwrap().id;
    rooms[0].offer_file(Some(leo), home.file("vazio.txt", 0), 0, 0);
    let (id, .., private) = offered(&rooms[2]);
    assert!(private);
    rooms[2].take_file(id, home.0.join("vazio2.txt"), false);
    reaches(&rooms[2], id, &TransferState::Kept);
    assert_eq!(rooms[1].snapshot().transfers.len(), 2);
}

#[test]
fn drop_in_the_middle_resumes_and_giving_up_leaves_nothing() {
    let home = Folder::new("queda");
    let rooms = rooms(&["Bia"], &Heard::default());
    let size = 60_000_000;
    let source = home.file("grande.bin", size);
    rooms[0].offer_file(None, source.clone(), size as u64, 0);
    let (id, ..) = offered(&rooms[1]);
    rooms[1].take_file(id, home.0.join("recebido.bin"), false);
    let half = until("metade", || transfer(&rooms[1], id).filter(|it| it.done > 5_000_000));
    assert!(half.done < size as u64, "rápido demais para o teste");
    rooms[1].unplug(true);
    until("queda", || (rooms[1].snapshot().phase == Phase::Reconnecting).then_some(()));
    let stopped = transfer(&rooms[1], id).unwrap();
    assert!(stopped.state == TransferState::Running && stopped.done < size as u64);
    rooms[1].unplug(false);
    // Pausar dos dois lados para mesmo, e retomar continua.
    until("volta", || transfer(&rooms[1], id).filter(|it| it.done > stopped.done));
    rooms[0].hold_file(FileId { owner: None, number: id.number }, true);
    reaches(&rooms[1], id, &TransferState::Paused { by_me: false });
    thread::sleep(Duration::from_millis(700));
    let paused = transfer(&rooms[1], id).unwrap().done;
    thread::sleep(Duration::from_millis(700));
    assert_eq!(transfer(&rooms[1], id).unwrap().done, paused);
    rooms[0].hold_file(FileId { owner: None, number: id.number }, false);
    reaches(&rooms[1], id, &TransferState::Kept);
    assert!(same(&source, &home.0.join("recebido.bin")));

    // Desistir no meio apaga o que já tinha chegado.
    rooms[0].offer_file(None, source, size as u64, 0);
    let (id, ..) = offered(&rooms[1]);
    rooms[1].take_file(id, home.0.join("outro.bin"), false);
    until("começo", || transfer(&rooms[1], id).filter(|it| it.done > 1_000_000));
    assert_eq!(home.names().len(), 3);
    rooms[1].stop_file(id);
    let mine = FileId { owner: None, number: id.number };
    reaches(&rooms[0], mine, &TransferState::Cancelled);
    until("limpeza", || (home.names() == ["grande.bin", "recebido.bin"]).then_some(()));
}

#[test]
fn changed_file_is_never_kept() {
    let home = Folder::new("mudou");
    let rooms = rooms(&["Bia"], &Heard::default());
    let source = home.file("a.bin", 100_000);
    // Encolheu depois de oferecido.
    rooms[0].offer_file(None, source, 200_000, 0);
    let (id, ..) = offered(&rooms[1]);
    rooms[1].take_file(id, home.0.join("b.bin"), false);
    reaches(&rooms[1], id, &TransferState::Cancelled);
    let mine = FileId { owner: None, number: id.number };
    until("falha", || {
        matches!(transfer(&rooms[0], mine)?.state, TransferState::Failed(_)).then_some(())
    });
    until("limpeza", || (home.names() == ["a.bin"]).then_some(()));
}

/// Voz e arquivo grande ao mesmo tempo, no mesmo computador.
#[test]
fn voice_keeps_flowing_under_a_large_file() {
    let home = Folder::new("voz");
    let heard = Heard::default();
    let rooms = rooms(&["Bia"], &heard);
    let size = 150_000_000;
    let source = home.file("jogo.iso", size);
    rooms[0].offer_file(None, source, size as u64, 0);
    let (id, ..) = offered(&rooms[1]);
    let media = rooms[0].media();
    heard.lock().unwrap().clear();
    let started = Instant::now();
    rooms[1].take_file(id, home.0.join("copia.iso"), false);
    let (mut sent, mut next) = (0, started);
    let is_open = |state| matches!(state, TransferState::Offered | TransferState::Running);
    while transfer(&rooms[1], id).is_none_or(|it| is_open(it.state)) {
        media.voice(nekoyobu_clock::now(), &[7; 160]);
        sent += 1;
        next += Duration::from_millis(10);
        thread::sleep(next.saturating_duration_since(Instant::now()));
        assert!(started.elapsed() < Duration::from_secs(60), "lento demais");
    }
    let took = started.elapsed();
    assert_eq!(transfer(&rooms[1], id).unwrap().state, TransferState::Kept);
    thread::sleep(Duration::from_millis(200));
    let heard = heard.lock().unwrap();
    let mut gaps: Vec<_> = heard.windows(2).map(|pair| pair[1] - pair[0]).collect();
    gaps.sort();
    let (typical, worst) = (gaps[gaps.len() * 99 / 100], gaps[gaps.len() - 1]);
    #[allow(clippy::cast_precision_loss)]
    let speed = size as f64 / 1e6 / took.as_secs_f64();
    println!(
        "{speed:.0} MB/s; voz: {} de {sent}, 99% até {typical:?}, pior {worst:?}",
        heard.len()
    );
    assert!(heard.len() + sent / 100 >= sent, "{} de {sent}", heard.len());
    assert!(typical < Duration::from_millis(40) * SLACK, "{typical:?}");
}
