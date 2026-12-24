//! Muita gente ao mesmo tempo. Fica à parte porque o servidor limita as ligações de um mesmo
//! endereço, e os outros testes contam nesse limite.

use std::net::Ipv4Addr;
use std::thread;
use std::time::{Duration, Instant};

use bandolargo_hub::{Address, Ask, Client, Doing, Key, Setup};
use bandolargo_protocol::Ticket;
use bandolargo_server::Server;

fn until(check: impl Fn() -> bool) {
    let start = Instant::now();
    while !check() {
        assert!(start.elapsed() < Duration::from_secs(15), "não aconteceu");
        thread::sleep(Duration::from_millis(5));
    }
}

/// Todos entram e saem ao mesmo tempo, muitas vezes: a última lista que chega é a verdadeira.
#[test]
fn everyone_moving_at_once_ends_with_the_right_list() {
    let folder = std::env::temp_dir().join(format!("bando-juntos-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let key = |number| Key::from_seed([number; 32]).unwrap();
    let setup = Setup::new("Toca", Some(key(1).public())).unwrap();
    let setup = Setup { port: 0, approval: false, ..setup };
    let server = Server::start(&folder, &setup, &[Ipv4Addr::LOCALHOST.into()]).unwrap();
    let enter = |number| {
        let address = Address { host: "127.0.0.1".into(), port: server.address.port() };
        Client::open(address, key(number), "Gente".into(), None, None)
    };
    let all: Vec<_> = (1..=8).map(enter).collect();
    for client in &all {
        until(|| client.with(|it| it.voices.len() == 1));
    }
    let channel = all[0].with(|it| it.voices[0].id);
    let tickets: Vec<_> = all.iter().map(|_| Ticket::random().unwrap().to_string()).collect();
    for round in 0..18 {
        let channel = (round % 2 == 0).then_some(channel);
        for (client, ticket) in all.iter().zip(&tickets) {
            client.ask(Ask::Voice { channel, ticket: ticket.clone(), doing: Doing::default() });
        }
        let count = if channel.is_some() { all.len() } else { 0 };
        for client in &all {
            until(|| client.with(|it| it.voices[0].people.len() == count));
        }
        // Uma lista velha que chegasse agora tomaria o lugar dela.
        thread::sleep(Duration::from_millis(60));
        for client in &all {
            assert_eq!(client.with(|it| it.voices[0].people.len()), count);
        }
    }
    drop((all, server));
    std::fs::remove_dir_all(folder).unwrap();
}
