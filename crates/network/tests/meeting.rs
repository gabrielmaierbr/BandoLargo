//! O ponto de encontro diante de gente mal-intencionada. Precisa dele rodando neste computador:
//!
//! ```text
//! cd meeting-point && npx wrangler dev --port 8787
//! BANDO_MEETING=127.0.0.1:8787 cargo test -p bandolargo-network -- --include-ignored
//! ```
//!
//! Com a mesma variável, os testes de `room.rs` passam a entrar e voltar só por ele.

use std::net::TcpStream;
use std::time::Duration;

use bandolargo_network::check_meeting;
use tungstenite::client::IntoClientRequest;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Error, Message, WebSocket, connect};

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

fn server() -> String {
    std::env::var("BANDO_MEETING").expect("defina BANDO_MEETING")
}

/// Uma sala por teste, para um não atrapalhar o outro.
fn room() -> String {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
    format!("{:064x}", nanos.as_nanos())
}

/// O código HTTP, quando o servidor recusa.
fn join(room: &str, host: Option<(&str, u64)>) -> Result<Socket, u16> {
    let address = format!("ws://{}/v1/room/{room}", server());
    let mut request = address.into_client_request().unwrap();
    if let Some((owner, epoch)) = host {
        request.headers_mut().insert("X-Bando-Owner", owner.repeat(64).parse().unwrap());
        request.headers_mut().insert("X-Bando-Epoch", epoch.into());
    }
    match connect(request) {
        Ok((socket, _)) => {
            if let MaybeTlsStream::Plain(stream) = socket.get_ref() {
                stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            }
            Ok(socket)
        }
        Err(Error::Http(answer)) => Err(answer.status().as_u16()),
        Err(error) => panic!("{error}"),
    }
}

fn binary(socket: &mut Socket) -> Vec<u8> {
    match socket.read().unwrap() {
        Message::Binary(data) => data.to_vec(),
        other => panic!("{other:?}"),
    }
}

fn close_code(socket: &mut Socket) -> u16 {
    match socket.read().unwrap() {
        Message::Close(Some(frame)) => frame.code.into(),
        other => panic!("{other:?}"),
    }
}

#[test]
#[ignore = "precisa do ponto de encontro rodando"]
fn only_the_owner_hosts_and_the_newest_wins() {
    let room = room();
    assert_eq!(join(&room, None).unwrap_err(), 404);
    let mut first = join(&room, Some(("a", 1))).unwrap();
    // Quem só conhece a sala não toma o lugar do anfitrião.
    assert_eq!(join(&room, Some(("b", 9))).unwrap_err(), 409);
    // O mesmo dono, em geração mais nova, assume. O antigo não volta.
    let mut second = join(&room, Some(("a", 2))).unwrap();
    assert_eq!(close_code(&mut first), 4001);
    assert_eq!(join(&room, Some(("a", 1))).unwrap_err(), 409);
    second.send(Message::text("ping")).unwrap();
    assert_eq!(second.read().unwrap(), Message::text("pong"));
}

#[test]
#[ignore = "precisa do ponto de encontro rodando"]
fn guests_talk_only_to_the_host_and_within_limits() {
    let room = room();
    let mut host = join(&room, Some(("a", 0))).unwrap();
    let (mut leo, mut bia) = (join(&room, None).unwrap(), join(&room, None).unwrap());
    leo.send(Message::binary(&b"oi"[..])).unwrap();
    let from_leo = binary(&mut host);
    assert_eq!(&from_leo[4..], b"oi");
    let answer = [&from_leo[..4], b"entra"].concat();
    host.send(Message::binary(answer)).unwrap();
    assert_eq!(binary(&mut leo), b"entra");

    // Bia não recebe a resposta do Leo, e insistir demais a desliga.
    for _ in 0..5 {
        bia.send(Message::binary(&b"x"[..])).unwrap();
    }
    assert_eq!(close_code(&mut bia), 4002);
    let mut heard = 0;
    while binary(&mut host).len() > 4 {
        heard += 1;
    }
    assert_eq!(heard, 4, "o quinto não passa, e o vazio avisa que ela saiu");

    // Não cabe gente sem fim.
    let crowd: Vec<_> = (0..20).map(|_| join(&room, None)).collect();
    assert_eq!(crowd.iter().filter(|guest| guest.is_ok()).count(), 15);
    // Sem anfitrião, quem esperava é avisado.
    host.close(None).unwrap();
    assert_eq!(close_code(&mut leo), 4004);
}

#[test]
#[ignore = "precisa do ponto de encontro rodando"]
fn preferences_test_tells_right_from_wrong_servers() {
    assert!(check_meeting(&server()));
    assert!(!check_meeting("127.0.0.1:9"));
    assert!(!check_meeting("não é um servidor"));
}
