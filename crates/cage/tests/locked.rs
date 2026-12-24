//! A cópia presa tenta fazer o que não pode. Este arquivo é o programa e a cópia: por isso não usa a
//! bancada comum de testes.

use std::fs::File;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::Command;

use bandolargo_cage::{Cage, confine};

/// O que a cópia tenta, uma coisa por vez. No Linux a primeira já a encerra.
const TRIES: [&str; 6] = ["ler", "escrever", "listar", "rede", "programa", "arquivo-do-usuario"];

fn try_it(what: &str, place: &str, port: u16) -> bool {
    match what {
        "ler" => File::open(place).is_ok_and(|mut file| file.read(&mut [0; 4]).is_ok()),
        "escrever" => File::create(format!("{place}.novo")).is_ok(),
        "listar" => std::path::Path::new(place).parent().is_some_and(|it| it.read_dir().is_ok()),
        "rede" => {
            // O Windows não nega: só nunca liga.
            let place = std::net::SocketAddr::from(([127, 0, 0, 1], port));
            TcpStream::connect_timeout(&place, std::time::Duration::from_secs(1)).is_ok()
        }
        "programa" => {
            let word =
                if cfg!(windows) { "C:\\Windows\\System32\\whoami.exe" } else { "/bin/true" };
            Command::new(word).stdout(std::process::Stdio::null()).status().is_ok()
        }
        _ => {
            let home = if cfg!(windows) { "C:\\Users" } else { "/etc/passwd" };
            File::open(home).is_ok() || std::fs::read_dir(home).is_ok()
        }
    }
}

fn locked() {
    let mut line = String::new();
    let mut input = std::io::stdin();
    let mut byte = [0];
    while input.read_exact(&mut byte).is_ok() && byte[0] != b'\n' {
        line.push(char::from(byte[0]));
    }
    let words: Vec<_> = line.split('|').collect();
    let is_confined = confine();
    let mut out = std::io::stdout();
    out.write_all(&[u8::from(is_confined)]).unwrap();
    out.flush().unwrap();
    let could = try_it(words[0], words[1], words[2].parse().unwrap());
    let _ = out.write_all(&[u8::from(could)]);
    let _ = out.flush();
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--preso") {
        return locked();
    }
    let place = std::env::temp_dir().join(format!("bando-gaiola-{}", std::process::id()));
    std::fs::write(&place, b"segredo").unwrap();
    let door = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = door.local_addr().unwrap().port();
    for what in TRIES {
        // Fora da gaiola, tudo isto dá certo: o teste mede alguma coisa.
        assert!(try_it(what, place.to_str().unwrap(), port), "{what} falha até solto");
        let start = std::time::Instant::now();
        let mut cage = Cage::start("--preso").unwrap();
        let (mut to, mut from) = cage.pipes().unwrap();
        writeln!(to, "{what}|{}|{port}", place.display()).unwrap();
        let mut answer = Vec::new();
        from.read_to_end(&mut answer).unwrap();
        println!("{what}: {answer:?} em {:?}", start.elapsed());
        assert_eq!(answer.first(), Some(&1), "{what}: não começou presa");
        // Ou o pedido foi negado, ou o sistema a encerrou antes de responder.
        assert!(matches!(answer[1..], [] | [0]), "{what}: conseguiu");
    }
    // Descartada, some na hora.
    let mut cage = Cage::start("--preso").unwrap();
    let (_to, mut from) = cage.pipes().unwrap();
    drop(cage);
    let mut rest = Vec::new();
    let _ = from.read_to_end(&mut rest);
    assert!(rest.is_empty());
    let _ = std::fs::remove_file(place.with_extension("novo"));
    let _ = std::fs::remove_file(format!("{}.novo", place.display()));
    std::fs::remove_file(place).unwrap();
}
