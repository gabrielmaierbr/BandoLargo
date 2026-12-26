//! Um servidor neste computador, visto por outra pessoa sem nenhuma porta aberta.

use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};
use std::thread;
use std::time::{Duration, Instant};

use nekoyobu_meeting_point::Server;
use nekoyobu_network::{Admission, Gate, Identity, Network, Tunnel, Way, code};

fn person() -> Arc<Identity> {
    Arc::new(Identity::from_seed(&Identity::new_seed().unwrap()).unwrap())
}

fn network(who: &Arc<Identity>) -> Network {
    static SERVER: LazyLock<Server> = LazyLock::new(Server::start);
    let server = std::env::var("NEKO_MEETING").unwrap_or_else(|_| SERVER.address.clone());
    Network { identity: Some(who.clone()), meeting: vec![server], ..Network::default() }
}

fn until(what: &str, mut check: impl FnMut() -> bool) {
    let limit = Instant::now() + Duration::from_secs(25);
    while !check() {
        assert!(Instant::now() < limit, "não aconteceu: {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

/// Devolve o que recebe, até o outro lado acabar. Conta as ligações que ainda estão abertas.
fn echo() -> (SocketAddr, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let (address, open) = (listener.local_addr().unwrap(), Arc::<AtomicUsize>::default());
    let count = open.clone();
    thread::spawn(move || {
        for mut socket in listener.incoming().flatten() {
            let count = count.clone();
            count.fetch_add(1, Ordering::Relaxed);
            thread::spawn(move || {
                let mut out = socket.try_clone().unwrap();
                let _ = std::io::copy(&mut socket, &mut out);
                let _ = out.shutdown(Shutdown::Write);
                count.fetch_sub(1, Ordering::Relaxed);
            });
        }
    });
    (address, open)
}

fn bytes(seed: u8, len: usize) -> Vec<u8> {
    (0..len).map(|at| (at * 31 + at / 251) as u8 ^ seed).collect()
}

fn round(address: SocketAddr, seed: u8, len: usize) {
    let mut socket = TcpStream::connect(address).unwrap();
    socket.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let (mut out, data) = (socket.try_clone().unwrap(), bytes(seed, len));
    let sent = data.clone();
    let writer = thread::spawn(move || {
        out.write_all(&sent).unwrap();
        out.shutdown(Shutdown::Write).unwrap();
    });
    let mut back = Vec::new();
    socket.read_to_end(&mut back).unwrap();
    writer.join().unwrap();
    assert!(back == data, "voltaram {} de {len}", back.len());
}

#[test]
fn many_streams_cross_whole_and_the_way_comes_back() {
    let (server, ana) = (person(), person());
    let (address, open) = echo();
    let gate = |to| Gate::open(network(&server), to, |_, _| Admission::In).unwrap();
    let first = gate(address);
    until("porta", || first.is_open());
    let tunnel = Tunnel::open(code(server.key()), "Ana".into(), network(&ana)).unwrap();
    until("caminho", || tunnel.way() == Way::Open);
    let start = Instant::now();
    let all: Vec<_> = [(1, 5), (2, 100_000), (3, 6_000_000), (4, 3_000_000)]
        .map(|(seed, len)| {
            let address = tunnel.address;
            thread::spawn(move || round(address, seed, len))
        })
        .into();
    all.into_iter().for_each(|one| one.join().unwrap());
    println!("9,1 MB de ida e volta em {:?}", start.elapsed());
    until("fechar", || open.load(Ordering::Relaxed) == 0);

    // Quem desliga no meio solta os dois lados.
    let mut half = TcpStream::connect(tunnel.address).unwrap();
    half.write_all(b"oi").unwrap();
    until("chegar", || open.load(Ordering::Relaxed) == 1);
    drop(half);
    until("soltar", || open.load(Ordering::Relaxed) == 0);

    // O computador que hospeda desliga e volta.
    let mut held = TcpStream::connect(tunnel.address).unwrap();
    held.write_all(b"oi").unwrap();
    until("segurar", || open.load(Ordering::Relaxed) == 1);
    drop(first);
    until("cair", || tunnel.way() != Way::Open);
    held.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut rest = Vec::new();
    let _ = held.read_to_end(&mut rest);
    until("ninguém atende", || tunnel.way() == Way::Absent);
    let _again = gate(address);
    until("voltar", || tunnel.way() == Way::Open);
    round(tunnel.address, 9, 50_000);
}

#[test]
fn the_server_decides_who_crosses() {
    let (server, ana, eve) = (person(), person(), person());
    let (address, open) = echo();
    let answer = Arc::new(AtomicU8::new(0));
    let (says, key) = (answer.clone(), ana.key());
    let gate = Gate::open(network(&server), address, move |who, name| {
        match (who == key && name == "Ana", says.load(Ordering::Relaxed)) {
            (true, 0) => Admission::Waiting,
            (true, _) => Admission::In,
            _ => Admission::Refused,
        }
    });
    let gate = gate.unwrap();
    until("porta", || gate.is_open());
    let code = code(server.key());
    let tunnel = Tunnel::open(code.clone(), "Ana".into(), network(&ana)).unwrap();
    let other = Tunnel::open(code.clone(), "Eva".into(), network(&eve)).unwrap();
    until("esperar", || tunnel.way() == Way::Waiting);
    until("recusar", || other.way() == Way::Refused);
    // Nada chega ao servidor, nem uma ligação vazia.
    let _ = TcpStream::connect(tunnel.address).unwrap().write_all(b"oi");
    thread::sleep(Duration::from_millis(300));
    assert_eq!(open.load(Ordering::Relaxed), 0);
    // Aceita, entra na próxima pergunta, sem fazer nada.
    answer.store(1, Ordering::Relaxed);
    drop(tunnel);
    let tunnel = Tunnel::open(code, "Ana".into(), network(&ana)).unwrap();
    until("entrar", || tunnel.way() == Way::Open);
    round(tunnel.address, 1, 1000);
}

/// Quem sabe o código pode atender no lugar do servidor que está desligado. O programa percebe.
#[test]
fn an_impostor_at_the_door_is_noticed() {
    let (server, eve, ana) = (person(), person(), person());
    let tunnel = Tunnel::open(code(server.key()), "Ana".into(), network(&ana)).unwrap();
    until("ninguém", || tunnel.way() == Way::Absent);
    let gate = Gate::open(network(&eve), "127.0.0.1:9".parse().unwrap(), |_, _| Admission::In);
    let gate = gate.unwrap();
    until("porta", || gate.is_open());
    // O código dela é outro: ninguém que procure o servidor chega aqui.
    let wrong = Tunnel::open(code(eve.key()), "Ana".into(), network(&ana)).unwrap();
    until("abrir", || wrong.way() == Way::Open);
    assert_ne!(tunnel.way(), Way::Open);
}

/// A voz de um canal também passa: pacotes soltos, na mesma porta, ida e volta sem demora, mesmo com
/// um arquivo grande ocupando o túnel.
#[test]
fn loose_packets_cross_beside_a_file() {
    let (server, ana) = (person(), person());
    // Outro programa pode estar com a mesma porta em UDP: sorteia de novo.
    let mut twins = (0..16).map(|_| echo().0);
    let (address, side) = twins
        .find_map(|address| Some((address, UdpSocket::bind(address).ok()?)))
        .expect("nenhuma porta livre");
    thread::spawn(move || {
        let mut buffer = [0; 2048];
        while let Ok((len, from)) = side.recv_from(&mut buffer) {
            let _ = side.send_to(&buffer[..len], from);
        }
    });
    let gate = Gate::open(network(&server), address, |_, _| Admission::In).unwrap();
    until("porta", || gate.is_open());
    let tunnel = Tunnel::open(code(server.key()), "Ana".into(), network(&ana)).unwrap();
    until("caminho", || tunnel.way() == Way::Open);
    let voice = UdpSocket::bind("127.0.0.1:0").unwrap();
    voice.connect(tunnel.address).unwrap();
    voice.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
    let mut buffer = [0; 2048];
    until("primeiro pacote", || {
        voice.send(&[0; 9]).unwrap();
        voice.recv(&mut buffer).is_ok()
    });
    let place = tunnel.address;
    let file = thread::spawn(move || round(place, 5, 12_000_000));
    let (start, mut late) = (Instant::now(), Vec::new());
    let reader = voice.try_clone().unwrap();
    let writer = thread::spawn(move || {
        for _ in 0..400_u32 {
            let mut packet = vec![1; 170];
            packet[..8].copy_from_slice(&(start.elapsed().as_micros() as u64).to_le_bytes());
            voice.send(&packet).unwrap();
            thread::sleep(Duration::from_millis(5));
        }
    });
    // Até o último ter tempo de voltar. O ritmo depende do relógio do sistema.
    let mut done = None;
    while done.is_none_or(|at: Instant| at.elapsed() < Duration::from_millis(400)) {
        if done.is_none() && writer.is_finished() {
            done = Some(Instant::now());
        }
        let Ok(len) = reader.recv(&mut buffer) else { continue };
        if len == 170 {
            let sent = u64::from_le_bytes(buffer[..8].try_into().unwrap());
            late.push(start.elapsed().saturating_sub(Duration::from_micros(sent)));
        }
    }
    writer.join().unwrap();
    file.join().unwrap();
    late.sort();
    let (back, slowest) = (late.len(), late.last().copied().unwrap_or_default());
    let usual = late.get(back / 2).copied().unwrap_or_default();
    println!("voltaram {back} de 400: metade em {usual:?}, o mais lento em {slowest:?}");
    // Um pedaço do arquivo que se perde só é repetido depois de 1 s, e tudo o que vem atrás espera. Em um
    // computador só nenhum se perde, menos nos Macs lentos do GitHub.
    let worst = if cfg!(target_os = "macos") { usual } else { slowest };
    assert!(back >= 390 && worst < Duration::from_millis(150), "{back} {usual:?} {slowest:?}");
}
