//! Um servidor de verdade neste computador, com gente entrando pela rede.

use std::net::{Ipv4Addr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use nekoyobu_hub::{
    Access, Address, Ask, Attached, BotKey, Channel, Client, Deed, Doing, Edit, Event, Face, Grade,
    Guard, Hello, Key, Likeness, LinkPreview, Mode, Mood, Music, Packet, Phase, Piece, Poll, Post,
    Power, Purpose, Refusal, Rest, Role, Said, Setup, Sign, Sound, State, Tell, Trouble, VERSION,
    connect, download, fetch, upload, upload_bytes,
};
use nekoyobu_protocol::{Linked, Pair, READY_WORD, Roster, Ticket, wrap_relayed};
use nekoyobu_server::Server;

/// Só para este computador: para a rede toda, o Windows perguntaria do firewall.
fn start(folder: &Path, setup: &Setup) -> nekoyobu_hub::Result<Server> {
    Server::start(folder, setup, &[Ipv4Addr::LOCALHOST.into()])
}

struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("turma-servidor-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn key(number: u8) -> Key {
    Key::from_seed([number; 32]).unwrap()
}

fn address(server: &Server) -> Address {
    Address { host: "127.0.0.1".into(), port: server.address.port() }
}

fn enter(server: &Server, number: u8, name: &str, code: Option<String>) -> Client {
    Client::open(address(server), key(number), name.into(), None, code)
}

fn until(client: &Client, what: &str, check: impl Fn(&State) -> bool) {
    let start = Instant::now();
    while !client.with(&check) {
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "não aconteceu: {what}: {:?}",
            client.state()
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64
}

fn write(client: &Client, number: u8, channel: i64, text: &str, files: Vec<Attached>) -> Post {
    let server = client.with(|it| it.key).unwrap();
    Post::write(&key(number), server, (channel, now()), text.into(), files)
}

fn say(client: &Client, number: u8, ticket: u64, text: &str) {
    let post = write(client, number, 1, text, Vec::new());
    client.ask(Ask::Say { ticket, post });
}

fn trouble(client: &Client) -> Trouble {
    let start = Instant::now();
    loop {
        match client.poll() {
            Some(Event::Trouble(trouble)) => return trouble,
            Some(_) => {}
            None => {
                assert!(start.elapsed() < Duration::from_secs(10), "nenhuma recusa");
                thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

fn texts(state: &State, channel: i64) -> Vec<String> {
    state.pages.get(&channel).map_or_else(Vec::new, |pages| {
        pages.all.iter().map(|said| said.post.text.clone()).collect()
    })
}

fn setup() -> Setup {
    Setup { port: 0, ..Setup::new("Toca", None).unwrap() }
}

#[test]
fn a_group_lives_in_its_server() {
    let place = Place::new("grupo");
    let setup = setup();
    let server = start(&place.0, &setup).unwrap();
    let code = server.code.clone().expect("sem dono, há um código");

    // Sem o código, até quem chega primeiro espera.
    let bia = enter(&server, 2, "Bia", None);
    until(&bia, "esperar", |it| it.phase == Phase::Waiting);
    bia.ask(Ask::History { channel: 1, before: None });
    let ana = enter(&server, 1, "Ana", Some(code.to_lowercase().replace('-', " ")));
    until(&ana, "ser dona", |it| it.phase == Phase::Open && it.role == Role::Owner);
    assert_eq!(
        ana.with(|it| (it.server.clone(), it.channels[0].name.clone())),
        ("Toca".into(), "geral".into())
    );
    // O código serve uma vez.
    let eve = enter(&server, 3, "Eva", Some(code));
    until(&eve, "esperar", |it| it.phase == Phase::Waiting);
    until(&ana, "ver quem espera", |it| it.waiting.len() == 2);
    assert!(bia.with(|it| it.members.is_empty() && it.waiting.is_empty() && it.pages.is_empty()));

    ana.ask(Ask::Admit { key: key(2).public(), yes: true });
    ana.ask(Ask::Admit { key: key(3).public(), yes: false });
    until(&bia, "entrar", |it| it.phase == Phase::Open && it.role == Role::Member);
    until(&eve, "ser recusada", |it| it.phase == Phase::Refused(Refusal::No));
    until(&ana, "ver as duas", |it| it.members.iter().filter(|it| it.online).count() == 2);
    assert!(bia.with(|it| it.waiting.is_empty()));

    // Conversa, com a assinatura de quem escreveu.
    for client in [&ana, &bia] {
        client.ask(Ask::History { channel: 1, before: None });
        until(client, "abrir o canal", |it| it.pages.get(&1).is_some_and(|it| it.ready));
    }
    say(&ana, 1, 1, "Amanhã tem jogo às nove?");
    until(&bia, "ler", |it| texts(it, 1).len() == 1);
    until(&ana, "saber que chegou", |it| it.unsent.is_empty() && texts(it, 1).len() == 1);
    let said = bia.with(|it| it.pages[&1].all[0].clone());
    let server_key = setup.key().unwrap().public();
    assert!(said.name == "Ana" && said.post.is_from(said.author, server_key));
    let mut changed = said.post.clone();
    changed.text = "Não".into();
    assert!(!changed.is_from(said.author, server_key), "quem hospeda não troca uma palavra");
    // A assinatura de outra pessoa não passa.
    let forged = write(&bia, 1, 1, "fingindo", Vec::new());
    bia.ask(Ask::Say { ticket: 9, post: forged });
    assert_eq!(trouble(&bia), Trouble::NotAllowed);

    // Busca sem acento e pelo começo da palavra. O que parece comando é só texto.
    for (typed, found) in [("amanha", 1), ("jog NOVE", 1), ("\" OR 1 *", 0), ("nada", 0), ("", 0)] {
        bia.ask(Ask::Search { text: typed.into() });
        until(&bia, "buscar", |it| it.found.as_ref().is_some_and(|(text, _)| text == typed));
        assert_eq!(bia.with(|it| it.found.as_ref().unwrap().1.len()), found, "{typed}");
    }

    // Quem não manda, não manda.
    let id = said.id;
    for ask in [
        Ask::Delete { id },
        Ask::NewChannel { name: "meu".into() },
        Ask::Ban { key: key(1).public(), on: true },
        Ask::SetRole { key: key(2).public(), role: Role::Admin },
        Ask::RenameServer { name: "x".into() },
        Ask::DropChannel { id: 1 },
    ] {
        bia.ask(ask);
        assert_eq!(trouble(&bia), Trouble::NotAllowed);
    }
    ana.ask(Ask::SetRole { key: key(2).public(), role: Role::Admin });
    until(&bia, "virar administradora", |it| it.role == Role::Admin);
    bia.ask(Ask::NewChannel { name: "  jogos \n da  semana ".into() });
    until(&ana, "ver o canal", |it| it.channels.len() == 2);
    assert_eq!(ana.with(|it| it.channels[1].name.clone()), "jogos da semana");
    // Mas não tira o dono.
    bia.ask(Ask::Ban { key: key(1).public(), on: true });
    assert_eq!(trouble(&bia), Trouble::NotAllowed);
    bia.ask(Ask::Delete { id });
    until(&ana, "sumir", |it| texts(it, 1).is_empty());
    ana.ask(Ask::Search { text: "jogo".into() });
    until(&ana, "a busca esquecer", |it| it.found.as_ref().is_some_and(|(_, all)| all.is_empty()));

    // A posse passa a outra pessoa, e vale também depois de religar.
    ana.ask(Ask::SetRole { key: key(2).public(), role: Role::Owner });
    until(&bia, "virar dona", |it| it.role == Role::Owner);
    until(&ana, "ficar na administração", |it| it.role == Role::Admin);
    ana.ask(Ask::SetRole { key: key(2).public(), role: Role::Member });
    assert_eq!(trouble(&ana), Trouble::NotAllowed);
    bia.ask(Ask::SetRole { key: key(1).public(), role: Role::Owner });
    until(&ana, "receber de volta", |it| it.role == Role::Owner);
    until(&bia, "voltar à administração", |it| it.role == Role::Admin);

    // Fora, na hora. E sem voltar.
    ana.ask(Ask::Ban { key: key(2).public(), on: true });
    until(&bia, "ser banida", |it| it.phase == Phase::Refused(Refusal::Banned));
    let again = enter(&server, 2, "Bia", None);
    until(&again, "continuar fora", |it| it.phase == Phase::Refused(Refusal::Banned));
}

#[test]
fn everything_is_there_after_a_restart() {
    let place = Place::new("volta");
    let owner = Some(key(1).public());
    let first = Setup { owner, port: 0, ..setup() };
    let server = start(&place.0, &first).unwrap();
    assert!(server.code.is_none(), "o dono já se conhece");
    let ana = enter(&server, 1, "Ana", None);
    until(&ana, "entrar", |it| it.role == Role::Owner);
    ana.ask(Ask::History { channel: 1, before: None });
    // O limite de pedidos deixa passar uma rajada, e não uma enxurrada.
    for ticket in 0..60 {
        say(&ana, 1, ticket, &format!("mensagem {ticket}"));
        thread::sleep(Duration::from_millis(130));
    }
    until(&ana, "chegarem", |it| it.unsent.is_empty() && texts(it, 1).len() == 60);
    let port = server.address.port();
    drop(server);
    until(&ana, "cair", |it| it.phase == Phase::Lost);
    // Escrita com o servidor fora do ar: chega quando ele voltar, uma vez só.
    say(&ana, 1, 99, "ainda aí?");

    let server = start(&place.0, &Setup { port, ..first.clone() }).unwrap();
    until(&ana, "voltar", |it| it.phase == Phase::Open && it.unsent.is_empty());
    until(&ana, "ler o fim", |it| texts(it, 1).last().is_some_and(|it| it == "ainda aí?"));
    // A última página, e as de antes quando pedir.
    assert!(ana.with(|it| it.pages[&1].more));
    let oldest = ana.with(|it| it.pages[&1].all[0].id);
    ana.ask(Ask::History { channel: 1, before: Some(oldest) });
    until(&ana, "ler o começo", |it| !it.pages[&1].more);
    let all = ana.with(|it| texts(it, 1));
    assert_eq!((all.len(), all[0].as_str(), all[59].as_str()), (61, "mensagem 0", "mensagem 59"));
    // Quem recebeu a posse continua com ela, mesmo que a configuração diga quem criou.
    let leo = enter(&server, 5, "Leo", None);
    until(&ana, "ver quem espera", |it| it.waiting.len() == 1);
    ana.ask(Ask::Admit { key: key(5).public(), yes: true });
    until(&leo, "entrar", |it| it.phase == Phase::Open);
    // O que falta ler e não coube na página, o servidor só conta. As minhas não faltam.
    leo.ask(Ask::History { channel: 1, before: None });
    until(&leo, "ler o fim", |it| it.pages.get(&1).is_some_and(|it| it.ready));
    let page = leo.with(|it| it.pages[&1].all[0].id);
    for (client, seen, count) in [(&leo, 0, 11), (&leo, page - 5, 4), (&ana, 0, 0)] {
        assert!(client.with(|it| it.pages[&1].unread_before(page).is_none()));
        client.ask(Ask::Count { channel: 1, after: seen, before: page });
        let wanted = Some((seen, page, count));
        until(client, "contar", |it| it.counted.get(&1).copied() == wanted);
    }
    assert_eq!(leo.with(|it| it.pages[&1].unread_before(0)), Some((0, page)));
    ana.ask(Ask::SetRole { key: key(5).public(), role: Role::Owner });
    until(&leo, "ser o dono", |it| it.role == Role::Owner);
    drop(server);
    until(&leo, "cair", |it| it.phase == Phase::Lost);
    let server = start(&place.0, &Setup { port, ..first.clone() }).unwrap();
    until(&leo, "voltar como dono", |it| it.phase == Phase::Open && it.role == Role::Owner);
    until(&ana, "voltar", |it| it.phase == Phase::Open && it.role == Role::Admin);
    drop((leo, server));

    // Outro servidor no mesmo endereço não se passa por este.
    let other = Place::new("outro");
    let _fake = start(&other.0, &Setup { port, ..setup() }).unwrap();
    until(&ana, "desconfiar", |it| it.phase == Phase::Changed);
}

#[test]
fn files_stay_whole_and_within_the_limits() {
    let place = Place::new("arquivos");
    let setup = Setup { owner: Some(key(1).public()), file_mb: 3, total_gb: 1, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let ana = enter(&server, 1, "Ana", None);
    until(&ana, "entrar", |it| it.phase == Phase::Open);
    ana.ask(Ask::History { channel: 1, before: None });
    let (address, me, known) = (address(&server), key(1), setup.key().unwrap().public());
    let to = (&address, &me, known);

    let source = place.0.join("foto.bin");
    let content: Vec<u8> = (0..2_000_000_u32).map(|at| (at * 7 % 251) as u8).collect();
    std::fs::write(&source, &content).unwrap();
    // Desiste no meio, e depois continua de onde parou.
    let mut steps = 0;
    let half = upload(to, &source, "foto.bin".into(), |_| {
        steps += 1;
        steps < 4
    });
    assert!(half.is_err());
    let mut first = None;
    let file = upload(to, &source, "foto.bin".into(), |part| {
        first.get_or_insert(part);
        true
    })
    .unwrap();
    assert!(first.unwrap() > 0.3, "{first:?}");
    // De novo, não manda nada.
    let same = upload(to, &source, "outra.bin".into(), |_| panic!("já estava lá")).unwrap();
    assert_eq!((same.sha256.as_str(), same.size), (file.sha256.as_str(), 2_000_000));

    let post = write(&ana, 1, 1, "", vec![file.clone(), same]);
    ana.ask(Ask::Say { ticket: 1, post });
    until(&ana, "chegar", |it| it.pages.get(&1).is_some_and(|it| it.all.len() == 1));
    let said = ana.with(|it| it.pages[&1].all[0].clone());
    assert_eq!(
        said.post.files.iter().map(|it| it.name.as_str()).collect::<Vec<_>>(),
        ["foto.bin", "outra.bin"]
    );

    let target = place.0.join("recebida.bin");
    let mut steps = 0;
    assert!(
        download(to, &file, &target, |_| {
            steps += 1;
            steps < 3
        })
        .is_err()
            && !target.exists()
    );
    download(to, &file, &target, |_| true).unwrap();
    assert_eq!(std::fs::read(&target).unwrap(), content);

    // Um estranho não baixa nem manda, mesmo sabendo o que pedir.
    let stranger = key(8);
    let from = (&address, &stranger, known);
    assert!(download(from, &file, &place.0.join("roubada"), |_| true).is_err());
    assert!(upload(from, &source, "x".into(), |_| true).is_err());
    // Um arquivo que não está lá não entra em uma mensagem. O tamanho também precisa ser verdade.
    for wrong in
        [Attached { sha256: "ab".repeat(32), ..file.clone() }, Attached { size: 5, ..file.clone() }]
    {
        ana.ask(Ask::Say { ticket: 2, post: write(&ana, 1, 1, "", vec![wrong]) });
        assert_eq!(trouble(&ana), Trouble::Gone);
    }
    let path = Attached { sha256: "../../servidor.toml".into(), ..file.clone() };
    ana.ask(Ask::Say { ticket: 3, post: write(&ana, 1, 1, "", vec![path]) });
    assert_eq!(trouble(&ana), Trouble::NotAllowed);
    std::fs::write(&source, vec![1; 3 * 1024 * 1024 + 1]).unwrap();
    let error = upload(to, &source, "grande".into(), |_| true).unwrap_err();
    assert!(error.to_string().contains("TooBig"), "{error}");

    // Um canal com prazo, e outro apagado com tudo o que tinha.
    ana.ask(Ask::NewChannel { name: "rápido".into() });
    until(&ana, "criar", |it| it.channels.len() == 2);
    let quick = ana.with(|it| it.channels[1].id);
    let keep = Channel {
        id: quick,
        name: "7 dias".into(),
        keep_days: Some(7),
        last: 0,
        access: None,
        slow: None,
        mode: None,
        circle: None,
        locked: None,
    };
    ana.ask(Ask::ChangeChannel(keep));
    until(&ana, "mudar", |it| it.channels[1].keep_days == Some(7));
    ana.ask(Ask::DropChannel { id: 1 });
    until(&ana, "apagar", |it| it.channels.len() == 1 && !it.pages.contains_key(&1));
    ana.ask(Ask::DropChannel { id: quick });
    assert_eq!(trouble(&ana), Trouble::NotAllowed, "sobra sempre um");
}

/// A ordem dos canais e a porta aberta são de quem cuida, e continuam depois de religar.
#[test]
fn channels_change_places_and_the_door_can_stay_open() {
    let place = Place::new("ordem");
    let setup = Setup { owner: Some(key(1).public()), ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let ana = enter(&server, 1, "Ana", None);
    until(&ana, "entrar", |it| it.phase == Phase::Open && it.approval == Some(true));
    for name in ["jogos", "memes"] {
        ana.ask(Ask::NewChannel { name: name.into() });
        ana.ask(Ask::NewVoice { name: name.into() });
    }
    until(&ana, "criar", |it| it.channels.len() == 3 && it.voices.len() == 3);
    let channels = |it: &State| it.channels.iter().map(|it| it.id).collect::<Vec<_>>();
    let voices = |it: &State| it.voices.iter().map(|it| it.id).collect::<Vec<_>>();
    let ([a, b, c], [x, y, z]) =
        ana.with(|it| (channels(it).try_into().unwrap(), voices(it).try_into().unwrap()));
    ana.ask(Ask::MoveChannel { id: c, before: Some(a) });
    until(&ana, "subir", |it| channels(it) == [c, a, b]);
    ana.ask(Ask::MoveChannel { id: c, before: None });
    until(&ana, "ir ao fim", |it| channels(it) == [a, b, c]);
    ana.ask(Ask::MoveChannel { id: c, before: Some(b) });
    ana.ask(Ask::MoveVoice { id: x, before: Some(z) });
    until(&ana, "trocar", |it| channels(it) == [a, c, b] && voices(it) == [y, x, z]);
    ana.ask(Ask::MoveChannel { id: a, before: Some(99) });
    assert_eq!(trouble(&ana), Trouble::Gone);

    // Quem já esperava entra quando a porta abre, e os próximos, direto.
    let bia = enter(&server, 2, "Bia", None);
    until(&bia, "esperar", |it| it.phase == Phase::Waiting);
    until(&ana, "ver quem espera", |it| it.waiting.len() == 1);
    ana.ask(Ask::Approval(false));
    until(&bia, "entrar", |it| it.phase == Phase::Open && it.voices.len() == 3);
    until(&ana, "ninguém esperar", |it| it.waiting.is_empty() && it.approval == Some(false));
    let leo = enter(&server, 3, "Leo", None);
    until(&leo, "entrar direto", |it| it.phase == Phase::Open && channels(it) == [a, c, b]);
    for ask in [Ask::Approval(true), Ask::MoveChannel { id: a, before: None }] {
        leo.ask(ask);
        assert_eq!(trouble(&leo), Trouble::NotAllowed);
    }
    leo.ask(Ask::MoveVoice { id: x, before: None });
    assert_eq!(trouble(&leo), Trouble::NotAllowed);
    // A porta aberta não vale para quem foi bloqueado.
    ana.ask(Ask::Ban { key: key(3).public(), on: true });
    until(&leo, "sair", |it| it.phase == Phase::Refused(Refusal::Banned));
    drop((ana, bia, leo, server));

    let server = start(&place.0, &setup).unwrap();
    let leo = enter(&server, 3, "Leo", None);
    until(&leo, "continuar fora", |it| it.phase == Phase::Refused(Refusal::Banned));
    let duda = enter(&server, 4, "Duda", None);
    until(&duda, "entrar direto", |it| it.phase == Phase::Open);
    until(&duda, "ver a mesma ordem", |it| channels(it) == [a, c, b] && voices(it) == [y, x, z]);
    let ana = enter(&server, 1, "Ana", None);
    until(&ana, "voltar", |it| it.approval == Some(false));
    ana.ask(Ask::Approval(true));
    until(&ana, "fechar", |it| it.approval == Some(true));
    let rui = enter(&server, 5, "Rui", None);
    until(&rui, "esperar de novo", |it| it.phase == Phase::Waiting);
}

/// Cada canal de voz tem a própria conversa: quem entra nele a lê, e ela some com ele.
#[test]
fn every_voice_channel_has_a_talk_of_its_own() {
    let place = Place::new("conversa-voz");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let [ana, leo] =
        [(1, "Ana"), (3, "Leo")].map(|(number, name)| enter(&server, number, name, None));
    until(&ana, "a conversa do primeiro", |it| {
        it.voices.first().is_some_and(|voice| voice.talk.is_some())
    });
    ana.ask(Ask::NewVoice { name: "jogos".into() });
    until(&leo, "o segundo", |it| it.voices.len() == 2 && it.voices[1].talk.is_some());
    let (voice, talk) = leo.with(|it| (it.voices[1].id, it.voices[1].talk.clone().unwrap()));
    assert_eq!((talk.name.as_str(), ana.with(|it| it.channels.len())), ("jogos", 1));
    for client in [&ana, &leo] {
        client.ask(Ask::History { channel: talk.id, before: None });
        until(client, "abrir", |it| it.pages.get(&talk.id).is_some_and(|it| it.ready));
    }
    let post = write(&leo, 3, talk.id, "bora de novo?", Vec::new());
    leo.ask(Ask::Say { ticket: 1, post });
    until(&ana, "ler", |it| texts(it, talk.id) == ["bora de novo?"]);
    until(&ana, "saber que há algo novo", |it| it.channel(talk.id).unwrap().last > 0);
    ana.ask(Ask::Search { text: "bora".into() });
    until(&ana, "achar", |it| it.found.as_ref().is_some_and(|(_, all)| all.len() == 1));
    // O nome acompanha o do canal, e não se mexe nela por fora.
    let access = Access::Everyone;
    ana.ask(Ask::ChangeVoice { id: voice, name: "ranqueada".into(), access });
    until(&leo, "o nome novo", |it| it.channel(talk.id).is_some_and(|it| it.name == "ranqueada"));
    for ask in [Ask::DropChannel { id: talk.id }, Ask::ChangeChannel(talk.clone())] {
        ana.ask(ask);
        assert_eq!(trouble(&ana), Trouble::NotAllowed);
    }
    // Fechado o canal, a conversa também fecha para quem não entra nele.
    let access = Access::Only(Vec::new());
    ana.ask(Ask::ChangeVoice { id: voice, name: "ranqueada".into(), access });
    until(&leo, "perder a conversa", |it| it.voices.len() == 1 && !it.pages.contains_key(&talk.id));
    leo.ask(Ask::History { channel: talk.id, before: None });
    assert_eq!(trouble(&leo), Trouble::Gone);
    ana.ask(Ask::DropVoice { id: voice });
    until(&ana, "apagar", |it| it.voices.len() == 1 && it.channel(talk.id).is_none());
    drop((ana, leo, server));
    // Um servidor de antes, em que os canais de voz não tinham conversa, ganha uma ao ligar.
    let database = rusqlite::Connection::open(place.0.join(nekoyobu_server::DATABASE)).unwrap();
    database.execute("DELETE FROM talks", []).unwrap();
    drop(database);
    let server = start(&place.0, &setup).unwrap();
    let ana = enter(&server, 1, "Ana", None);
    until(&ana, "a conversa nova", |it| {
        it.voices.first().is_some_and(|voice| voice.talk.is_some())
    });
}

/// Quem cuida das pessoas cala alguém para todos, em um canal ou no servidor, e nem saindo e
/// voltando isso se desfaz.
/// Cada imagem larga só é mudada por quem pode, só é vista por quem vê o canal, e some com ele.
#[test]
fn signs_belong_to_places_and_follow_who_sees_them() {
    let place = Place::new("banners");
    let setup = Setup { owner: Some(key(1).public()), ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let known = setup.key().unwrap().public();
    let ana = enter(&server, 1, "Ana", None);
    until(&ana, "entrar", |it| it.phase == Phase::Open);
    ana.ask(Ask::Approval(false));
    until(&ana, "abrir", |it| it.approval == Some(false));
    let leo = enter(&server, 3, "Leo", None);
    until(&leo, "entrar", |it| it.phase == Phase::Open && !it.voices.is_empty());
    let send =
        |who: u8, data: &[u8]| upload_bytes((&address(&server), &key(who), known), data).unwrap();
    let face = |who: u8, mark: u8| Face {
        still: send(who, &[mark; 900]),
        motion: Some(send(who, &[mark, 1, 2, 3])),
    };
    let voice = ana.with(|it| it.voices[0].id);
    let places = [Sign::Server, Sign::Text(1), Sign::Voice(voice)];
    // Sem cargo, nada.
    for of in places {
        leo.ask(Ask::Sign { of, picture: Some(face(3, 9)) });
        assert_eq!(trouble(&leo), Trouble::NotAllowed);
    }
    for (mark, of) in (1..).zip(places) {
        ana.ask(Ask::Sign { of, picture: Some(face(1, mark)) });
    }
    until(&leo, "ver os três", |it| it.signs.len() == 3);
    // Nem de um canal que não existe, nem com um arquivo que não chegou, nem um grande demais.
    ana.ask(Ask::Sign { of: Sign::Voice(77), picture: Some(face(1, 4)) });
    assert_eq!(trouble(&ana), Trouble::Gone);
    let missing = Face { still: "0".repeat(64), motion: None };
    ana.ask(Ask::Sign { of: Sign::Server, picture: Some(missing) });
    assert_eq!(trouble(&ana), Trouble::Gone);
    let big = Face { still: send(1, &vec![5; 30_000]), motion: None };
    ana.ask(Ask::Sign { of: Sign::Server, picture: Some(big) });
    assert_eq!(trouble(&ana), Trouble::TooBig);
    let shown = leo.with(|it| it.sign(Sign::Server).unwrap().still.clone());
    let get = |hash: &str| fetch((&address(&server), &key(3), known), hash, 100_000);
    assert_eq!(get(&shown).unwrap(), [1; 900]);
    // Fechado o canal, a dele some de quem deixou de o ver.
    let access = Access::Only(Vec::new());
    ana.ask(Ask::ChangeVoice { id: voice, name: "chefes".into(), access });
    until(&leo, "perder uma", |it| it.signs.len() == 2 && it.sign(Sign::Voice(voice)).is_none());
    assert_eq!(ana.with(|it| it.signs.len()), 3);
    // Apagado o canal, ela vai junto. Tirada, também. O resto sobrevive ao servidor reiniciar.
    ana.ask(Ask::DropVoice { id: voice });
    ana.ask(Ask::Sign { of: Sign::Text(1), picture: None });
    until(&ana, "sobrar uma", |it| it.signs.len() == 1);
    let port = server.address.port();
    drop(server);
    until(&ana, "cair", |it| it.phase == Phase::Lost);
    let _server = start(&place.0, &Setup { port, ..setup }).unwrap();
    until(&leo, "voltar", |it| it.phase == Phase::Open && it.sign(Sign::Server).is_some());
}

/// O texto novo chega a todos com a assinatura de quem escreveu, o antigo fica, e a busca acha o de
/// agora.
#[test]
fn a_message_can_be_edited_only_by_its_author() {
    let place = Place::new("editada");
    let setup = Setup { owner: Some(key(1).public()), ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let known = setup.key().unwrap().public();
    let ana = enter(&server, 1, "Ana", None);
    until(&ana, "entrar", |it| it.phase == Phase::Open);
    ana.ask(Ask::Approval(false));
    until(&ana, "abrir", |it| it.approval == Some(false));
    let leo = enter(&server, 3, "Leo", None);
    until(&leo, "entrar", |it| it.phase == Phase::Open);
    for client in [&ana, &leo] {
        client.ask(Ask::History { channel: 1, before: None });
        until(client, "abrir", |it| it.pages.get(&1).is_some_and(|it| it.ready));
    }
    say(&leo, 3, 1, "sabado");
    until(&ana, "chegar", |it| texts(it, 1) == ["sabado"]);
    until(&leo, "chegar", |it| texts(it, 1) == ["sabado"]);
    let (id, of) = ana.with(|it| {
        let said = &it.pages[&1].all[0];
        (said.id, said.post.signature.clone())
    });
    let edit = |who: u8, text: &str| Edit::write(&key(who), (known, &of), now(), text.into());
    // Nem a dona do servidor muda o que outra pessoa escreveu, nem com o texto assinado por ela.
    for wrong in [edit(1, "nunca"), edit(3, " espaço "), edit(3, "")] {
        ana.ask(Ask::Edit { id, edit: wrong });
        assert_eq!(trouble(&ana), Trouble::NotAllowed);
    }
    ana.ask(Ask::Edit { id, edit: edit(3, "roubada") });
    assert_eq!(trouble(&ana), Trouble::NotAllowed);
    let now_says = |it: &State| it.pages[&1].all[0].text().to_owned();
    for text in ["sábado", "domingo"] {
        leo.ask(Ask::Edit { id, edit: edit(3, text) });
        until(&ana, "mudar", |it| now_says(it) == text);
        until(&leo, "mudar", |it| now_says(it) == text);
    }
    ana.ask(Ask::Edits { id });
    until(&ana, "as versões", |it| {
        it.edits.as_ref().is_some_and(|(of, all)| {
            let all: Vec<_> = all.iter().map(|edit| edit.text.as_str()).collect();
            *of == id && all == ["sábado", "domingo"]
        })
    });
    assert_eq!(ana.with(|it| texts(it, 1)), ["sabado"], "o primeiro continua nela");
    for (words, count) in [("domingo", 1), ("sabado", 0)] {
        ana.ask(Ask::Search { text: words.into() });
        until(&ana, words, |it| {
            it.found.as_ref().is_some_and(|(text, all)| text == words && all.len() == count)
        });
    }
    // Quem chega depois já recebe o de agora, e um trocado no banco não aparece.
    let bia = enter(&server, 2, "Bia", None);
    until(&bia, "entrar", |it| it.phase == Phase::Open);
    bia.ask(Ask::History { channel: 1, before: None });
    until(&bia, "ler", |it| it.pages.get(&1).is_some_and(|it| it.ready));
    assert_eq!(bia.with(now_says), "domingo");
    let store = rusqlite::Connection::open(place.0.join("servidor.db")).unwrap();
    store.execute("UPDATE edits SET text = 'segunda'", []).unwrap();
    drop(bia);
    let bia = enter(&server, 2, "Bia", None);
    until(&bia, "voltar", |it| it.phase == Phase::Open);
    bia.ask(Ask::History { channel: 1, before: None });
    until(&bia, "ler", |it| it.pages.get(&1).is_some_and(|it| it.ready));
    assert_eq!(bia.with(now_says), "sabado");
    // Apagada, as versões vão junto.
    leo.ask(Ask::Delete { id });
    until(&ana, "apagar", |it| it.pages[&1].all.is_empty());
    let left = store.query_row("SELECT count(*) FROM edits", [], |row| row.get::<_, i64>(0));
    assert_eq!(left.unwrap(), 0);
}

#[test]
fn someone_can_be_hushed_for_everyone() {
    let place = Place::new("calar");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let [ana, bia, leo] = [(1, "Ana"), (2, "Bia"), (3, "Leo")]
        .map(|(number, name)| enter(&server, number, name, None));
    until(&ana, "os três", |it| it.members.len() == 3 && !it.voices.is_empty());
    for one in [&bia, &leo] {
        until(one, "entrar", |it| it.phase == Phase::Open);
    }
    let voice = ana.with(|it| it.voices[0].id);
    let who = key(3).public();
    let is_hushed = |it: &State, voice| {
        it.members.iter().find(|it| it.key == who).is_some_and(|it| it.is_hushed(voice))
    };
    bia.ask(Ask::Hush { key: who, voice: None, on: true });
    assert_eq!(trouble(&bia), Trouble::NotAllowed);
    leo.ask(Ask::Hush { key: key(1).public(), voice: None, on: true });
    assert_eq!(trouble(&leo), Trouble::NotAllowed);
    ana.ask(Ask::Hush { key: who, voice: Some(99), on: true });
    assert_eq!(trouble(&ana), Trouble::Gone);
    ana.ask(Ask::Hush { key: who, voice: Some(voice), on: true });
    for client in [&bia, &leo] {
        until(client, "calado no canal", |it| is_hushed(it, voice) && !is_hushed(it, voice + 1));
    }
    ana.ask(Ask::Hush { key: who, voice: Some(voice), on: false });
    until(&leo, "ouvido de novo", |it| !is_hushed(it, voice));
    ana.ask(Ask::Hush { key: who, voice: None, on: true });
    until(&leo, "calado em todos", |it| is_hushed(it, voice) && is_hushed(it, voice + 1));
    leo.ask(Ask::Leave { erase: false });
    until(&ana, "sair", |it| it.members.len() == 2);
    drop(leo);
    let leo = enter(&server, 3, "Leo", None);
    until(&leo, "voltar calado", |it| it.phase == Phase::Open && is_hushed(it, voice));
}

/// Quem está invisível nunca aparece aqui, nem ao chegar, e ninguém sabe a diferença.
#[test]
fn an_invisible_member_looks_offline() {
    let place = Place::new("invisivel");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let ana = enter(&server, 1, "Ana", None);
    let bia = enter(&server, 2, "Bia", None);
    until(&ana, "Bia", |it| it.members.len() == 2);
    let shown = |it: &State| {
        let bia = it.members.iter().find(|it| it.key == key(2).public()).unwrap();
        // A frase de quem está invisível também o entregaria.
        assert!(bia.online || bia.phrase.is_empty());
        (bia.online, bia.mood)
    };
    assert_eq!(ana.with(shown), (true, Mood::Online));
    let phrase = |it: &State| it.members[1].phrase.clone();
    bia.set_phrase("  Já\n volto \u{202e}");
    until(&ana, "a frase", |it| phrase(it) == "Já volto");
    for (mood, seen) in [
        (Mood::Busy, (true, Mood::Busy)),
        (Mood::Invisible, (false, Mood::Online)),
        (Mood::Away, (true, Mood::Away)),
    ] {
        bia.set_mood(mood);
        until(&ana, "mudar", |it| shown(it) == seen);
    }
    until(&ana, "a frase de volta", |it| phrase(it) == "Já volto");
    drop(bia);
    until(&ana, "sair", |it| !shown(it).0);
    // Chegando já invisível, nem por um instante.
    let address = nekoyobu_hub::Address {
        host: server.address.ip().to_string(),
        port: server.address.port(),
    };
    let hidden = key(2).in_mood(Mood::Invisible).with_phrase("Estou aqui");
    let bia = Client::open(address, hidden, "Bia".into(), None, None);
    until(&bia, "entrar", |it| it.phase == Phase::Open);
    for _ in 0..40 {
        assert!(!ana.with(shown).0);
        thread::sleep(Duration::from_millis(5));
    }
}

/// Três membros com a primeira conversa aberta. Ana é a dona.
fn three(place: &Place) -> (Server, [Client; 3]) {
    three_in(place, &Setup { owner: Some(key(1).public()), approval: false, ..setup() })
}

fn three_in(place: &Place, setup: &Setup) -> (Server, [Client; 3]) {
    let server = start(&place.0, setup).unwrap();
    let all = [(1, "Ana"), (2, "Bia"), (3, "Leo")].map(|(it, name)| enter(&server, it, name, None));
    for one in &all {
        until(one, "todos", |it| it.members.len() == 3 && !it.voices.is_empty());
        one.ask(Ask::History { channel: 1, before: None });
        until(one, "a conversa", |it| it.pages.get(&1).is_some_and(|it| it.ready));
    }
    (server, all)
}

/// A mensagem com este texto, como este programa a vê.
fn find(client: &Client, text: &str) -> Said {
    until(client, text, |it| texts(it, 1).iter().any(|it| it == text));
    client.with(|it| it.pages[&1].all.iter().find(|it| it.text() == text).unwrap().clone())
}

#[test]
fn an_answer_carries_what_it_answers() {
    let place = Place::new("responder");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let (server, [ana, bia, leo]) = three_in(&place, &setup);
    let known = ana.with(|it| it.key.unwrap());
    say(&ana, 1, 1, "Que horas?");
    let first = find(&bia, "Que horas?");
    let answer = |who: u8, text: &str, to: i64, of: &str| {
        write(&bia, who, 1, text, Vec::new()).replying(&key(who), known, to, of.into())
    };
    let post = answer(2, "Às nove", first.id, &first.post.signature);
    bia.ask(Ask::Say { ticket: 2, post });
    let seen = find(&leo, "Às nove");
    let quoted = seen.quoted.as_ref().unwrap();
    assert_eq!((quoted.author, quoted.text()), (key(1).public(), "Que horas?"));
    // Vale também para quem abre depois, e depois de o servidor reiniciar.
    drop((ana, leo, server));
    let server = start(&place.0, &setup).unwrap();
    let ana = enter(&server, 1, "Ana", None);
    until(&ana, "voltar", |it| it.phase == Phase::Open);
    ana.ask(Ask::History { channel: 1, before: None });
    assert_eq!(find(&ana, "Às nove").quoted.unwrap().text(), "Que horas?");
    // Não dá para responder ao que não existe, nem trocar a de quem se responde.
    for (to, of) in [(99, first.post.signature.as_str()), (first.id, "outra")] {
        let post = write(&ana, 1, 1, "hum", Vec::new()).replying(&key(1), known, to, of.into());
        ana.ask(Ask::Say { ticket: 9, post });
        assert!(matches!(trouble(&ana), Trouble::Gone | Trouble::NotAllowed));
    }
    // Apagada a primeira, a resposta continua, sem ela.
    ana.ask(Ask::Delete { id: first.id });
    until(&ana, "sem a citada", |it| {
        it.pages[&1].all.len() == 1 && it.pages[&1].all[0].quoted.is_none()
    });
}

/// Em um canal de atendimento, cada um só vê o que é seu. Quem está de fora não percebe nada, por
/// caminho nenhum: nem conversa, nem busca, nem arquivo, nem que há algo por ler.
#[test]
#[allow(clippy::too_many_lines)]
fn a_ticket_is_seen_only_by_its_owner_and_the_staff() {
    let place = Place::new("atendimento");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let (server, [ana, bia, leo]) = three_in(&place, &setup);
    let known = ana.with(|it| it.key.unwrap());
    say(&ana, 1, 1, "conte o seu problema aqui");
    let public = find(&leo, "conte o seu problema aqui");
    let mut channel = ana.with(|it| it.channels[0].clone());
    assert_eq!(channel.mode, Some(Mode::Open));
    channel.mode = Some(Mode::Tickets);
    ana.ask(Ask::ChangeChannel(channel.clone()));
    until(&bia, "o tipo", |it| it.channels[0].mode == Some(Mode::Tickets));
    // Um programa antigo muda o nome sem saber do tipo, e o canal continua fechado.
    ana.ask(Ask::ChangeChannel(Channel { mode: None, name: "ajuda".into(), ..channel }));
    until(&bia, "o nome", |it| it.channels[0].name == "ajuda");
    assert_eq!(bia.with(|it| it.channels[0].mode), Some(Mode::Tickets));

    let sha256 = upload_bytes((&address(&server), &key(2), known), &[9; 3000]).unwrap();
    let file = Attached { sha256, name: "prova.png".into(), size: 3000 };
    let post = write(&bia, 2, 1, "me ajuda com um segredo", vec![file.clone()]);
    bia.ask(Ask::Say { ticket: 2, post });
    let ticket = find(&ana, "me ajuda com um segredo");
    assert_eq!(ticket.whose, Some(key(2).public()));
    find(&bia, "me ajuda com um segredo");
    // A dona responde: chega à Bia, e a mais ninguém.
    let answer = |text: &str, to: &Said| {
        let post = write(&ana, 1, 1, text, Vec::new());
        post.replying(&key(1), known, to.id, to.post.signature.clone())
    };
    ana.ask(Ask::Say { ticket: 3, post: answer("claro, me conta", &ticket) });
    let reply = find(&bia, "claro, me conta");
    // Sem responder a nada, com o nome de quem.
    let post = Post { to: Some(key(2).public()), ..write(&ana, 1, 1, "resolvido", Vec::new()) };
    ana.ask(Ask::Say { ticket: 4, post });
    let done = find(&bia, "resolvido");
    // Mexer nela por dentro também não vaza.
    ana.ask(Ask::Pin { id: ticket.id, on: true });
    ana.ask(Ask::React { id: ticket.id, emoji: "👍".into(), on: true });
    let edit = Edit::write(&key(2), (known, &ticket.post.signature), now(), "outro segredo".into());
    bia.ask(Ask::Edit { id: ticket.id, edit });
    until(&ana, "mudar", |it| {
        let said = it.pages[&1].all.iter().find(|it| it.id == ticket.id).unwrap();
        said.text() == "outro segredo" && said.pinned && said.reactions.len() == 1
    });

    // Leo escreve no mesmo canal, e nem ele nem a Bia sabem um do outro.
    say(&leo, 3, 5, "o meu é outro");
    find(&ana, "o meu é outro");
    find(&leo, "o meu é outro");
    let fresh = |who: u8, name: &str| {
        let client = enter(&server, who, name, None);
        until(&client, "entrar", |it| it.phase == Phase::Open);
        client.ask(Ask::History { channel: 1, before: None });
        until(&client, "a página", |it| it.pages.get(&1).is_some_and(|it| it.ready));
        client
    };
    let again = fresh(3, "Leo");
    for client in [&leo, &again] {
        assert_eq!(client.with(|it| texts(it, 1)), ["conte o seu problema aqui", "o meu é outro"]);
    }
    let other = fresh(4, "Duda");
    assert_eq!(other.with(|it| texts(it, 1)), ["conte o seu problema aqui"]);
    // Nem que há algo por ler.
    assert_eq!(other.with(|it| it.channels[0].last), public.id);
    assert!(again.with(|it| it.channels[0].last) < ana.with(|it| it.channels[0].last) + 1);
    for word in ["segredo", "claro", "resolvido", "outro"] {
        other.ask(Ask::Search { text: word.into() });
        until(&other, "buscar", |it| it.found.as_ref().is_some_and(|(text, _)| text == word));
        assert!(other.with(|it| it.found.as_ref().unwrap().1.is_empty()), "{word}");
    }
    other.ask(Ask::Pins { channel: 1 });
    until(&other, "as fixadas", |it| it.pins.get(&1).is_some_and(Vec::is_empty));
    let get = |who| fetch((&address(&server), &key(who), known), &file.sha256, 100_000);
    assert!(get(4).is_err() && get(3).is_err() && get(2).is_ok() && get(1).is_ok());
    // Sabendo os números, é como se não existissem.
    for id in [ticket.id, reply.id, done.id] {
        for ask in [
            Ask::Edits { id },
            Ask::Delete { id },
            Ask::React { id, emoji: "👍".into(), on: true },
            Ask::Vote { id, options: Vec::new() },
            Ask::Report { id, reason: "oi".into() },
        ] {
            other.ask(ask.clone());
            assert!(matches!(trouble(&other), Trouble::Gone | Trouble::NotAllowed), "{ask:?}");
        }
        let post = write(&other, 4, 1, "intrusa", Vec::new());
        let post = post.replying(&key(4), known, id, ticket.post.signature.clone());
        other.ask(Ask::Say { ticket: 9, post });
        assert!(matches!(trouble(&other), Trouble::Gone | Trouble::NotAllowed));
    }
    // De volta a um canal comum, o que era de poucos continua de poucos.
    let mut channel = ana.with(|it| it.channels[0].clone());
    channel.mode = Some(Mode::Open);
    ana.ask(Ask::ChangeChannel(channel.clone()));
    until(&other, "abrir", |it| it.channels[0].mode == Some(Mode::Open));
    ana.ask(Ask::Say { ticket: 10, post: answer("ainda só entre nós", &ticket) });
    find(&bia, "ainda só entre nós");
    say(&ana, 1, 11, "agora é de todos");
    find(&other, "agora é de todos");
    assert_eq!(other.with(|it| texts(it, 1)).len(), 2);
    drop(other);
    assert_eq!(fresh(4, "Duda").with(|it| texts(it, 1)).len(), 2);
    // Apagada, só quem a via fica sabendo.
    bia.ask(Ask::Delete { id: ticket.id });
    until(&ana, "apagar", |it| !it.pages[&1].all.iter().any(|it| it.id == ticket.id));

    // Um canal de avisos: todos leem, e só quem cuida escreve.
    channel.mode = Some(Mode::Notices);
    ana.ask(Ask::ChangeChannel(channel));
    until(&leo, "avisos", |it| it.channels[0].mode == Some(Mode::Notices));
    say(&leo, 3, 12, "posso?");
    assert_eq!(trouble(&leo), Trouble::NotAllowed);
    say(&ana, 1, 13, "atenção");
    find(&leo, "atenção");
}

/// Cada um reage uma vez com cada emoji, e só com emojis.
#[test]
fn reactions_are_counted_and_taken_back() {
    let place = Place::new("reagir");
    let (_server, [ana, bia, leo]) = three(&place);
    say(&ana, 1, 1, "ganhamos");
    let id = find(&leo, "ganhamos").id;
    let react = |by: &Client, emoji: &str, on| {
        by.ask(Ask::React { id, emoji: emoji.into(), on });
    };
    let seen = |it: &State| -> Vec<(String, usize)> {
        let said = it.pages[&1].all.iter().find(|it| it.id == id).unwrap();
        said.reactions.iter().map(|it| (it.emoji.clone(), it.who.len())).collect()
    };
    let want = |all: &[(&str, usize)]| -> Vec<(String, usize)> {
        all.iter().map(|(emoji, count)| ((*emoji).to_owned(), *count)).collect()
    };
    react(&bia, "🔥", true);
    until(&leo, "a primeira", |it| seen(it) == want(&[("🔥", 1)]));
    react(&leo, "🔥", true);
    react(&leo, "🔥", true);
    react(&leo, "❤️", true);
    until(&ana, "as outras", |it| seen(it) == want(&[("🔥", 2), ("❤️", 1)]));
    react(&bia, "🔥", false);
    until(&ana, "tirar", |it| seen(it) == want(&[("🔥", 1), ("❤️", 1)]));
    for word in ["bobo", "", "a", "🔥 x", "<b>"] {
        react(&bia, word, true);
        assert_eq!(trouble(&bia), Trouble::NotAllowed, "{word}");
    }
    ana.ask(Ask::Delete { id });
    until(&leo, "apagar", |it| it.pages[&1].all.is_empty());
}

/// O cargo que aparece à parte continua assim quando um programa antigo o muda.
#[test]
fn a_grade_may_stand_apart() {
    let place = Place::new("aparte");
    let (_server, [ana, _bia, leo]) = three(&place);
    ana.ask(Ask::NewGrade { name: "bots".into() });
    until(&ana, "o cargo", |it| it.grades.len() == 1);
    let grade = ana.with(|it| it.grades[0].clone());
    assert_eq!(grade.apart, Some(false));
    ana.ask(Ask::ChangeGrade(Grade { apart: Some(true), ..grade.clone() }));
    until(&leo, "à parte", |it| it.grades.first().is_some_and(|it| it.apart == Some(true)));
    ana.ask(Ask::ChangeGrade(Grade { apart: None, name: "robôs".into(), ..grade }));
    until(&leo, "o nome", |it| it.grades[0].name == "robôs");
    assert_eq!(leo.with(|it| it.grades[0].apart), Some(true));
}

/// Uma categoria tem várias salas de texto e de voz, e só mostra a cada um as que ele vê.
#[test]
fn a_category_holds_many_rooms() {
    let place = Place::new("categorias");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let (server, [ana, bia, leo]) = three_in(&place, &setup);
    for name in ["mapas", "segredo"] {
        ana.ask(Ask::NewChannel { name: name.into() });
    }
    ana.ask(Ask::NewVoice { name: "time dois".into() });
    until(&ana, "os canais", |it| it.channels.len() == 3 && it.voices.len() == 2);
    bia.ask(Ask::NewCategory { name: "Jogos".into() });
    assert_eq!(trouble(&bia), Trouble::NotAllowed);
    for name in ["Jogos", "Música"] {
        ana.ask(Ask::NewCategory { name: name.into() });
    }
    until(&ana, "as categorias", |it| it.categories.len() == 2);
    assert!(leo.with(|it| it.categories.is_empty()), "vazia, só quem cuida vê");
    let [first, second] = ana.with(|it| [it.categories[0].id, it.categories[1].id]);
    let text = ana.with(|it| it.channels.iter().map(|it| it.id).collect::<Vec<_>>());
    let voice = ana.with(|it| it.voices.iter().map(|it| it.id).collect::<Vec<_>>());
    let rooms =
        [Sign::Text(text[1]), Sign::Text(text[2]), Sign::Voice(voice[0]), Sign::Voice(voice[1])];
    for room in rooms {
        ana.ask(Ask::Place { room, category: Some(first) });
    }
    until(&leo, "todas nela", |it| it.categories.len() == 1 && it.categories[0].rooms == rooms);
    // Uma sala que Leo não vê também não aparece na categoria dele.
    let mut secret = ana.with(|it| it.channels[2].clone());
    secret.access = Some(Access::Only(Vec::new()));
    ana.ask(Ask::ChangeChannel(secret));
    until(&leo, "sem a secreta", |it| it.categories[0].rooms.len() == 3 && it.channels.len() == 2);
    until(&ana, "a dona vê", |it| it.categories[0].rooms.len() == 4);
    // Um canal fica em uma só, e apagado sai dela.
    ana.ask(Ask::Place { room: rooms[0], category: Some(second) });
    until(&leo, "mudar", |it| it.categories.len() == 2 && it.categories[1].rooms == [rooms[0]]);
    ana.ask(Ask::MoveCategory { id: second, before: Some(first) });
    until(&leo, "a ordem", |it| it.categories[0].name == "Música");
    ana.ask(Ask::DropChannel { id: text[1] });
    until(&leo, "apagado", |it| it.categories.len() == 1 && it.categories[0].name == "Jogos");
    ana.ask(Ask::RenameCategory { id: first, name: "Partidas".into() });
    until(&leo, "o nome", |it| it.categories[0].name == "Partidas");
    // Vale depois de reiniciar. Sem a categoria, as salas continuam.
    drop((ana, bia, leo, server));
    let server = start(&place.0, &setup).unwrap();
    let ana = enter(&server, 1, "Ana", None);
    until(&ana, "voltar", |it| it.categories.len() == 2 && it.categories[1].rooms.len() == 3);
    ana.ask(Ask::DropCategory { id: first });
    until(&ana, "sem ela", |it| it.categories.len() == 1 && it.voices.len() == 2);
}

/// Com o servidor no ar, vai para outra pasta, e volta inteiro, com a mesma chave.
#[test]
fn a_backup_comes_back_whole() {
    use nekoyobu_server::backup::{self, Backups, Plan};
    let (place, away, back) =
        (Place::new("backup"), Place::new("nuvem"), Place::new("backup-volta"));
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let (server, [ana, bia, leo]) = three_in(&place, &setup);
    let known = ana.with(|it| it.key.unwrap());
    say(&ana, 1, 1, "antes do backup");
    find(&leo, "antes do backup");
    let send = |name: &str, data: &[u8]| {
        let sha256 = upload_bytes((&address(&server), &key(1), known), data).unwrap();
        let file = Attached { sha256, name: name.into(), size: data.len() as u64 };
        let post = write(&ana, 1, 1, name, vec![file.clone()]);
        ana.ask(Ask::Say { ticket: 7, post });
        find(&leo, name);
        file.sha256
    };
    let map = send("mapa", &vec![3; 200_000]);
    let code = backup::new_code().unwrap();
    let plan = Plan { folder: away.0.join("Toca"), keep: 2, code: code.clone(), ..Plan::default() };
    // Um disco que não está ligado não vira uma pasta nova.
    let lost = Plan { folder: away.0.join("disco").join("Toca"), ..plan.clone() };
    assert!(backup::make(&place.0, &setup, &lost).is_err() && !away.0.join("disco").exists());
    let first = backup::make(&place.0, &setup, &plan).unwrap();
    assert_eq!(backup::code_in(&plan.folder), Some(code.replace('-', "")));
    let kept = || std::fs::read_dir(plan.folder.join("arquivos")).unwrap().count();
    assert_eq!(kept(), 1);
    // Nada fica à vista na pasta, nem o nome do arquivo.
    for file in std::fs::read_dir(plan.folder.join("arquivos")).unwrap().flatten() {
        assert_ne!(file.file_name().to_string_lossy(), map);
    }
    let named = |brand: brand::Brand| plan.folder.join(format!("copia-{first}{}", brand.backup));
    let text = std::fs::read(named(brand::NOW)).unwrap();
    assert!(!text.windows(6).any(|it| it == b"backup" || it == b"SQLite"));
    // Feita com o outro nome, ela vale igual, até para restaurar.
    std::fs::rename(named(brand::NOW), named(brand::OTHER)).unwrap();

    // Apagado do servidor, o arquivo só sai do backup quando nenhuma cópia o cita.
    let id = find(&ana, "mapa").id;
    ana.ask(Ask::Delete { id });
    until(&leo, "apagar", |it| !texts(it, 1).iter().any(|it| it == "mapa"));
    say(&bia, 2, 1, "depois do backup");
    find(&leo, "depois do backup");
    std::fs::remove_dir_all(place.0.join("arquivos").join(&map[..2])).unwrap();
    let locked = Plan { locked: true, ..plan.clone() };
    let second = backup::make(&place.0, &setup, &locked).unwrap();
    assert!(second > first && backup::code_in(&plan.folder).is_none());
    assert_eq!((backup::all(&plan.folder), kept()), (vec![second, first], 1));
    let third = backup::make(&place.0, &setup, &locked).unwrap();
    assert_eq!((backup::all(&plan.folder), kept()), (vec![third, second], 0));

    // Na hora certa, sozinho.
    let shelf = Plan { folder: away.0.join("Sozinho"), ..plan.clone() };
    let backups = Backups::start(place.0.clone(), setup.clone(), shelf.clone());
    let wait = |what: &str, count: usize| {
        let start = Instant::now();
        while backup::all(&shelf.folder).len() < count || backups.status().is_busy {
            assert!(start.elapsed() < Duration::from_secs(8), "{what}: {:?}", backups.status());
            thread::sleep(Duration::from_millis(10));
        }
    };
    wait("a primeira", 1);
    backups.now();
    wait("a pedida", 2);
    assert!(backups.status().trouble.is_none() && backups.status().last.is_some());
    drop((backups, ana, bia, leo, server));

    // Em outro lugar, com o código: a chave é a mesma, e as assinaturas continuam valendo.
    let wrong = backup::new_code().unwrap();
    assert!(backup::restore(&plan.folder, third, &wrong, &back.0).is_err());
    let (read, missing) = backup::restore(&plan.folder, third, &code, &back.0).unwrap();
    assert_eq!((&read, missing), (&setup, 0));
    assert!(backup::restore(&plan.folder, third, &code, &back.0).is_err(), "já há um ali");
    let server = start(&back.0, &read).unwrap();
    let ana = enter(&server, 1, "Ana", None);
    until(&ana, "voltar", |it| it.phase == Phase::Open && it.members.len() == 3);
    assert_eq!(ana.with(|it| it.key), Some(known));
    ana.ask(Ask::History { channel: 1, before: None });
    find(&ana, "antes do backup");
    find(&ana, "depois do backup");
}

#[test]
fn what_matters_stays_pinned() {
    let place = Place::new("fixar");
    let (_server, [ana, bia, leo]) = three(&place);
    say(&bia, 2, 1, "O endereço é este");
    let id = find(&ana, "O endereço é este").id;
    bia.ask(Ask::Pin { id, on: true });
    assert_eq!(trouble(&bia), Trouble::NotAllowed, "só quem cuida das mensagens");
    leo.ask(Ask::Pins { channel: 1 });
    until(&leo, "nenhuma", |it| it.pins.get(&1).is_some_and(Vec::is_empty));
    ana.ask(Ask::Pin { id, on: true });
    until(&leo, "a fixada chega sozinha", |it| {
        it.pins[&1].len() == 1 && it.pages[&1].all[0].pinned
    });
    ana.ask(Ask::Pin { id, on: false });
    until(&leo, "solta", |it| it.pins[&1].is_empty() && !it.pages[&1].all[0].pinned);
    ana.ask(Ask::Pin { id, on: true });
    until(&leo, "de novo", |it| it.pins[&1].len() == 1);
    ana.ask(Ask::Delete { id });
    until(&leo, "apagada, não está mais fixada", |it| it.pins[&1].is_empty());
}

#[test]
fn a_poll_counts_each_one_once() {
    let place = Place::new("enquete");
    let (_server, [ana, bia, leo]) = three(&place);
    let known = ana.with(|it| it.key.unwrap());
    let ask = |many: bool, ticket: u64| {
        let options = ["sexta", "sábado", "domingo"].map(str::to_owned);
        let poll = Poll::draft(&format!("Que dia? {ticket}"), &options, many).unwrap();
        let post = write(&bia, 2, 1, &poll.text(), Vec::new()).asking(&key(2), known, poll);
        bia.ask(Ask::Say { ticket, post: post.clone() });
        find(&ana, &post.text).id
    };
    let tally = |client: &Client, id: i64| {
        client.with(|it| it.pages[&1].all.iter().find(|it| it.id == id).unwrap().tally.clone())
    };
    let counts = |client: &Client, id: i64| {
        let tally = tally(client, id).unwrap_or_default();
        [0, 1, 2].map(|at| tally.who(at).count())
    };
    let wait = |id: i64, want: [usize; 3]| {
        let start = Instant::now();
        while counts(&leo, id) != want {
            assert!(
                start.elapsed() < Duration::from_secs(8),
                "{:?} e não {want:?}",
                counts(&leo, id)
            );
            thread::sleep(Duration::from_millis(5));
        }
    };
    let id = ask(false, 1);
    find(&leo, "Que dia? 1\n1. sexta\n2. sábado\n3. domingo");
    ana.ask(Ask::Vote { id, options: vec![1] });
    leo.ask(Ask::Vote { id, options: vec![1] });
    wait(id, [0, 2, 0]);
    // Mudar de ideia não conta dois, e dá para tirar o voto.
    ana.ask(Ask::Vote { id, options: vec![0] });
    wait(id, [1, 1, 0]);
    ana.ask(Ask::Vote { id, options: Vec::new() });
    wait(id, [0, 1, 0]);
    for options in [vec![0, 1], vec![7]] {
        ana.ask(Ask::Vote { id, options });
        assert_eq!(trouble(&ana), Trouble::NotAllowed);
    }
    let many = ask(true, 2);
    find(&leo, "Que dia? 2\n1. sexta\n2. sábado\n3. domingo");
    ana.ask(Ask::Vote { id: many, options: vec![2, 0, 2] });
    wait(many, [1, 0, 1]);
    // Encerrada, ninguém mais vota. Leo não fez nem cuida dela.
    leo.ask(Ask::ClosePoll { id });
    assert_eq!(trouble(&leo), Trouble::NotAllowed);
    bia.ask(Ask::ClosePoll { id });
    let start = Instant::now();
    while !tally(&leo, id).unwrap().closed {
        assert!(start.elapsed() < Duration::from_secs(8));
        thread::sleep(Duration::from_millis(5));
    }
    ana.ask(Ask::Vote { id, options: vec![0] });
    assert_eq!(trouble(&ana), Trouble::NotAllowed);
    // Nem se muda a pergunta depois dos votos.
    let of = bia
        .with(|it| it.pages[&1].all.iter().find(|it| it.id == id).unwrap().post.signature.clone());
    let edit = Edit::write(&key(2), (known, &of), now(), "Outra".into());
    bia.ask(Ask::Edit { id, edit });
    assert_eq!(trouble(&bia), Trouble::NotAllowed);
    // O texto precisa dizer o mesmo que a enquete: um programa antigo só vê o texto.
    let poll = Poll::draft("Vai?", &["sim".into(), "não".into()], false).unwrap();
    let post = write(&bia, 2, 1, "Outra coisa", Vec::new()).asking(&key(2), known, poll);
    bia.ask(Ask::Say { ticket: 8, post });
    assert_eq!(trouble(&bia), Trouble::NotAllowed);
}

#[test]
fn the_owner_chooses_the_sounds_and_everyone_plays_them() {
    let place = Place::new("sons");
    let (server, [ana, bia, leo]) = three(&place);
    let known = ana.with(|it| it.key.unwrap());
    let sent =
        |who: u8, data: &[u8]| upload_bytes((&address(&server), &key(who), known), data).unwrap();
    let horn = sent(1, &[7; 5000]);
    bia.ask(Ask::AddSound { name: "Buzina".into(), sha256: horn.clone() });
    assert_eq!(trouble(&bia), Trouble::NotAllowed, "só o dono");
    let big = sent(1, &vec![1; Sound::BIGGEST as usize + 1]);
    ana.ask(Ask::AddSound { name: "Grande".into(), sha256: big });
    assert_eq!(trouble(&ana), Trouble::TooBig);
    ana.ask(Ask::AddSound { name: "Buzina".into(), sha256: horn.clone() });
    until(&leo, "o som", |it| it.sounds.len() == 1 && it.sounds[0].name == "Buzina");
    let id = leo.with(|it| it.sounds[0].id);
    assert_eq!(fetch((&address(&server), &key(3), known), &horn, 1 << 20).unwrap(), [7; 5000]);
    // Só em um canal de voz, e só quem está nele ouve.
    leo.ask(Ask::PlaySound { id });
    assert_eq!(trouble(&leo), Trouble::NotAllowed);
    let voice = ana.with(|it| it.voices[0].id);
    for client in [&bia, &leo] {
        let ticket = Ticket::random().unwrap().to_string();
        client.ask(Ask::Voice { channel: Some(voice), ticket, doing: Doing::default() });
    }
    until(&ana, "na voz", |it| it.voices[0].people.len() == 2);
    leo.ask(Ask::PlaySound { id });
    let played = |client: &Client| {
        let start = Instant::now();
        loop {
            match client.poll() {
                Some(Event::Played(id, by)) => return Some((id, by)),
                Some(_) => {}
                None if start.elapsed() > Duration::from_millis(600) => return None,
                None => thread::sleep(Duration::from_millis(5)),
            }
        }
    };
    let want = Some((id, key(3).public()));
    assert_eq!([played(&bia), played(&leo), played(&ana)], [want, want, None]);
    // Sem metralhadora.
    leo.ask(Ask::PlaySound { id });
    leo.ask(Ask::PlaySound { id });
    assert_eq!(trouble(&leo), Trouble::TooFast);
    // O que saiu da lista some, com o arquivo.
    ana.ask(Ask::DropSound { id });
    until(&leo, "sem som", |it| it.sounds.is_empty());
}

#[test]
fn a_report_reaches_who_takes_care_and_never_the_reported() {
    let place = Place::new("denunciar");
    let (_server, [ana, bia, leo]) = three(&place);
    ana.ask(Ask::SetRole { key: key(2).public(), role: Role::Admin });
    until(&bia, "administradora", |it| it.role == Role::Admin);
    say(&leo, 3, 1, "ofensa");
    let id = find(&ana, "ofensa").id;
    leo.ask(Ask::Report { id, reason: "eu mesmo".into() });
    assert_eq!(trouble(&leo), Trouble::NotAllowed);
    say(&bia, 2, 1, "da Bia");
    let hers = find(&leo, "da Bia").id;
    // Sobre a administradora: só a dona vê, e ela não a encerra.
    leo.ask(Ask::Report { id: hers, reason: "abuso".into() });
    until(&ana, "a denúncia", |it| it.reports.len() == 1);
    let report = ana.with(|it| it.reports[0].clone());
    assert_eq!((report.text.as_str(), report.reason.as_str()), ("da Bia", "abuso"));
    assert_eq!((report.by.key, report.about.key), (key(3).public(), key(2).public()));
    ana.ask(Ask::Report { id, reason: String::new() });
    until(&bia, "a outra", |it| it.reports.len() == 1 && it.reports[0].message == id);
    bia.ask(Ask::CloseReport { id: report.id });
    assert_eq!(trouble(&bia), Trouble::Gone);
    leo.ask(Ask::Reports);
    assert_eq!(trouble(&leo), Trouble::NotAllowed);
    assert!(leo.with(|it| it.reports.is_empty()));
    // Apagar a mensagem não apaga a denúncia, e repetir não dobra.
    leo.ask(Ask::Delete { id });
    ana.ask(Ask::Report { id: hers, reason: "de novo".into() });
    until(&ana, "três", |it| it.reports.len() == 3);
    ana.ask(Ask::CloseReport { id: report.id });
    until(&ana, "encerrada", |it| it.reports.iter().all(|it| it.id != report.id));
}

/// A conta de Bia vale em dois computadores ao mesmo tempo, até ela desvincular um.
#[test]
fn an_unlinked_computer_loses_the_server_at_once() {
    let place = Place::new("vinculados");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let ana = enter(&server, 1, "Ana", None);
    let account = Pair::from_seed([2; 32]).unwrap();
    assert_eq!(account.public(), key(2).public());
    let [keeper, desktop, laptop] = [(); 3].map(|()| Pair::random().unwrap());
    let roster = |version, all: &[&Pair]| {
        Roster::new(&account, &keeper, version, all.iter().map(|it| it.public()).collect())
    };
    let (both, one) = (roster(1, &[&desktop, &laptop]), roster(2, &[&desktop]));
    let desktop_again = Pair::from_seed(desktop.seed()).unwrap();
    let on = |device, roster: &Roster| Some(Arc::new(Linked { device, roster: roster.clone() }));
    let (on_desktop, on_laptop) = (on(desktop, &both), on(laptop, &both));
    let open = |linked: Option<Arc<Linked>>| {
        let me = key(2).linked_by(linked);
        Client::open(address(&server), me, "Bia".into(), None, None)
    };
    let (main, other) = (open(on_desktop), open(on_laptop.clone()));
    for bia in [&main, &other] {
        until(bia, "entrar", |it| it.phase == Phase::Open && !it.voices.is_empty());
    }
    let (voice, secret) = other.with(|it| (it.voices[0].id, it.voices[0].secret.clone()));
    let ticket = Ticket::random().unwrap().to_string();
    other.ask(Ask::Voice { channel: Some(voice), ticket, doing: Doing::default() });
    until(&ana, "na voz", |it| it.voices.first().is_some_and(|it| it.people.len() == 1));

    main.set_linked(on(desktop_again, &one));
    until(&other, "desligado", |it| {
        it.phase == Phase::Unlinked && it.unlinked.as_ref() == Some(&one)
    });
    // Sai da voz, e a senha que ele conhecia não vale mais.
    until(&ana, "fora da voz", |it| it.voices[0].people.is_empty());
    until(&main, "outra senha", |it| it.voices[0].secret != secret);
    assert_eq!(main.with(|it| it.phase), Phase::Open);
    // Voltar não adianta, nem calando, e nem para baixar um arquivo.
    for linked in [on_laptop.clone(), None] {
        let again = open(linked.clone());
        until(&again, "recusado", |it| it.phase == Phase::Unlinked);
        let me = key(2).linked_by(linked);
        let known = main.with(|it| it.key).unwrap();
        assert!(upload_bytes((&address(&server), &me, known), b"oi").is_err());
    }
    // A lista fica salva: vale também depois de o servidor reiniciar.
    drop((ana, main, other, server));
    let server = start(&place.0, &setup).unwrap();
    let me = key(2).linked_by(on_laptop);
    let again = Client::open(address(&server), me, "Bia".into(), None, None);
    until(&again, "ainda recusado", |it| it.phase == Phase::Unlinked);
}

/// Quem cuida das pessoas tira alguém do canal de voz, e ela pode voltar.
#[test]
fn someone_can_be_expelled_from_a_voice_channel() {
    let place = Place::new("expulsar");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let [ana, bia, leo] = [(1, "Ana"), (2, "Bia"), (3, "Leo")]
        .map(|(number, name)| enter(&server, number, name, None));
    until(&ana, "os três", |it| it.members.len() == 3 && !it.voices.is_empty());
    until(&leo, "ver o canal", |it| !it.voices.is_empty());
    let (voice, who) = (ana.with(|it| it.voices[0].id), key(3).public());
    ana.ask(Ask::Expel(who));
    assert_eq!(trouble(&ana), Trouble::Gone, "não está em canal nenhum");
    let ticket = Ticket::random().unwrap().to_string();
    let come = Ask::Voice { channel: Some(voice), ticket, doing: Doing::default() };
    leo.ask(come.clone());
    until(&ana, "Leo entrar", |it| it.voices[0].people.len() == 1);
    bia.ask(Ask::Expel(who));
    assert_eq!(trouble(&bia), Trouble::NotAllowed);
    ana.ask(Ask::Expel(who));
    let start = Instant::now();
    let event = loop {
        if let Some(event) = leo.poll() {
            break event;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "ninguém avisou Leo");
        thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(event, Event::Expelled("Ana".into()));
    until(&ana, "Leo fora", |it| it.voices[0].people.is_empty());
    leo.ask(come);
    until(&ana, "Leo de volta", |it| it.voices[0].people.len() == 1);
    // Só o dono empresta o repasse a uma sala de fora, e com uma senha de verdade.
    for (client, pass) in [(&bia, "0a".repeat(12)), (&ana, "0a".into()), (&ana, "zz".repeat(12))] {
        client.ask(Ask::Lend(pass));
        assert_eq!(trouble(client), Trouble::NotAllowed);
    }
}

/// Quem cuida das pessoas leva alguém a outro canal de voz, e só a um que os dois veem.
#[test]
fn people_are_carried_between_voice_channels() {
    let place = Place::new("levar");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let [ana, bia, leo] = [(1, "Ana"), (2, "Bia"), (3, "Leo")]
        .map(|(number, name)| enter(&server, number, name, None));
    until(&ana, "entrar", |it| it.phase == Phase::Open);
    ana.ask(Ask::NewVoice { name: "jogos".into() });
    ana.ask(Ask::NewVoice { name: "chefes".into() });
    for client in [&ana, &bia, &leo] {
        until(client, "ver os canais", |it| it.voices.len() == 3);
    }
    let [first, second, closed] =
        ana.with(|it| [it.voices[0].id, it.voices[1].id, it.voices[2].id]);
    let carry = |by: &Client, who: u8, channel| {
        by.ask(Ask::Carry { key: key(who).public(), channel, keep: true });
    };
    carry(&ana, 3, second);
    assert_eq!(trouble(&ana), Trouble::Gone, "Leo não está em canal nenhum");
    let ticket = Ticket::random().unwrap().to_string();
    leo.ask(Ask::Voice { channel: Some(first), ticket, doing: Doing::default() });
    until(&ana, "Leo entrar", |it| it.voices[0].people.len() == 1);
    carry(&bia, 3, second);
    assert_eq!(trouble(&bia), Trouble::NotAllowed);
    carry(&ana, 3, second);
    let start = Instant::now();
    let event = loop {
        if let Some(event) = leo.poll() {
            break event;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "ninguém avisou Leo");
        thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(event, Event::Carried(second, "Ana".into(), true));
    // Um canal que ele não vê não serve de destino.
    let access = Access::Only(Vec::new());
    ana.ask(Ask::ChangeVoice { id: closed, name: "chefes".into(), access });
    until(&leo, "não ver o fechado", |it| it.voices.len() == 2);
    carry(&ana, 3, closed);
    assert_eq!(trouble(&ana), Trouble::Gone);

    // Um programa antigo não entende, e quem pediu fica sabendo.
    let purpose = Purpose::Talk { code: None };
    let mut old = connect(&address(&server), &key(5), None).unwrap();
    let hello = Hello {
        version: VERSION,
        name: "Eva".into(),
        purpose,
        voice: true,
        moves: false,
        level: 0,
        mood: Mood::default(),
        phrase: String::new(),
        badge: None,
        look: 0,
        session: String::new(),
        device: String::new(),
    };
    old.send(&hello).unwrap();
    let ticket = Ticket::random().unwrap().to_string();
    old.send(&Ask::Voice { channel: Some(first), ticket, doing: Doing::default() }).unwrap();
    until(&ana, "Eva entrar", |it| it.voices[0].people.contains(&key(5).public()));
    carry(&ana, 5, second);
    assert_eq!(trouble(&ana), Trouble::Old);
}

#[test]
fn who_leaves_can_take_the_words_along() {
    let place = Place::new("saida");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let ana = enter(&server, 1, "Ana", None);
    let leo = enter(&server, 4, "Leo", None);
    until(&ana, "entrar", |it| it.phase == Phase::Open);
    // Sem aprovação, entra direto.
    until(&leo, "entrar", |it| it.phase == Phase::Open);
    ana.ask(Ask::History { channel: 1, before: None });
    until(&ana, "abrir", |it| it.pages.get(&1).is_some_and(|it| it.ready));
    say(&leo, 4, 1, "tchau");
    until(&ana, "ler", |it| texts(it, 1) == ["tchau"]);
    ana.ask(Ask::Leave { erase: false });
    assert_eq!(trouble(&ana), Trouble::NotAllowed, "o dono fica");
    leo.ask(Ask::Leave { erase: true });
    until(&ana, "esquecer", |it| texts(it, 1).is_empty() && it.members.len() == 1);
}

#[test]
fn voice_channels_show_who_is_there_and_shut_out_who_left() {
    let place = Place::new("voz");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let [ana, bia, leo] = [(1, "Ana"), (2, "Bia"), (3, "Leo")]
        .map(|(number, name)| enter(&server, number, name, None));
    for client in [&ana, &bia, &leo] {
        until(client, "ver o canal de voz", |it| {
            it.voices.len() == 1 && it.rules.is_some_and(|rules| rules.relay)
        });
    }
    bia.ask(Ask::NewVoice { name: "meu".into() });
    assert_eq!(trouble(&bia), Trouble::NotAllowed);
    ana.ask(Ask::NewVoice { name: "jogos".into() });
    until(&bia, "ver o novo", |it| it.voices.len() == 2);
    let (first, second) = bia.with(|it| (it.voices[0].id, it.voices[1].id));

    let tickets = [(); 3].map(|()| Ticket::random().unwrap());
    let sit = |client: &Client, channel, ticket: Ticket| {
        client.ask(Ask::Voice { channel, ticket: ticket.to_string(), doing: Doing::default() });
    };
    sit(&ana, Some(first), tickets[0]);
    sit(&bia, Some(first), tickets[1]);
    sit(&leo, Some(second), tickets[2]);
    let people = |it: &State| it.voices.iter().map(|it| it.people.len()).collect::<Vec<_>>();
    until(&leo, "ver quem está em cada um", |it| people(it) == [2, 1]);
    // Quem está de fora vê quem transmite, e quando para.
    let screen = Doing { screen: true, ..Doing::default() };
    let show =
        |doing| ana.ask(Ask::Voice { channel: Some(first), ticket: tickets[0].to_string(), doing });
    show(screen);
    until(&leo, "ver a transmissão", |it| it.voices[0].doing == [(key(1).public(), screen)]);
    show(Doing::default());
    until(&leo, "ver que acabou", |it| it.voices[0].doing.is_empty() && people(it) == [2, 1]);
    sit(&leo, Some(99), tickets[2]);
    assert_eq!(trouble(&leo), Trouble::Gone);

    // O repasse, pela mesma porta em UDP: só entre os do mesmo canal.
    let sockets = [(); 3].map(|()| {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.connect(server.address).unwrap();
        socket.set_read_timeout(Some(Duration::from_millis(400))).unwrap();
        socket
    });
    let hear = |at: usize| {
        let mut buffer = [0; 100];
        sockets[at].recv(&mut buffer).ok().map(|len| buffer[..len].to_vec())
    };
    for (socket, ticket) in sockets.iter().zip(&tickets) {
        socket.send(&ticket.hello()).unwrap();
    }
    assert!((0..3).all(|at| hear(at) == Some(READY_WORD.to_vec())));
    let to = |at: usize| wrap_relayed(tickets[at].number(), b"voz");
    sockets[0].send(&to(1)).unwrap();
    assert_eq!(hear(1), Some(wrap_relayed(tickets[0].number(), b"voz")));
    sockets[0].send(&to(2)).unwrap();
    assert_eq!(hear(2), None);

    // Quem é banido perde a voz, e a senha que ele conhecia muda.
    let secret = ana.with(|it| it.voices[0].secret.clone());
    ana.ask(Ask::Ban { key: key(2).public(), on: true });
    until(&ana, "Bia sair do canal", |it| people(it) == [1, 1] && it.voices[0].secret != secret);
    sockets[0].send(&to(1)).unwrap();
    assert_eq!(hear(1), None);

    // Religado, quem estava continua no canal, com o mesmo bilhete. Apagado, o canal não volta.
    ana.ask(Ask::DropVoice { id: second });
    for client in [&ana, &leo] {
        until(client, "o canal sumir", |it| it.voices.len() == 1);
    }
    let port = server.address.port();
    drop(server);
    until(&ana, "cair", |it| it.phase == Phase::Lost && people(it) == [0]);
    let _server = start(&place.0, &Setup { port, ..setup }).unwrap();
    until(&ana, "voltar ao canal", |it| it.phase == Phase::Open && people(it) == [1]);
    sockets[0].send(&tickets[0].hello()).unwrap();
    assert_eq!(hear(0), Some(READY_WORD.to_vec()));
}

/// Quem espera ser aceito fica quieto: o sinal de vida tem resposta, e a recusa que os servidores
/// antigos davam a ele não vira aviso.
#[test]
fn waiting_is_silent() {
    use nekoyobu_hub::accept;
    let place = Place::new("espera");
    let server = start(&place.0, &setup()).unwrap();
    let mut line = connect(&address(&server), &key(2), None).unwrap();
    let purpose = Purpose::Talk { code: None };
    line.send(&Hello {
        version: VERSION,
        name: "Bia".into(),
        purpose,
        voice: true,
        moves: true,
        level: 0,
        mood: Mood::default(),
        phrase: String::new(),
        badge: None,
        look: 0,
        session: String::new(),
        device: String::new(),
    })
    .unwrap();
    let limit = Duration::from_secs(5);
    assert!(matches!(line.wait::<Tell>(limit).unwrap(), Packet::Message(Tell::Waiting { .. })));
    line.send(&Ask::Ping).unwrap();
    assert!(matches!(line.wait::<Tell>(limit).unwrap(), Packet::Message(Tell::Pong)));

    // Um servidor de antes.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let old = thread::spawn(move || {
        let config = key(9).server().unwrap();
        let mut line = accept(listener.accept().unwrap().0, &config).unwrap();
        line.wait::<Hello>(limit).unwrap();
        line.send(&Tell::Waiting { server: "Toca".into() }).unwrap();
        line.send(&Tell::Sorry { why: Trouble::NotAllowed, ticket: None }).unwrap();
        let refused = Tell::Refused(Refusal::No);
        line.send(&refused).unwrap();
        thread::sleep(Duration::from_millis(500));
    });
    let address = Address { host: "127.0.0.1".into(), port };
    let leo = Client::open(address, key(3), "Leo".into(), None, None);
    until(&leo, "a resposta", |it| it.phase == Phase::Refused(Refusal::No));
    assert_eq!(leo.poll(), None);
    old.join().unwrap();
}

/// Quem hospeda tem o banco na mão. O que ele trocar não aparece como se fosse da pessoa.
#[test]
fn a_changed_message_is_never_shown() {
    let place = Place::new("trocada");
    let setup = Setup { owner: Some(key(1).public()), ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let ana = enter(&server, 1, "Ana", None);
    until(&ana, "entrar", |it| it.phase == Phase::Open);
    ana.ask(Ask::History { channel: 1, before: None });
    let link = "https://exemplo.com/a";
    let (known, picture) = (setup.key().unwrap().public(), vec![9; 5_000]);
    let hash = upload_bytes((&address(&server), &key(1), known), &picture).unwrap();
    for (ticket, text) in ["não vou", &format!("olha {link}")].into_iter().enumerate() {
        say(&ana, 1, ticket as u64, text);
    }
    until(&ana, "chegarem", |it| texts(it, 1).len() == 2 && it.unsent.is_empty());
    let of = ana.with(|it| it.pages[&1].all[1].post.signature.clone());
    let preview = |link: &str| {
        let title = "Um gol".into();
        LinkPreview::write(&key(1), (known, &of), link.into(), title, Some(hash.clone()))
    };
    // De um link que não está na mensagem, não.
    ana.ask(Ask::Preview { of: of.clone(), preview: preview("https://golpe.example") });
    assert_eq!(trouble(&ana), Trouble::NotAllowed);
    ana.ask(Ask::Preview { of: of.clone(), preview: preview(link) });
    let shown = |it: &State| it.pages[&1].all.last().and_then(|said| said.preview.clone());
    until(&ana, "ver a prévia", |it| shown(it) == Some(preview(link)));

    let port = server.address.port();
    drop(server);
    until(&ana, "cair", |it| it.phase == Phase::Lost);
    let store = rusqlite::Connection::open(place.0.join("servidor.db")).unwrap();
    store.execute("UPDATE messages SET text = 'vou sim' WHERE id = 1", []).unwrap();
    store.execute("UPDATE previews SET title = 'Outro gol'", []).unwrap();
    drop(store);
    let _server = start(&place.0, &Setup { port, ..setup }).unwrap();
    until(&ana, "voltar", |it| {
        it.phase == Phase::Open && it.pages.get(&1).is_some_and(|it| it.ready)
    });
    assert_eq!(ana.with(|it| texts(it, 1)), [format!("olha {link}")]);
    assert_eq!(ana.with(shown), None);
    ana.ask(Ask::Search { text: "vou".into() });
    until(&ana, "buscar", |it| it.found.as_ref().is_some_and(|(_, all)| all.is_empty()));
}

/// Quem não vê um canal não recebe nada dele, por caminho nenhum. E cada cargo só faz o que deixa.
#[test]
fn grades_decide_who_sees_and_who_does_what() {
    let place = Place::new("cargos");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let [ana, bia, leo] = [(1, "Ana"), (2, "Bia"), (3, "Leo")]
        .map(|(number, name)| enter(&server, number, name, None));
    until(&ana, "os três", |it| it.members.len() == 3 && it.voices.len() == 1);
    for one in [&bia, &leo] {
        until(one, "entrar", |it| it.phase == Phase::Open);
    }
    let is_refused = |client: &Client, ask: Ask, why| {
        client.ask(ask);
        assert_eq!(trouble(client), why);
    };
    // Só a administração mexe nos cargos.
    is_refused(&bia, Ask::NewGrade { name: "eu mando".into() }, Trouble::NotAllowed);
    is_refused(&bia, Ask::Grant { key: key(2).public(), grades: vec![1] }, Trouble::NotAllowed);
    for name in ["mesa", "moderação"] {
        ana.ask(Ask::NewGrade { name: name.into() });
    }
    until(&leo, "ver os cargos", |it| it.grades.len() == 2);
    until(&ana, "os cargos", |it| it.grades.len() == 2);
    let (table, keepers) = ana.with(|it| (it.grades[0].id, it.grades[1].id));
    ana.ask(Ask::Grant { key: key(2).public(), grades: vec![table, 999] });
    let grades = |it: &State, name: &str| {
        it.members.iter().find(|it| it.name == name).map(|it| it.grades.clone())
    };
    until(&leo, "Bia com cargo", |it| grades(it, "Bia") == Some(vec![table]));

    // Um canal de texto e um de voz só da mesa.
    ana.ask(Ask::NewChannel { name: "mesa".into() });
    until(&leo, "o canal", |it| it.channels.len() == 2);
    until(&ana, "o canal", |it| it.channels.len() == 2);
    let mut secret = ana.with(|it| it.channels[1].clone());
    secret.access = Some(Access::Only(vec![table]));
    ana.ask(Ask::ChangeChannel(secret.clone()));
    let only = Access::Only(vec![table]);
    let voice = ana.with(|it| it.voices[0].id);
    ana.ask(Ask::ChangeVoice { id: voice, name: "mesa".into(), access: only.clone() });
    until(&leo, "sumirem para o Leo", |it| it.channels.len() == 1 && it.voices.is_empty());
    until(&bia, "ficarem para a Bia", |it| {
        it.channels.len() == 2 && it.voices.first().is_some_and(|it| it.allowed.len() == 2)
    });
    // Um programa de antes dos cargos muda o prazo, e não abre o canal sem querer.
    ana.ask(Ask::ChangeChannel(Channel { access: None, keep_days: Some(30), ..secret.clone() }));
    until(&bia, "o prazo", |it| it.channels[1].keep_days == Some(30));
    assert!(leo.with(|it| it.channels.len() == 1));

    let id = secret.id;
    let known = setup.key().unwrap().public();
    let address = address(&server);
    let file = place.0.join("mapa.bin");
    std::fs::write(&file, vec![5; 40_000]).unwrap();
    let map = upload((&address, &key(2), known), &file, "mapa.bin".into(), |_| true).unwrap();
    bia.ask(Ask::History { channel: id, before: None });
    until(&bia, "abrir", |it| it.pages.get(&id).is_some_and(|it| it.ready));
    let post = write(&bia, 2, id, "a senha é abacaxi", vec![map.clone()]);
    bia.ask(Ask::Say { ticket: 1, post });
    until(&bia, "chegar", |it| texts(it, id).len() == 1);
    let said = bia.with(|it| it.pages[&id].all[0].id);
    // O Leo sabe até os números, e mesmo assim não consegue nada.
    is_refused(&leo, Ask::History { channel: id, before: None }, Trouble::Gone);
    let post = write(&leo, 3, id, "oi", Vec::new());
    is_refused(&leo, Ask::Say { ticket: 1, post }, Trouble::Gone);
    is_refused(&leo, Ask::Delete { id: said }, Trouble::Gone);
    let ticket = Ticket::random().unwrap().to_string();
    is_refused(
        &leo,
        Ask::Voice { channel: Some(voice), ticket, doing: Doing::default() },
        Trouble::Gone,
    );
    leo.ask(Ask::Search { text: "abacaxi".into() });
    until(&leo, "buscar", |it| it.found.as_ref().is_some_and(|(text, _)| text == "abacaxi"));
    assert!(leo.with(|it| it.found.as_ref().unwrap().1.is_empty() && it.pages.is_empty()));
    let get = |number| fetch((&address, &key(number), known), &map.sha256, 100_000);
    assert!(get(3).is_err() && get(2).is_ok() && get(1).is_ok());
    bia.ask(Ask::Search { text: "abacaxi".into() });
    until(&bia, "achar", |it| it.found.as_ref().is_some_and(|(_, all)| all.len() == 1));

    // Perdeu o cargo: sai da voz na hora, e a senha muda.
    let ticket = Ticket::random().unwrap().to_string();
    bia.ask(Ask::Voice { channel: Some(voice), ticket, doing: Doing::default() });
    until(&ana, "Bia na voz", |it| it.voices[0].people.len() == 1);
    let old = ana.with(|it| it.voices[0].secret.clone());
    ana.ask(Ask::Grant { key: key(2).public(), grades: vec![keepers] });
    until(&bia, "perder o canal", |it| it.voices.is_empty() && it.channels.len() == 1);
    assert!(bia.with(|it| !it.pages.contains_key(&id)));
    until(&ana, "Bia fora", |it| it.voices[0].people.is_empty() && it.voices[0].secret != old);

    // Sem permissão nenhuma, o cargo é só um nome. Com ela, faz o que deixa e nada mais.
    say(&leo, 3, 7, "bobagem");
    ana.ask(Ask::History { channel: 1, before: None });
    until(&ana, "ler", |it| texts(it, 1).len() == 1);
    let silly = ana.with(|it| it.pages[&1].all[0].id);
    is_refused(&bia, Ask::Delete { id: silly }, Trouble::NotAllowed);
    let grade = ana.with(|it| it.grades[1].clone());
    let powers = vec![Power::People, Power::Messages, Power::People];
    ana.ask(Ask::ChangeGrade(Grade { powers, name: "guarda".into(), ..grade }));
    until(&bia, "poder", |it| {
        let me = Some(key(2).public());
        it.can(me, Power::Messages) && it.can(me, Power::People) && !it.can(me, Power::Channels)
    });
    assert_eq!(bia.with(|it| it.grades[1].powers.len()), 2);
    bia.ask(Ask::Delete { id: silly });
    until(&ana, "apagar", |it| texts(it, 1).is_empty());
    is_refused(&bia, Ask::NewChannel { name: "meu".into() }, Trouble::NotAllowed);
    is_refused(&bia, Ask::Ban { key: key(1).public(), on: true }, Trouble::NotAllowed);
    let ban = |on| Ask::Ban { key: key(3).public(), on };
    bia.ask(ban(true));
    until(&leo, "ser bloqueado", |it| it.phase == Phase::Refused(Refusal::Banned));
    until(&bia, "ver o bloqueado", |it| it.banned.len() == 1 && it.members.len() == 2);
    // Desbloquear não põe para dentro: ele entra como quem chega. E só vale para bloqueado.
    bia.ask(ban(false));
    until(&bia, "desbloquear", |it| it.banned.is_empty());
    is_refused(&bia, ban(false), Trouble::Gone);
    let leo = enter(&server, 3, "Leo", None);
    until(&leo, "voltar", |it| it.phase == Phase::Open);
    // Quem tem permissão não é bloqueado por outro igual, só pela administração.
    ana.ask(Ask::Grant { key: key(3).public(), grades: vec![keepers] });
    until(&leo, "ter o cargo", |it| it.can(Some(key(3).public()), Power::People));
    is_refused(&leo, Ask::Ban { key: key(2).public(), on: true }, Trouble::NotAllowed);

    // Apagado o cargo, o canal que era dele não se abre: fica para a administração.
    ana.ask(Ask::DropGrade { id: table });
    until(&bia, "o cargo sumir", |it| it.grades.len() == 1);
    assert!(bia.with(|it| it.channels.len() == 1 && it.voices.is_empty()));
    assert!(ana.with(|it| it.channels.len() == 2 && it.voices.len() == 1));
    // Na administração, vê tudo.
    ana.ask(Ask::SetRole { key: key(2).public(), role: Role::Admin });
    until(&bia, "ver tudo", |it| it.channels.len() == 2 && it.voices.len() == 1);
    ana.ask(Ask::SetRole { key: key(2).public(), role: Role::Member });
    until(&bia, "deixar de ver", |it| it.channels.len() == 1 && it.voices.is_empty());
}

#[test]
fn faces_go_to_everyone_and_leave_with_their_owner() {
    let place = Place::new("fotos");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let (ana, bia) = (enter(&server, 1, "Ana", None), enter(&server, 2, "Bia", None));
    until(&ana, "ver a Bia", |it| it.members.len() == 2);
    let (address, known) = (address(&server), setup.key().unwrap().public());
    let send = |number, data: &[u8]| upload_bytes((&address, &key(number), known), data).unwrap();
    let (still, motion) = (vec![1; 9_000], vec![2; Face::MOST_MOTION as usize]);
    let face = Face { still: send(2, &still), motion: Some(send(2, &motion)) };
    // Grande demais para uma foto, ou que nunca chegou.
    bia.ask(Ask::Face(Some(Face { still: send(2, &motion), motion: None })));
    assert_eq!(trouble(&bia), Trouble::TooBig);
    bia.ask(Ask::Face(Some(Face { still: "0".repeat(64), motion: None })));
    assert_eq!(trouble(&bia), Trouble::Gone);
    bia.ask(Ask::Face(Some(face.clone())));
    let of_bia = |it: &State| it.members.iter().find(|it| it.name == "Bia")?.face.clone();
    until(&ana, "ver a foto", |it| of_bia(it) == Some(face.clone()));
    let me = key(1);
    let get = |hash: &str, most| fetch((&address, &me, known), hash, most);
    assert_eq!(get(&face.still, Face::MOST_STILL).unwrap(), still);
    assert_eq!(get(face.motion.as_ref().unwrap(), Face::MOST_MOTION).unwrap(), motion);
    assert!(get(face.motion.as_ref().unwrap(), 1000).is_err());
    // A imagem larga do perfil é outra coisa: fica quando a foto sai.
    bia.ask(Ask::Banner(Some(face.clone())));
    let banner_of = |it: &State| it.members.iter().find(|it| it.name == "Bia")?.banner.clone();
    until(&ana, "ver o banner", |it| banner_of(it) == Some(face.clone()));
    bia.ask(Ask::Face(None));
    until(&ana, "a foto sair", |it| of_bia(it).is_none());
    assert_eq!(ana.with(|it| banner_of(it)), Some(face.clone()));
    assert_eq!(get(&face.still, Face::MOST_STILL).unwrap(), still);
    bia.ask(Ask::Banner(None));
    until(&ana, "o banner sair", |it| banner_of(it).is_none());
    // O efeito em volta da foto, do mesmo jeito.
    bia.ask(Ask::Effect(Some(face.clone())));
    let effect_of = |it: &State| it.members.iter().find(|it| it.name == "Bia")?.effect.clone();
    until(&ana, "ver o efeito", |it| effect_of(it) == Some(face.clone()));
    assert_eq!(get(face.motion.as_ref().unwrap(), Face::MOST_MOTION).unwrap(), motion);
    bia.ask(Ask::Effect(None));
    until(&ana, "o efeito sair", |it| effect_of(it).is_none());

    // A imagem do servidor: só a dona troca, e todos veem, também quem chega depois.
    bia.ask(Ask::Image(Some(face.clone())));
    assert_eq!(trouble(&bia), Trouble::NotAllowed);
    ana.ask(Ask::Image(Some(face.clone())));
    until(&bia, "ver a imagem", |it| it.image == Some(face.clone()));
    let leo = enter(&server, 3, "Leo", None);
    until(&leo, "ver a imagem", |it| it.image == Some(face.clone()));
    let me = key(3);
    assert_eq!(fetch((&address, &me, known), &face.still, Face::MOST_STILL).unwrap(), still);
    ana.ask(Ask::Image(None));
    until(&leo, "a imagem sair", |it| it.image.is_none());
}

/// Contra um servidor já ligado, como o do Docker: `NEKO_SERVIDOR=127.0.0.1:47800`, com a pessoa
/// de teste como dona, por `NEKO_CODIGO`.
#[test]
#[ignore = "precisa de um servidor ligado"]
fn a_running_server_answers() {
    let address: Address = std::env::var("NEKO_SERVIDOR").unwrap().parse().unwrap();
    let ana = Client::open(address, key(1), "Ana".into(), None, std::env::var("NEKO_CODIGO").ok());
    until(&ana, "entrar", |it| it.phase == Phase::Open && it.role == Role::Owner);
    ana.ask(Ask::History { channel: 1, before: None });
    until(&ana, "abrir", |it| it.pages.get(&1).is_some_and(|it| it.ready));
    let before = ana.with(|it| texts(it, 1).len());
    println!("mensagens de antes: {before}");
    // O repasse da voz, pela porta em UDP.
    until(&ana, "ver o canal de voz", |it| !it.voices.is_empty());
    let (channel, ticket) = (ana.with(|it| it.voices[0].id), Ticket::random().unwrap());
    ana.ask(Ask::Voice {
        channel: Some(channel),
        ticket: ticket.to_string(),
        doing: Doing::default(),
    });
    until(&ana, "entrar na voz", |it| it.voices[0].people.len() == 1);
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    socket.send_to(&ticket.hello(), std::env::var("NEKO_SERVIDOR").unwrap()).unwrap();
    assert_eq!(socket.recv(&mut [0; 9]).unwrap(), 1, "a porta UDP responde");
    say(&ana, 1, 1, "olá do teste");
    until(&ana, "chegar", |it| texts(it, 1).len() == before + 1);
}

fn seconds() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

/// Entra de um computador que só ele tem.
fn enter_from(server: &Server, number: u8, name: &str, device: &str) -> Client {
    Client::open(address(server), key(number).on_device(device), name.into(), None, None)
}

/// Sem conta nenhuma: a chave é a pessoa, e o código prova que é ela em um computador novo.
#[test]
fn a_copied_key_is_not_enough_with_the_second_check() {
    let place = Place::new("verificacao");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let ana = enter_from(&server, 1, "Ana", "pc da ana");
    until(&ana, "entrar", |it| it.phase == Phase::Open && it.rules.is_some());
    let guard = Guard::random().unwrap();
    let turn_on = |code: String| Ask::Guard { secret: guard.to_string(), code };
    ana.ask(turn_on("000000".into()));
    assert_eq!(trouble(&ana), Trouble::WrongCode);
    // Exigir dos outros antes de ter a própria trancaria a dona do lado de fora.
    ana.ask(Ask::Strict(true));
    assert_eq!(trouble(&ana), Trouble::NeedsGuard);
    ana.ask(turn_on(guard.code(seconds())));
    until(&ana, "ligar", |it| it.spare.len() == 8 && it.rules.unwrap().guarded);
    let spare = ana.with(|it| it.spare.clone());

    // No mesmo computador, nada é pedido. Em outro, com a mesma chave, nem baixar arquivo dá.
    drop(ana);
    let ana = enter_from(&server, 1, "Ana", "pc da ana");
    until(&ana, "voltar sem código", |it| it.phase == Phase::Open);
    let thief = enter_from(&server, 1, "Ana", "outro pc");
    until(&thief, "ser barrado", |it| it.phase == Phase::Guarded && it.channels.is_empty());
    let (at, copied) = (address(&server), key(1).on_device("outro pc"));
    let place_of = (&at, &copied, ana.with(|it| it.key.unwrap()));
    assert!(upload_bytes(place_of, b"oi").is_err());
    let old = enter(&server, 1, "Ana", None);
    until(&old, "sem se identificar", |it| it.phase == Phase::Guarded);
    // Pedir outra coisa antes do código não adianta.
    thief.ask(Ask::NewChannel { name: "invadido".into() });
    for _ in 0..5 {
        thief.ask(Ask::Code("123456".into()));
        assert_eq!(trouble(&thief), Trouble::WrongCode);
    }
    // Depois de cinco erros, nem o certo vale, por um tempo.
    thief.ask(Ask::Code(spare[0].clone()));
    assert_eq!(trouble(&thief), Trouble::TooFast);
    assert_eq!(ana.with(|it| it.channels.len()), 1);
    drop((ana, thief, old, server));

    // Uma senha de reserva abre o computador novo, uma vez só.
    let server = start(&place.0, &setup).unwrap();
    let ana = enter_from(&server, 1, "Ana", "notebook");
    until(&ana, "pedir", |it| it.phase == Phase::Guarded);
    ana.ask(Ask::Code(spare[0].to_lowercase()));
    until(&ana, "entrar", |it| it.phase == Phase::Open && it.rules.is_some());
    let other = enter_from(&server, 1, "Ana", "terceiro");
    until(&other, "pedir", |it| it.phase == Phase::Guarded);
    other.ask(Ask::Code(spare[0].clone()));
    assert_eq!(trouble(&other), Trouble::WrongCode);

    // Exigida, quem administra só manda com ela ligada. Quem não manda em nada não percebe.
    let leo = enter_from(&server, 2, "Leo", "pc do leo");
    until(&leo, "Leo", |it| it.phase == Phase::Open);
    ana.ask(Ask::SetRole { key: key(2).public(), role: Role::Admin });
    ana.ask(Ask::Strict(true));
    until(&leo, "exigir", |it| it.role == Role::Admin && it.rules.is_some_and(|it| it.strict));
    leo.ask(Ask::NewChannel { name: "jogos".into() });
    assert_eq!(trouble(&leo), Trouble::NeedsGuard);
    say(&leo, 2, 1, "conversar pode");
    until(&ana, "ver Leo sem ela", |it| {
        it.members.iter().any(|it| it.name == "Leo" && !it.guarded)
    });
    let his = Guard::random().unwrap();
    leo.ask(Ask::Guard { secret: his.to_string(), code: his.code(seconds()) });
    until(&leo, "Leo ligar", |it| it.rules.is_some_and(|it| it.guarded));
    leo.ask(Ask::NewChannel { name: "jogos".into() });
    until(&leo, "criar", |it| it.channels.len() == 2);
    // Perdeu o celular: quem está acima desliga por ele. O contrário, não.
    leo.ask(Ask::Unguard { key: key(1).public(), code: String::new() });
    assert_eq!(trouble(&leo), Trouble::NotAllowed);
    ana.ask(Ask::Unguard { key: key(2).public(), code: String::new() });
    until(&leo, "desligar", |it| it.rules.is_some_and(|it| !it.guarded));
}

/// Tudo o que a administração faz fica anotado, com quem fez e o nome que tinha, e só ela lê.
#[test]
fn what_the_staff_does_is_written_down() {
    let place = Place::new("registro");
    let setup = Setup { owner: Some(key(1).public()), ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let ana = enter(&server, 1, "Ana", None);
    until(&ana, "entrar", |it| it.phase == Phase::Open);
    let leo = enter(&server, 2, "Leo", None);
    until(&ana, "Leo bater", |it| it.waiting.len() == 1);
    ana.ask(Ask::Admit { key: key(2).public(), yes: true });
    until(&leo, "Leo entrar", |it| it.phase == Phase::Open);
    let channel = ana.with(|it| it.channels[0].clone());
    say(&leo, 2, 1, "apaga isto");
    leo.ask(Ask::History { channel: channel.id, before: None });
    until(&leo, "mandar", |it| it.pages.values().any(|page| page.all.len() == 1));
    let id = leo.with(|it| it.pages[&channel.id].all[0].id);
    ana.ask(Ask::Delete { id });
    ana.ask(Ask::NewChannel { name: "jogos".into() });
    ana.ask(Ask::ChangeChannel(Channel { name: "papo".into(), slow: Some(30), ..channel }));
    ana.ask(Ask::Hush { key: key(2).public(), voice: None, on: true });
    ana.ask(Ask::Ban { key: key(2).public(), on: true });
    ana.ask(Ask::Log { before: None });
    until(&ana, "ler", |it| it.log.as_ref().is_some_and(|(all, _)| all.len() == 7));
    let (all, more) = ana.with(|it| it.log.clone().unwrap());
    let who = nekoyobu_hub::Named { key: key(2).public(), name: "Leo".into() };
    let place_name = || "# papo".to_owned();
    let told: Vec<_> = all.iter().rev().map(|it| it.deed.clone()).collect();
    let wanted = [
        Deed::Admitted { who: who.clone() },
        Deed::Deleted { who: who.clone(), place: "# geral".into() },
        Deed::ChannelNew { place: "# jogos".into() },
        Deed::ChannelRenamed { from: "# geral".into(), to: place_name() },
        Deed::Slowed { place: place_name(), seconds: 30 },
        Deed::Hushed { who: who.clone(), place: None, on: true },
        Deed::Banned { who },
    ];
    assert_eq!(told, wanted);
    assert!(!more && all.iter().all(|it| it.by.name == "Ana" && it.at.abs_diff(now()) < 60_000));
    assert!(!format!("{all:?}").contains("apaga isto"), "o que foi apagado não fica no registro");

    let duda = enter(&server, 3, "Duda", None);
    until(&ana, "Duda bater", |it| it.waiting.len() == 1);
    ana.ask(Ask::Admit { key: key(3).public(), yes: true });
    until(&duda, "Duda entrar", |it| it.phase == Phase::Open);
    duda.ask(Ask::Log { before: None });
    assert_eq!(trouble(&duda), Trouble::NotAllowed);
}

/// No modo lento, cada um espera a própria vez. Quem cuida das mensagens não espera.
#[test]
fn a_slow_channel_makes_people_wait() {
    let place = Place::new("lento");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let ana = enter(&server, 1, "Ana", None);
    until(&ana, "Ana", |it| it.phase == Phase::Open);
    let leo = enter(&server, 2, "Leo", None);
    until(&leo, "Leo", |it| it.phase == Phase::Open);
    let channel = ana.with(|it| it.channels[0].clone());
    assert_eq!(channel.slow, Some(0));
    ana.ask(Ask::ChangeChannel(Channel { slow: Some(2), ..channel.clone() }));
    until(&leo, "ficar lento", |it| it.channels[0].slow == Some(2));
    // Um programa de antes muda o nome sem saber do modo lento: ele continua.
    let renamed = Channel { name: "papo".into(), slow: None, ..channel.clone() };
    ana.ask(Ask::ChangeChannel(renamed));
    until(&leo, "mudar o nome", |it| {
        it.channels[0].name == "papo" && it.channels[0].slow == Some(2)
    });
    leo.ask(Ask::History { channel: channel.id, before: None });
    say(&leo, 2, 1, "um");
    say(&leo, 2, 2, "dois");
    assert!(matches!(trouble(&leo), Trouble::Slow(1..=2)));
    for ticket in 1..4 {
        say(&ana, 1, ticket, &format!("Ana {ticket}"));
    }
    let count = |it: &State| it.pages.get(&channel.id).map_or(0, |page| page.all.len());
    until(&leo, "ouvir Ana", |it| count(it) == 4);
    thread::sleep(Duration::from_millis(2100));
    say(&leo, 2, 3, "agora sim");
    until(&leo, "passar", |it| count(it) == 5 && it.unsent.is_empty());
}

/// O perfil de uma conta em dois computadores: o servidor o leva fechado, e só troca pelo mais novo.
#[test]
fn a_likeness_reaches_the_other_computers_of_an_account() {
    let place = Place::new("perfil");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let new = |at, sealed: &str| Likeness { at, sealed: sealed.into() };
    let desk = enter(&server, 1, "Ana", None);
    let leo = enter(&server, 2, "Leo", None);
    until(&desk, "abrir", |it| it.phase == Phase::Open && it.keeps && it.members.len() == 2);
    assert!(desk.with(|it| it.kept.is_none() && !it.is_behind));
    desk.keep(new(50, "aa"));
    desk.set_name("Ana Maria");
    desk.set_mood(Mood::Invisible);
    let ana = |it: &State| it.members.iter().find(|it| it.key == key(1).public()).cloned();
    until(&leo, "sumir, com o nome novo", |it| {
        ana(it).is_some_and(|it| it.name == "Ana Maria" && !it.online)
    });

    // Outro computador chega com o que sabia: nada disso aparece para ninguém.
    let old = key(1).in_mood(Mood::Online).with_phrase("frase velha").looking(20);
    let laptop = Client::open(address(&server), old, "Ana".into(), None, None);
    until(&laptop, "abrir", |it| it.phase == Phase::Open && it.is_behind);
    assert_eq!(laptop.with(|it| it.kept.clone()), Some(new(50, "aa")));
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(400) {
        let seen = leo.with(ana).unwrap();
        assert!(!seen.online && seen.name == "Ana Maria" && seen.phrase.is_empty());
        thread::sleep(Duration::from_millis(5));
    }
    laptop.set_name("Ana Maria");
    laptop.set_mood(Mood::Busy);
    laptop.set_phrase("frase nova");
    laptop.catch_up(50);
    until(&leo, "aparecer de novo", |it| {
        ana(it).is_some_and(|it| it.mood == Mood::Busy && it.phrase == "frase nova")
    });

    // O que muda em um chega ao outro, e a mais ninguém. O antigo e o enorme não entram.
    laptop.keep(new(60, "bb"));
    until(&desk, "chegar", |it| it.kept.as_ref().is_some_and(|it| it.at == 60));
    desk.ask(Ask::Keep(new(55, "cc")));
    desk.ask(Ask::Keep(new(70, &"d".repeat(Likeness::MOST + 1))));
    assert_eq!(trouble(&desk), Trouble::TooBig);
    assert!(leo.with(|it| it.keeps && it.kept.is_none()));
    drop((desk, laptop));
    let again = Client::open(address(&server), key(1).looking(60), "Ana Maria".into(), None, None);
    until(&again, "voltar", |it| it.phase == Phase::Open);
    assert_eq!(again.with(|it| (it.kept.clone(), it.is_behind)), (Some(new(60, "bb")), false));

    // Quem sai não deixa nada disso para trás.
    leo.keep(new(10, "ee"));
    leo.ask(Ask::Leave { erase: false });
    until(&again, "Leo sair", |it| it.members.len() == 1);
    drop(leo);
    let leo = enter(&server, 2, "Leo", None);
    until(&leo, "Leo voltar", |it| it.phase == Phase::Open && it.keeps);
    assert!(leo.with(|it| it.kept.is_none()));
}

/// Um PIN no canal: sem ele, só se sabe que o canal existe. A administração não precisa dele.
#[test]
fn a_pin_keeps_a_channel_closed() {
    let place = Place::new("pin");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let ana = enter(&server, 1, "Ana", None);
    let leo = enter(&server, 2, "Leo", None);
    for client in [&ana, &leo] {
        until(client, "abrir", |it| it.phase == Phase::Open && it.voices.len() == 1);
    }
    ana.ask(Ask::NewChannel { name: "cofre".into() });
    for client in [&ana, &leo] {
        until(client, "o canal", |it| it.channels.len() == 2);
    }
    let id = ana.with(|it| it.channels[1].id);
    let post = write(&ana, 1, id, "segredo", Vec::new());
    ana.ask(Ask::Say { ticket: 1, post });
    until(&leo, "a mensagem", |it| it.channels[1].last > 0);
    let (text, voice) = (Sign::Text(id), Sign::Voice(leo.with(|it| it.voices[0].id)));
    leo.ask(Ask::Lock { of: text, pin: Some("1234".into()) });
    assert_eq!(trouble(&leo), Trouble::NotAllowed);
    ana.ask(Ask::Lock { of: text, pin: Some("123".into()) });
    assert_eq!(trouble(&ana), Trouble::NotAllowed);
    for of in [text, voice] {
        ana.ask(Ask::Lock { of, pin: Some("1234".into()) });
    }
    until(&leo, "fechar", |it| {
        let voice = &it.voices[0];
        it.channels[1].locked == Some(true)
            && it.channels[1].last == 0
            && voice.locked == Some(true)
            && voice.secret.is_empty()
            && voice.pass.is_empty()
            && voice.talk.is_none()
    });
    until(&ana, "para a dona, não", |it| {
        it.channels[1].locked == Some(false) && !it.voices[0].secret.is_empty()
    });
    // Nada de dentro sai, nem pela busca.
    leo.ask(Ask::History { channel: id, before: None });
    assert_eq!(trouble(&leo), Trouble::Gone);
    leo.ask(Ask::Search { text: "segredo".into() });
    until(&leo, "a busca", |it| it.found.is_some());
    assert!(leo.with(|it| it.found.as_ref().unwrap().1.is_empty()));
    let ticket = Ticket::random().unwrap().to_string();
    let Sign::Voice(room) = voice else { unreachable!() };
    leo.ask(Ask::Voice { channel: Some(room), ticket, doing: Doing::default() });
    assert_eq!(trouble(&leo), Trouble::Gone);

    leo.ask(Ask::Unlock { of: text, pin: "9999".into() });
    assert_eq!(trouble(&leo), Trouble::WrongPin);
    for of in [text, voice] {
        leo.ask(Ask::Unlock { of, pin: "1234".into() });
    }
    until(&leo, "abrir com o PIN", |it| {
        it.channels[1].locked == Some(false) && !it.voices[0].secret.is_empty()
    });
    leo.ask(Ask::History { channel: id, before: None });
    until(&leo, "ler", |it| texts(it, id) == ["segredo"]);
    // Continua aberto ao voltar. Um PIN novo fecha de novo.
    drop(leo);
    let leo = enter(&server, 2, "Leo", None);
    until(&leo, "voltar", |it| it.channels.len() == 2 && it.channels[1].locked == Some(false));
    ana.ask(Ask::Lock { of: text, pin: Some("abcd".into()) });
    until(&leo, "o PIN novo", |it| it.channels[1].locked == Some(true));
    for _ in 0..5 {
        leo.ask(Ask::Unlock { of: text, pin: "1234".into() });
        assert_eq!(trouble(&leo), Trouble::WrongPin);
    }
    leo.ask(Ask::Unlock { of: text, pin: "abcd".into() });
    assert_eq!(trouble(&leo), Trouble::TooFast, "tentar todos não funciona");
    ana.ask(Ask::Lock { of: text, pin: None });
    until(&leo, "sem PIN", |it| it.channels[1].locked.is_none() && it.channels[1].last > 0);

    // Um programa que não entende o PIN nem vê o canal.
    let mut old = connect(&address(&server), &key(5), None).unwrap();
    old.send(&Hello {
        version: VERSION,
        name: "Eva".into(),
        purpose: Purpose::Talk { code: None },
        voice: true,
        moves: true,
        level: 3,
        mood: Mood::default(),
        phrase: String::new(),
        badge: None,
        look: 0,
        session: String::new(),
        device: String::new(),
    })
    .unwrap();
    let voices = loop {
        if let Packet::Message(Tell::Voices { all, .. }) =
            old.wait::<Tell>(Duration::from_secs(10)).unwrap()
        {
            break all;
        }
    };
    assert!(voices.is_empty());
}

/// Um canal só de alguns: toda a administração precisa concordar antes, e quem fica de fora sabe que
/// ele existe, mas não lê nada.
#[test]
fn a_channel_for_some_needs_every_admin_to_agree() {
    let place = Place::new("alguns");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let all = [(1, "Ana"), (2, "Leo"), (3, "Bia"), (4, "Duda")];
    let [ana, leo, bia, duda] = all.map(|(number, name)| enter(&server, number, name, None));
    for client in [&ana, &leo, &bia, &duda] {
        until(client, "abrir", |it| it.phase == Phase::Open && it.members.len() == 4);
    }
    for number in [2, 3] {
        ana.ask(Ask::SetRole { key: key(number).public(), role: Role::Admin });
    }
    ana.ask(Ask::NewChannel { name: "festa".into() });
    for client in [&ana, &leo, &bia, &duda] {
        until(client, "o canal", |it| it.channels.len() == 2);
    }
    until(&bia, "ser da administração", |it| it.role == Role::Admin);
    let id = ana.with(|it| it.channels[1].id);
    let of = Sign::Text(id);
    let some = |numbers: &[u8]| numbers.iter().map(|it| key(*it).public()).collect::<Vec<_>>();
    duda.ask(Ask::Circle { of, people: some(&[4]) });
    assert_eq!(trouble(&duda), Trouble::NotAllowed);

    // Leo quer um canal dele com Duda. Nada muda até as duas concordarem.
    let ask = || leo.ask(Ask::Circle { of, people: some(&[2, 4]) });
    ask();
    until(&bia, "o pedido", |it| it.circles.proposals.len() == 1);
    let wish = bia.with(|it| it.circles.proposals[0].clone());
    assert_eq!((wish.by.name.as_str(), wish.people.len(), wish.waiting.len()), ("Leo", 2, 2));
    bia.ask(Ask::Agree { id: wish.id, yes: false });
    until(&leo, "a recusa", |it| it.circles.proposals.is_empty());
    assert!(ana.with(|it| it.channels.len() == 2 && it.channels[1].circle.is_none()));
    ask();
    until(&bia, "de novo", |it| it.circles.proposals.iter().any(|it| it.id != wish.id));
    let again = bia.with(|it| it.circles.proposals[0].id);
    ana.ask(Ask::Agree { id: wish.id, yes: true });
    assert_eq!(trouble(&ana), Trouble::Gone, "o aval era para o outro pedido");
    bia.ask(Ask::Agree { id: again, yes: true });
    until(&ana, "faltar só ela", |it| {
        it.circles.proposals.first().is_some_and(|it| it.waiting.len() == 1)
    });
    assert!(bia.with(|it| it.channels.len() == 2), "ainda vê");
    ana.ask(Ask::Agree { id: again, yes: true });
    for client in [&ana, &bia] {
        until(client, "deixar de ver", |it| {
            it.channels.len() == 1 && it.circles.apart.len() == 1 && it.circles.proposals.is_empty()
        });
    }
    let apart = ana.with(|it| it.circles.apart[0].clone());
    assert_eq!((apart.of, apart.place.as_str(), apart.people.len()), (of, "# festa", 2));
    for client in [&leo, &duda] {
        until(client, "continuar vendo", |it| {
            it.channels.len() == 2 && it.channels[1].circle.as_ref().is_some_and(|it| it.len() == 2)
        });
    }
    let post = write(&duda, 4, id, "só nós", Vec::new());
    duda.ask(Ask::Say { ticket: 1, post });
    leo.ask(Ask::History { channel: id, before: None });
    until(&leo, "ler", |it| texts(it, id) == ["só nós"]);
    ana.ask(Ask::History { channel: id, before: None });
    assert_eq!(trouble(&ana), Trouble::Gone);
    ana.ask(Ask::Circle { of, people: Vec::new() });
    assert_eq!(trouble(&ana), Trouble::Gone, "quem está fora não abre");

    // Pôr alguém não tira nada de ninguém. Tirar Bia, agora dentro, precisa do aval dela.
    leo.ask(Ask::Circle { of, people: some(&[2, 3, 4]) });
    until(&bia, "voltar a ver", |it| it.channels.len() == 2 && it.circles.apart.is_empty());
    leo.ask(Ask::Circle { of, people: some(&[2, 4]) });
    until(&bia, "o novo pedido", |it| it.circles.proposals.len() == 1);
    let waiting = bia.with(|it| it.circles.proposals[0].waiting.clone());
    assert!(waiting.len() == 1 && waiting[0].key == key(3).public());
    leo.ask(Ask::Circle { of, people: Vec::new() });
    until(&bia, "Leo desistir", |it| it.circles.proposals.is_empty());
    assert!(bia.with(|it| it.channels.len() == 2));

    // Quem sai do servidor e volta não entra sozinho. E quem está fora pode apagar, sem ler.
    duda.ask(Ask::Leave { erase: false });
    until(&leo, "Duda sair", |it| it.channels[1].circle.as_ref().is_some_and(|it| it.len() == 2));
    drop(duda);
    let duda = enter(&server, 4, "Duda", None);
    until(&duda, "Duda voltar", |it| it.phase == Phase::Open && it.members.len() == 4);
    assert!(duda.with(|it| it.channels.len() == 1 && it.circles.apart.is_empty()));
    ana.ask(Ask::DropChannel { id });
    until(&leo, "apagar", |it| it.channels.len() == 1);
    until(&ana, "a lista", |it| it.circles.apart.is_empty());
}

/// A administração cria um bot. Ele entra com a chave dele, com o cargo que lhe deram, e fala.
#[test]
fn a_bot_is_made_by_who_runs_the_group() {
    let place = Place::new("bot");
    let setup = Setup { owner: Some(key(1).public()), ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let ana = enter(&server, 1, "Ana", None);
    until(&ana, "abrir", |it| it.is_newest);
    ana.ask(Ask::NewGrade { name: "Moderação".into() });
    until(&ana, "o cargo", |it| it.grades.len() == 1);
    let grade = ana.with(|it| it.grades[0].clone());
    ana.ask(Ask::ChangeGrade(Grade { powers: vec![Power::Messages], ..grade.clone() }));
    let bot = BotKey { address: "x".into(), server: ana.with(|it| it.key).unwrap(), seed: [9; 32] };
    let theirs = bot.key().unwrap().public();
    let made = Ask::NewBot { key: theirs, name: "Vigia".into(), grades: vec![grade.id, 99] };
    ana.ask(made.clone());
    until(&ana, "o bot", |it| {
        it.members.iter().any(|it| it.made && it.bot && it.grades == [grade.id] && !it.online)
    });
    // Uma vez só, e nenhum pode mandar no servidor.
    ana.ask(made);
    assert_eq!(trouble(&ana), Trouble::NotAllowed);
    ana.ask(Ask::SetRole { key: theirs, role: Role::Admin });
    assert_eq!(trouble(&ana), Trouble::NotAllowed);
    // Entra sem ninguém aceitar, e não conta como uma pessoa.
    let robot =
        Client::open(address(&server), bot.key().unwrap(), "x".into(), Some(bot.server), None);
    until(&robot, "entrar", |it| it.phase == Phase::Open && it.can(Some(theirs), Power::Messages));
    until(&ana, "vê-lo", |it| {
        it.members.iter().any(|it| it.made && it.online) && it.online() == 1
    });
    assert!(ana.with(|it| it.members.iter().any(|it| it.made && it.name == "Vigia")));
    say(&ana, 1, 1, "spam");
    ana.ask(Ask::History { channel: 1, before: None });
    until(&ana, "a mensagem", |it| texts(it, 1) == ["spam"]);
    let id = ana.with(|it| it.pages[&1].all[0].id);
    robot.ask(Ask::Delete { id });
    until(&ana, "apagar", |it| texts(it, 1).is_empty());
    // Marcar uma pessoa como bot já não se faz, e um bot não cria outro.
    let leo = enter(&server, 2, "Leo", None);
    until(&ana, "Leo", |it| it.waiting.len() == 1);
    ana.ask(Ask::Admit { key: key(2).public(), yes: true });
    until(&leo, "entrar", |it| it.phase == Phase::Open);
    ana.ask(Ask::Bot { key: key(2).public(), on: true });
    assert_eq!(trouble(&ana), Trouble::NotAllowed);
    robot.ask(Ask::NewBot { key: key(8).public(), name: "Outro".into(), grades: Vec::new() });
    assert_eq!(trouble(&robot), Trouble::NotAllowed);
    // Apagado, a chave dele não abre mais nada.
    ana.ask(Ask::DropBot { key: theirs });
    until(&robot, "sair", |it| it.phase.is_over());
    until(&ana, "a lista", |it| it.members.len() == 2);
}

/// Só um bot põe música, quem entra no meio pega do ponto certo, e ela para com ele.
#[test]
fn a_bot_plays_for_everyone_in_a_voice_channel() {
    let place = Place::new("musica");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let ana = enter(&server, 1, "Ana", None);
    until(&ana, "abrir", |it| it.is_newest && !it.voices.is_empty());
    let voice = ana.with(|it| it.voices[0].id);
    let theirs = key(9).public();
    ana.ask(Ask::NewBot { key: theirs, name: "DJ".into(), grades: Vec::new() });
    until(&ana, "o bot", |it| it.members.iter().any(|member| member.made));
    let robot = enter(&server, 9, "x", None);
    until(&robot, "entrar", |it| it.is_newest);
    let known = robot.with(|it| it.key).unwrap();
    let to = address(&server);
    let sha256 = upload_bytes((&to, &key(9), known), b"uma musica").unwrap();
    let music = Music {
        voice,
        by: key(3).public(),
        title: "  Samba\n do \u{202e} bom ".into(),
        sha256: sha256.clone(),
        size: 10,
        lasts: 60_000,
        at: 5_000,
        live: false,
    };
    ana.ask(Ask::Play(music.clone()));
    assert_eq!(trouble(&ana), Trouble::NotAllowed);
    assert!(fetch((&to, &key(1), known), &sha256, 99).is_err(), "nada toca ainda");
    robot.ask(Ask::Play(music.clone()));
    until(&ana, "tocar", |it| it.music(voice).is_some());
    let (title, by) =
        ana.with(|it| it.music(voice).map(|(it, _)| (it.title.clone(), it.by))).unwrap();
    assert_eq!((title.as_str(), by), ("Samba do bom", theirs));
    assert_eq!(fetch((&to, &key(1), known), &sha256, 99).unwrap(), b"uma musica");
    thread::sleep(Duration::from_millis(300));
    let leo = enter(&server, 2, "Leo", None);
    until(&leo, "ouvir do meio", |it| it.music(voice).is_some_and(|(_, at)| at >= 5_300));
    let apart = |a: &Client, b: &Client| {
        let at = |it: &Client| it.with(|it| it.music(voice).unwrap().1);
        at(a).abs_diff(at(b))
    };
    assert!(apart(&ana, &leo) < 200);
    // Uma pessoa qualquer não a para. Quem cuida das pessoas, sim.
    leo.ask(Ask::Stop { voice });
    assert_eq!(trouble(&leo), Trouble::NotAllowed);
    ana.ask(Ask::Stop { voice });
    until(&leo, "parar", |it| it.musics.is_empty());
    robot.ask(Ask::Play(music));
    until(&leo, "de novo", |it| it.musics.len() == 1);
    drop(robot);
    until(&leo, "o bot sair", |it| it.musics.is_empty());
}

/// Ao vivo, os pedaços só chegam a quem está no canal, e só do bot que o anunciou.
#[test]
fn live_sound_reaches_only_who_is_in_the_channel() {
    let place = Place::new("ao-vivo");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let ana = enter(&server, 1, "Ana", None);
    until(&ana, "abrir", |it| it.is_newest && !it.voices.is_empty());
    let voice = ana.with(|it| it.voices[0].id);
    for (seed, name) in [(8, "Rádio"), (9, "Outro")] {
        ana.ask(Ask::NewBot { key: key(seed).public(), name: name.into(), grades: Vec::new() });
    }
    until(&ana, "os bots", |it| it.members.iter().filter(|it| it.made).count() == 2);
    let (radio, other) = (enter(&server, 8, "x", None), enter(&server, 9, "x", None));
    until(&radio, "entrar", |it| it.is_newest);
    until(&other, "entrar", |it| it.is_newest);
    let leo = enter(&server, 2, "Leo", None);
    until(&leo, "entrar", |it| it.is_newest && !it.voices.is_empty());
    leo.ask(Ask::Voice { channel: Some(voice), ticket: String::new(), doing: Doing::default() });
    until(&ana, "a voz", |it| it.voices[0].people.len() == 1);
    let piece = |of: u8| Ask::Sound { voice, piece: Piece(vec![vec![of; 160]; 50]).write() };
    radio.ask(piece(1));
    assert_eq!(trouble(&radio), Trouble::Gone, "falta anunciar");
    let by = key(3).public();
    // Nada do que se diga sobre arquivo ou duração vale.
    let (title, sha256) = ("Rádio".into(), "../x".into());
    radio.ask(Ask::Play(Music { voice, by, title, sha256, size: 7, lasts: 9, at: 5, live: true }));
    for it in [&ana, &leo] {
        until(it, "anunciar", |it| it.music(voice).is_some());
    }
    let (music, _) = leo.with(|it| it.music(voice).map(|(it, at)| (it.clone(), at))).unwrap();
    assert_eq!((music.sha256.as_str(), music.size, music.lasts), ("", 0, 0));
    assert_eq!(music.by, key(8).public());
    other.ask(piece(9));
    assert_eq!(trouble(&other), Trouble::NotAllowed);
    let heard = |it: &Client| -> Vec<Vec<u8>> {
        it.with(|it| it.streams.get(&voice).map(|it| it.lock().unwrap().iter().cloned().collect()))
            .unwrap_or_default()
    };
    let version = leo.with(|it| it.version);
    radio.ask(piece(1));
    radio.ask(piece(2));
    until(&leo, "ouvir", |it| it.streams[&voice].lock().unwrap().len() == 100);
    assert!(heard(&leo)[..50].iter().all(|it| *it == [1; 160]));
    assert!(heard(&leo)[50..].iter().all(|it| *it == [2; 160]));
    assert_eq!(leo.with(|it| it.version), version, "o som não redesenha a tela");
    assert!(heard(&ana).is_empty(), "ela não está no canal");
    let big = "A".repeat(Piece::BIGGEST + 4);
    radio.ask(Ask::Sound { voice, piece: big });
    assert_eq!(trouble(&radio), Trouble::TooBig);
    ana.ask(Ask::Stop { voice });
    until(&leo, "parar", |it| it.musics.is_empty() && it.streams.is_empty());
}

/// A ponte leva o som do ffmpeg de ponta a ponta, e sabe quando alguém o para.
#[test]
#[ignore = "precisa do ffmpeg instalado"]
fn a_bot_shares_live_sound_through_the_bridge() {
    use serde_json::{Value, json};
    use std::sync::mpsc::channel;

    let place = Place::new("ponte-ao-vivo");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let ana = enter(&server, 1, "Ana", None);
    until(&ana, "abrir", |it| it.is_newest && !it.voices.is_empty());
    let voice = ana.with(|it| it.voices[0].id);
    ana.ask(Ask::Voice { channel: Some(voice), ticket: String::new(), doing: Doing::default() });
    let bot = BotKey {
        address: address(&server).to_string(),
        server: ana.with(|it| it.key).unwrap(),
        seed: [9; 32],
    };
    ana.ask(Ask::NewBot {
        key: bot.key().unwrap().public(),
        name: "Rádio".into(),
        grades: Vec::new(),
    });
    let ((orders, lines), (told, heard)) = (channel::<String>(), channel::<Value>());
    thread::spawn(move || {
        let _ = nekoyobu_server::bot::serve(bot, &lines, &mut |words| Ok(told.send(words)?));
    });
    let wait = |event: &str| loop {
        let words = heard.recv_timeout(Duration::from_secs(15)).expect(event);
        if words["event"] == event {
            return words;
        }
    };
    wait("ready");
    let tone = |seconds: u32| {
        let of = format!("sine=duration={seconds}");
        json!({ "do": "play", "voice": "voz", "live": ["-f", "lavfi", "-i", of] }).to_string()
    };
    orders.send(tone(600)).unwrap();
    until(&ana, "tocar", |it| it.musics.iter().any(|(it, _)| it.live && it.title == "Ao vivo"));
    // Chega no passo do relógio, com a dianteira do começo, e não tudo de uma vez.
    thread::sleep(Duration::from_secs(4));
    let count = ana.with(|it| it.streams[&voice].lock().unwrap().len());
    println!("em 4 s chegaram {count} pacotes de 10 ms");
    assert!((400..=650).contains(&count), "{count}");
    ana.ask(Ask::Stop { voice });
    assert_eq!(wait("music_end")["voice"], json!(voice));
    // Um curto acaba sozinho, e tira o aviso da tela.
    orders.send(tone(2)).unwrap();
    until(&ana, "tocar", |it| !it.musics.is_empty());
    wait("music_end");
    until(&ana, "acabar", |it| it.musics.is_empty());
    // O programa do bot manda o que já toca, sem compressão e mais rápido do que se ouve.
    let raw = "-f s16le -ar 48000 -ac 2 -i tcp://127.0.0.1:47993?listen";
    let raw: Vec<_> = raw.split(' ').collect();
    orders.send(json!({ "do": "play", "voice": "voz", "live": raw }).to_string()).unwrap();
    let mut socket = loop {
        if let Ok(socket) = std::net::TcpStream::connect("127.0.0.1:47993") {
            break socket;
        }
        thread::sleep(Duration::from_millis(50));
    };
    let start = std::time::Instant::now();
    thread::spawn(move || {
        let _ = std::io::Write::write_all(&mut socket, &vec![7; 3 * 48_000 * 4]);
    });
    until(&ana, "tocar", |it| !it.musics.is_empty());
    wait("music_end");
    assert!((2..6).contains(&start.elapsed().as_secs()), "{:?}", start.elapsed());
    // O que não toca vira um aviso.
    let wrong = json!({ "do": "play", "voice": "voz", "live": ["-i", "nao-existe.mp3"] });
    orders.send(wrong.to_string()).unwrap();
    assert!(wait("error")["why"].as_str().unwrap().contains("ffmpeg"));
    let wrong = json!({ "do": "play", "voice": "voz", "live": "file:///etc/passwd" });
    orders.send(wrong.to_string()).unwrap();
    assert!(wait("error")["why"].as_str().unwrap().contains("http"));
}

/// O exemplo de música, como ele vai no repositório: alguém pede uma rádio, e ela toca.
#[test]
#[ignore = "precisa do ffmpeg e do Python instalados"]
fn the_music_example_plays_a_radio() {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;

    let place = Place::new("radio");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let ana = enter(&server, 1, "Ana", None);
    until(&ana, "abrir", |it| it.is_newest && !it.voices.is_empty());
    let voice = ana.with(|it| it.voices[0].id);
    // Uma rádio em MP3, que manda o som no ritmo dele e não acaba.
    let song = place.0.join("tom.mp3");
    let made = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "lavfi", "-i", "sine=duration=60", "-b:a", "128k"])
        .arg(&song)
        .status();
    assert!(made.unwrap().success());
    let radio = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = radio.local_addr().unwrap().port();
    let sound = std::fs::read(&song).unwrap();
    std::fs::remove_file(&song).unwrap();
    thread::spawn(move || {
        for mut socket in radio.incoming().map_while(Result::ok) {
            let _ = socket.read(&mut [0; 2048]);
            let _ = socket.write_all(b"HTTP/1.0 200 OK\r\nContent-Type: audio/mpeg\r\n\r\n");
            for piece in sound.chunks(1600) {
                if socket.write_all(piece).is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(90));
            }
        }
    });
    std::fs::write(
        place.0.join("radios.txt"),
        format!("Rádio Toca = http://127.0.0.1:{port}/ao-vivo\n"),
    )
    .unwrap();
    let bot = BotKey {
        address: address(&server).to_string(),
        server: ana.with(|it| it.key).unwrap(),
        seed: [9; 32],
    };
    let theirs = bot.key().unwrap().public();
    ana.ask(Ask::NewBot { key: theirs, name: "DJ".into(), grades: Vec::new() });
    until(&ana, "criar", |it| it.members.iter().any(|it| it.made));
    let example = concat!(env!("CARGO_MANIFEST_DIR"), "/../../bots/musica.py");
    let folder = place.0.to_str().unwrap().to_owned();
    thread::spawn(move || {
        let _ = nekoyobu_server::bot::run(&bot.to_string(), &["python", example, &folder]);
    });
    until(&ana, "o bot entrar", |it| it.members.iter().any(|it| it.made && it.online));
    ana.ask(Ask::Voice { channel: Some(voice), ticket: String::new(), doing: Doing::default() });
    until(&ana, "a voz", |it| it.voices[0].people.len() == 1);
    thread::sleep(Duration::from_secs(1));
    say(&ana, 1, 1, "!radio toca");
    until(&ana, "tocar", |it| {
        it.music(voice).is_some_and(|(it, _)| it.live && it.title == "Rádio Toca")
    });
    thread::sleep(Duration::from_secs(4));
    let count = ana.with(|it| it.streams[&voice].lock().unwrap().len());
    println!("da rádio chegaram {count} pacotes de 10 ms em 4 s");
    assert!(count >= 250, "{count}");
    // Parar duas vezes não derruba o bot.
    for ticket in 2..4 {
        say(&ana, 1, ticket, "!parar");
        until(&ana, "parar", |it| it.musics.is_empty());
    }
    say(&ana, 1, 4, "!pular");
    say(&ana, 1, 5, "!radio");
    ana.ask(Ask::History { channel: 1, before: None });
    until(&ana, "a lista", |it| texts(it, 1).iter().any(|it| it == "Rádio Toca"));
}

/// A ponte: o programa do bot só vê linhas, e com elas conversa, responde, reage, modera e toca.
#[test]
fn a_bot_is_any_program_that_reads_and_writes_lines() {
    use serde_json::{Value, json};
    use std::sync::mpsc::channel;

    let place = Place::new("ponte");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let ana = enter(&server, 1, "Ana", None);
    until(&ana, "abrir", |it| it.is_newest);
    ana.ask(Ask::NewGrade { name: "Moderação".into() });
    until(&ana, "o cargo", |it| it.grades.len() == 1);
    let grade = ana.with(|it| it.grades[0].clone());
    let powers = vec![Power::Messages, Power::People];
    ana.ask(Ask::ChangeGrade(Grade { powers, ..grade.clone() }));
    let bot = BotKey {
        address: address(&server).to_string(),
        server: ana.with(|it| it.key).unwrap(),
        seed: [9; 32],
    };
    let theirs = bot.key().unwrap().public();
    ana.ask(Ask::NewBot { key: theirs, name: "Vigia".into(), grades: vec![grade.id] });
    until(&ana, "criar", |it| it.members.iter().any(|it| it.made));
    let ((orders, lines), (told, heard)) = (channel::<String>(), channel::<Value>());
    let bridge = thread::spawn(move || {
        nekoyobu_server::bot::serve(bot, &lines, &mut |words| Ok(told.send(words)?))
            .map_err(|error| error.to_string())
    });
    let wait = |event: &str| loop {
        let words = heard.recv_timeout(Duration::from_secs(15)).expect(event);
        if words["event"] == event {
            return words;
        }
    };
    let order = |words: Value| orders.send(words.to_string()).unwrap();
    let ready = wait("ready");
    assert_eq!(
        (&ready["me"]["name"], &ready["channels"][0]["name"]),
        (&json!("Vigia"), &json!("geral"))
    );
    // Ana marca o bot, e ele responde à mensagem dela.
    say(&ana, 1, 1, "oi, @vigia");
    let said = wait("message");
    assert_eq!((&said["text"], &said["mentions_me"]), (&json!("oi, @vigia"), &json!(true)));
    assert_eq!(said["author"]["name"], "Ana");
    order(json!({ "do": "react", "message": said["id"], "emoji": "👍" }));
    order(json!({ "do": "say", "channel": "#geral", "text": "pois não", "reply_to": said["id"] }));
    ana.ask(Ask::History { channel: 1, before: None });
    until(&ana, "a resposta", |it| {
        let Some(pages) = it.pages.get(&1) else { return false };
        pages.all.last().is_some_and(|it| it.post.text == "pois não" && it.quoted.is_some())
            && pages.all[0].reactions.len() == 1
    });
    // Leo entra na voz, diz o que não pode, e o bot o cala e apaga.
    let leo = enter(&server, 2, "Leo", None);
    let joined = wait("joined");
    assert_eq!(joined["member"]["name"], "Leo");
    until(&leo, "abrir", |it| it.phase == Phase::Open && !it.voices.is_empty());
    let voice = leo.with(|it| it.voices[0].id);
    leo.ask(Ask::Voice { channel: Some(voice), ticket: String::new(), doing: Doing::default() });
    assert_eq!(wait("voice")["member"]["voice"], json!(voice));
    say(&leo, 2, 1, "spam");
    let said = wait("message");
    order(json!({ "do": "delete", "message": said["id"] }));
    order(json!({ "do": "hush", "member": said["author"]["key"] }));
    until(&leo, "ser calado", |it| {
        it.members.iter().any(|it| it.key == key(2).public() && it.is_hushed(voice))
    });
    until(&ana, "apagar", |it| texts(it, 1).iter().all(|it| it != "spam"));
    // Uma música curta, já no formato certo: toca e, no fim, ele fica sabendo.
    let song = place.0.join("samba.ogg");
    std::fs::write(&song, silence(30)).unwrap();
    order(json!({ "do": "play", "voice": "voz", "file": song, "title": "Samba" }));
    until(&leo, "tocar", |it| it.musics.iter().any(|(it, _)| it.title == "Samba"));
    assert_eq!(wait("music_end")["voice"], json!(voice));
    // O que não existe ou não se entende só vira um aviso.
    for wrong in ["{", r#"{"do":"voar"}"#, r#"{"do":"say","channel":"nenhum","text":"a"}"#] {
        orders.send(wrong.into()).unwrap();
        assert!(!wait("error")["why"].as_str().unwrap().is_empty());
    }
    order(json!({ "do": "play", "voice": "voz", "file": "nao-existe.ogg" }));
    wait("error");
    // Apagado, a ponte se encerra.
    ana.ask(Ask::DropBot { key: theirs });
    assert!(bridge.join().unwrap().unwrap_err().contains("chave"));
}

/// Um Ogg com pacotes de Opus de 10 ms, sem som nenhum.
fn silence(packets: usize) -> Vec<u8> {
    let page = |packets: &[&[u8]]| {
        let mut page = b"OggS\0\0".to_vec();
        page.extend([0; 20]);
        page.push(u8::try_from(packets.len()).unwrap());
        page.extend(packets.iter().map(|it| u8::try_from(it.len()).unwrap()));
        packets.iter().for_each(|it| page.extend(*it));
        page
    };
    // CELT, 10 ms, dois canais.
    let empty: &[u8] = &[0b1111_0100, 0xff, 0xfe];
    let head = b"OpusHead\x01\x02\0\0\x80\xbb\0\0\0\0\0";
    [page(&[head]), page(&[b"OpusTags"]), page(&vec![empty; packets])].concat()
}

/// Um convite deixa entrar sem ninguém aceitar, com um cargo, e só enquanto vale.
#[test]
fn an_invitation_opens_the_door_while_it_lasts() {
    let place = Place::new("convite");
    let setup = Setup { owner: Some(key(1).public()), ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let ana = enter(&server, 1, "Ana", None);
    until(&ana, "abrir", |it| it.is_newest);
    ana.ask(Ask::NewGrade { name: "Visita".into() });
    until(&ana, "o cargo", |it| it.grades.len() == 1);
    let grade = ana.with(|it| it.grades[0].id);
    ana.ask(Ask::Invite { hours: Some(24), uses: Some(1), grade: Some(grade) });
    until(&ana, "o convite", |it| it.invites.len() == 1);
    let invite = ana.with(|it| it.invites[0].clone());
    assert!(invite.until.unwrap() > now() + 23 * 3600 * 1000 && invite.left == Some(1));
    let typed = invite.code.to_lowercase().replace('-', " ");
    let leo = enter(&server, 2, "Leo", Some(typed));
    until(&leo, "entrar direto", |it| {
        it.phase == Phase::Open
            && it.members.iter().any(|it| it.name == "Leo" && it.grades == [grade])
    });
    // Leo não vê convites, e o dele acabou.
    until(&ana, "acabar", |it| it.invites.is_empty());
    assert!(leo.with(|it| it.invites.is_empty()));
    let bia = enter(&server, 3, "Bia", Some(invite.code.clone()));
    until(&bia, "esperar", |it| it.phase == Phase::Waiting);
    leo.ask(Ask::Invite { hours: None, uses: None, grade: None });
    assert_eq!(trouble(&leo), Trouble::NotAllowed);
    // Um sem prazo nem limite, e apagado.
    ana.ask(Ask::Invite { hours: None, uses: None, grade: None });
    until(&ana, "outro", |it| it.invites.len() == 1);
    let code = ana.with(|it| it.invites[0].code.clone());
    ana.ask(Ask::DropInvite { code: code.clone() });
    until(&ana, "apagar", |it| it.invites.is_empty());
    let duda = enter(&server, 4, "Duda", Some(code));
    until(&duda, "esperar", |it| it.phase == Phase::Waiting);
    // Quem está bloqueado continua de fora, com convite ou sem.
    ana.ask(Ask::Ban { key: key(3).public(), on: true });
    until(&bia, "sair", |it| it.phase == Phase::Refused(Refusal::Banned));
    ana.ask(Ask::Invite { hours: None, uses: None, grade: None });
    until(&ana, "mais um", |it| it.invites.len() == 1);
    let code = ana.with(|it| it.invites[0].code.clone());
    let bia = enter(&server, 3, "Bia", Some(code));
    until(&bia, "continuar fora", |it| it.phase == Phase::Refused(Refusal::Banned));
}

/// Apelido e cor só deste servidor, quem está escrevendo, e o canal de quem fica parado.
#[test]
fn a_nickname_who_is_writing_and_where_to_rest() {
    let place = Place::new("apelido");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let ana = enter(&server, 1, "Ana", None);
    let leo = enter(&server, 2, "Leo", None);
    for client in [&ana, &leo] {
        until(client, "abrir", |it| it.is_newest && it.members.len() == 2);
    }
    let (ana_key, leo_key) = (key(1).public(), key(2).public());
    let seen = |it: &State| {
        let leo = it.members.iter().find(|it| it.key == leo_key).unwrap();
        (leo.name.clone(), leo.real.clone(), leo.color)
    };
    leo.ask(Ask::Nick { key: leo_key, name: Some(" Leozinho \n".into()), color: Some(3) });
    let nick = ("Leozinho".to_owned(), Some("Leo".to_owned()), Some(3));
    until(&ana, "o apelido", |it| seen(it) == nick);
    // O nome de verdade muda por baixo, e o apelido fica.
    leo.set_name("Leonardo");
    until(&ana, "o nome", |it| seen(it).1.as_deref() == Some("Leonardo"));
    assert_eq!(ana.with(seen).0, "Leozinho");
    leo.ask(Ask::Nick { key: ana_key, name: Some("Chefe".into()), color: None });
    assert_eq!(trouble(&leo), Trouble::NotAllowed);
    ana.ask(Ask::Nick { key: leo_key, name: None, color: Some(99) });
    until(&leo, "sem apelido", |it| seen(it) == ("Leonardo".into(), None, None));
    // Quem escreve aparece para os outros, some ao mandar, e invisível nunca aparece.
    let writes = |it: &State| it.writers(1).map(|it| it.name.clone()).collect::<Vec<_>>();
    leo.ask(Ask::Typing { channel: 1 });
    until(&ana, "escrever", |it| writes(it) == ["Leonardo"]);
    assert!(leo.with(|it| writes(it).is_empty()));
    say(&leo, 2, 1, "oi");
    until(&ana, "mandar", |it| writes(it).is_empty());
    leo.set_mood(Mood::Invisible);
    until(&ana, "sumir", |it| it.online() == 1);
    leo.ask(Ask::Typing { channel: 1 });
    leo.ask(Ask::Nick { key: leo_key, name: None, color: Some(1) });
    until(&ana, "a cor", |it| seen(it).2 == Some(1));
    assert!(ana.with(|it| writes(it).is_empty()));
    // O canal de quem fica parado.
    let voice = ana.with(|it| it.voices[0].id);
    leo.ask(Ask::Rest(Some(Rest { voice, minutes: 10 })));
    assert_eq!(trouble(&leo), Trouble::NotAllowed);
    ana.ask(Ask::Rest(Some(Rest { voice, minutes: 10 })));
    until(&leo, "o canal", |it| it.rest == Some(Rest { voice, minutes: 10 }));
    ana.ask(Ask::NewVoice { name: "outra".into() });
    ana.ask(Ask::DropVoice { id: voice });
    until(&leo, "sem ele", |it| it.rest.is_none());
}

/// O último computador em que a conta entra fica com ela. O outro sabe por quê, e não volta sozinho.
#[test]
fn an_account_is_active_on_one_computer_at_a_time() {
    let place = Place::new("um-por-vez");
    let setup = Setup { owner: Some(key(1).public()), approval: false, ..setup() };
    let server = start(&place.0, &setup).unwrap();
    let open = |session: &str| {
        let me = key(1).in_session(session);
        Client::open(address(&server), me, "Ana".into(), None, None)
    };
    let leo = enter(&server, 2, "Leo", None);
    let is_open = |it: &State| it.phase == Phase::Open;
    let desk = open("mesa");
    until(&desk, "abrir", is_open);
    let laptop = open("laptop");
    until(&laptop, "abrir no outro", is_open);
    until(&desk, "dar lugar", |it| it.phase == Phase::Elsewhere);
    until(&leo, "ver Ana", |it| it.members.iter().any(|it| it.name == "Ana" && it.online));
    // A mesma vez da mesa, voltando de uma queda, não tira o laptop.
    let back = open("mesa");
    until(&back, "saber que não", |it| it.phase == Phase::Elsewhere);
    assert!(laptop.with(is_open));
    // Com o laptop fechado, ela volta. E entrar de novo é outra vez, que ganha.
    drop((laptop, desk, back));
    until(&leo, "Ana sair", |it| it.members.iter().all(|it| it.name != "Ana" || !it.online));
    let back = open("mesa");
    until(&back, "voltar", is_open);
    let again = open("laptop de novo");
    until(&back, "dar lugar de novo", |it| it.phase == Phase::Elsewhere);
    until(&again, "ficar", is_open);
    // Um programa antigo não diz de que vez é, e continua como antes.
    let old = enter(&server, 1, "Ana", None);
    until(&old, "o antigo", is_open);
    thread::sleep(Duration::from_millis(100));
    assert!(again.with(is_open) && leo.with(is_open));
}
