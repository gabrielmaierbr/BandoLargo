//! O ponto de encontro diante de gente mal-intencionada. Vale para o dos testes e para o de verdade,
//! que precisam se comportar igual:
//!
//! ```text
//! cd meeting-point && npx wrangler dev --port 8787
//! BANDO_MEETING=127.0.0.1:8787 cargo test -p bandolargo-network
//! ```

use std::net::TcpStream;
use std::sync::LazyLock;
use std::time::Duration;

use bandolargo_meeting_point::Server;
use bandolargo_network::{Online, check_meeting};
use tungstenite::client::IntoClientRequest;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Error, Message, WebSocket, connect};

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

fn server() -> String {
    static SERVER: LazyLock<Server> = LazyLock::new(Server::start);
    std::env::var("BANDO_MEETING").unwrap_or_else(|_| SERVER.address.clone())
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
        // Com um nome e com o outro, na mesma sala.
        let names = [["X-Bando-Owner", "X-Bando-Epoch"], ["X-Neko-Owner", "X-Neko-Epoch"]];
        let [first, second] = names[usize::from(epoch % 2 == 0)];
        request.headers_mut().insert(first, owner.repeat(64).parse().unwrap());
        request.headers_mut().insert(second, epoch.into());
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
fn preferences_test_tells_right_from_wrong_servers() {
    assert!(check_meeting(&server()));
    assert!(!check_meeting("127.0.0.1:9"));
    assert!(!check_meeting("não é um servidor"));
}

/// O de verdade junta as mudanças de 30 segundos em um aviso.
#[test]
fn everyone_online_is_counted_and_nobody_is_named() {
    let wait = |online: &Online, wanted| {
        let start = std::time::Instant::now();
        while online.count() != Some(wanted) {
            assert!(
                start.elapsed() < Duration::from_secs(45),
                "{:?} e não {wanted}",
                online.count()
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let ana = Online::open(server());
    wait(&ana, 1);
    let leo = Online::open(server());
    // Quem chega sabe na hora.
    wait(&leo, 2);
    wait(&ana, 2);
    drop(leo);
    wait(&ana, 1);
    // Quem fala qualquer coisa ali é desligado.
    let (mut odd, _) = connect(format!("ws://{}/v1/online", server())).unwrap();
    assert!(odd.read().unwrap().is_text());
    odd.send(Message::text("oi")).unwrap();
    let is_over = (0..3).any(|_| !matches!(odd.read(), Ok(Message::Text(_))));
    assert!(is_over, "continuou ligado");
    assert_eq!(Online::open("127.0.0.1:9".into()).count(), None);
}

fn write(room: &str, letter: &str, data: &[u8]) -> u16 {
    let address = format!("ws://{}/v1/room/{room}", server());
    let mut request = address.into_client_request().unwrap();
    let name = if letter == "b" { "X-Neko-Letter" } else { "X-Bando-Letter" };
    request.headers_mut().insert(name, letter.repeat(64).parse().unwrap());
    let (mut socket, _) = connect(request).unwrap();
    socket.send(Message::binary(data.to_vec())).unwrap();
    close_code(&mut socket)
}

#[test]
fn letters_wait_once_and_have_limits() {
    let room = room();
    assert_eq!(write(&room, "a", b"primeira"), 4005);
    assert_eq!(write(&room, "a", b"segunda"), 4005);
    assert_eq!(write(&room, "b", b"outra"), 4005);
    assert_eq!(write(&room, "b", b""), 4005);
    assert_eq!(write(&room, "c", &[0; 5000]), 4002);
    // Quem deixa um pedido não abre a sala para os outros.
    assert_eq!(join(&room, None).err(), Some(404));
    let mut host = join(&room, Some(("d", 1))).unwrap();
    let letter = binary(&mut host);
    assert_eq!(&letter[4..], b"segunda");
    // Sem resposta, continua lá para a próxima vez.
    drop(host);
    let mut host = join(&room, Some(("d", 2))).unwrap();
    assert_eq!(binary(&mut host), letter);
    host.send(Message::binary([&letter[..4], b"recebido"].concat())).unwrap();
    host.send(Message::text("ping")).unwrap();
    assert!(host.read().unwrap().is_text());
    drop(host);
    let mut host = join(&room, Some(("d", 3))).unwrap();
    host.send(Message::text("ping")).unwrap();
    assert!(host.read().unwrap().is_text(), "o pedido lido voltou");
}
