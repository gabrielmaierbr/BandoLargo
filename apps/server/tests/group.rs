//! Um servidor de verdade neste computador, com gente entrando pela rede.

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bandolargo_hub::{
    Address, Ask, Attached, Channel, Client, Event, Key, Phase, Post, Refusal, Role, Setup, State,
    Trouble, download, upload,
};
use bandolargo_server::Server;

/// Só para este computador: para a rede toda, o Windows perguntaria do firewall.
fn start(folder: &Path, setup: &Setup) -> bandolargo_hub::Result<Server> {
    Server::start(folder, setup, &[Ipv4Addr::LOCALHOST.into()])
}

struct Place(PathBuf);

impl Place {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("bando-servidor-{name}-{}", std::process::id()));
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
    let keep = Channel { id: quick, name: "7 dias".into(), keep_days: Some(7), last: 0 };
    ana.ask(Ask::ChangeChannel(keep));
    until(&ana, "mudar", |it| it.channels[1].keep_days == Some(7));
    ana.ask(Ask::DropChannel { id: 1 });
    until(&ana, "apagar", |it| it.channels.len() == 1 && !it.pages.contains_key(&1));
    ana.ask(Ask::DropChannel { id: quick });
    assert_eq!(trouble(&ana), Trouble::NotAllowed, "sobra sempre um");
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

/// Contra um servidor já ligado, como o do Docker: `BANDO_SERVIDOR=127.0.0.1:47800`, com a pessoa
/// de teste como dona, por `BANDO_CODIGO`.
#[test]
#[ignore = "precisa de um servidor ligado"]
fn a_running_server_answers() {
    let address: Address = std::env::var("BANDO_SERVIDOR").unwrap().parse().unwrap();
    let ana = Client::open(address, key(1), "Ana".into(), None, std::env::var("BANDO_CODIGO").ok());
    until(&ana, "entrar", |it| it.phase == Phase::Open && it.role == Role::Owner);
    ana.ask(Ask::History { channel: 1, before: None });
    until(&ana, "abrir", |it| it.pages.get(&1).is_some_and(|it| it.ready));
    let before = ana.with(|it| texts(it, 1).len());
    println!("mensagens de antes: {before}");
    say(&ana, 1, 1, "olá do teste");
    until(&ana, "chegar", |it| texts(it, 1).len() == before + 1);
}
