//! Salas de verdade neste computador, com voz de mentira.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use nekoyobu_meeting_point::Server;
use nekoyobu_network::{
    About, End, Event, Identity, Invite, Keeping, Key, Look, MOST_MOTION, MOST_PHOTO, Network,
    PeerId, Phase, Photo, Preview, PublicKey, Reach, Refusal, Room, Sink, Sinks, is_open,
};

type Heard = Arc<Mutex<HashMap<PeerId, Vec<u8>>>>;

struct Ear(PeerId, Heard);

impl Sink for Ear {
    fn voice(&mut self, _: u64, packet: &[u8], _: u64) -> u32 {
        self.1.lock().unwrap().insert(self.0, packet.to_vec());
        0
    }
}

/// Quantos pacotes de voz e de som da tela chegaram.
type Count = Arc<Mutex<(usize, usize)>>;

struct Counter(Count);

impl Sink for Counter {
    fn voice(&mut self, _: u64, _: &[u8], _: u64) -> u32 {
        self.0.lock().unwrap().0 += 1;
        0
    }

    fn sound(&mut self, _: u64, _: &[u8], _: u64) {
        self.0.lock().unwrap().1 += 1;
    }
}

/// Com o áudio total desligado, nenhum pacote de som chega: nem voz, nem o som de uma tela que a
/// pessoa continua vendo. Ela só fica sabendo quem fala, e os outros seguem ouvindo.
#[test]
fn who_is_deafened_gets_no_sound_at_all() {
    use nekoyobu_network::{Feed, Stream};
    let counts: [Count; 3] = Default::default();
    let sinks = |index: usize| -> Sinks {
        let count = counts[index].clone();
        Box::new(move |_| Box::new(Counter(count.clone())))
    };
    let ana = Room::host("Ana", "Sala", (false, false), network(), sinks(0)).unwrap();
    let invite = until("convite", || ana.snapshot().invite);
    // Bia já entra sem ouvir, e Leo ouve.
    let bia = Room::join(invite.clone(), "Bia", (true, true), network(), sinks(1));
    let leo = Room::join(invite, "Leo", (false, false), network(), sinks(2));
    let rooms = [&ana, &bia, &leo];
    until("todos", || {
        let met = |room: &&Room| {
            let people = room.snapshot().people;
            people.len() == 2 && people.iter().all(|person| person.connected)
        };
        rooms.iter().all(met).then_some(())
    });
    let ana_as = |room: &Room| {
        room.snapshot().people.into_iter().find(|person| person.name == "Ana").unwrap()
    };
    until("saber que Bia não ouve", || {
        let people = ana.snapshot().people;
        people.iter().any(|person| person.name == "Bia" && person.deafened).then_some(())
    });
    let stream = Stream { size: (640, 360), fps: 30, has_sound: true };
    ana.share(Feed::Screen, Some(stream), 1_000_000);
    for room in [&bia, &leo] {
        until("a tela", || ana_as(room).stream.screen);
        room.watch(Feed::Screen, ana_as(room).id, true);
    }
    until("assistirem", || {
        ana.snapshot().people.iter().all(|person| person.watches_me.screen).then_some(())
    });
    let talk = |packets: usize| {
        for _ in 0..packets {
            ana.media().voice(nekoyobu_clock::now(), &[7; 40]);
            ana.media().sound(nekoyobu_clock::now(), &[9; 80]);
            thread::sleep(Duration::from_millis(10));
        }
    };
    let heard = |index: usize| *counts[index].lock().unwrap();
    talk(60);
    until("Leo ouvir", || (heard(2).0 >= 55 && heard(2).1 >= 55).then_some(()));
    assert_eq!(heard(1), (0, 0), "chegou som a quem não ouve");
    // Quem Leo silencia também não chega a ele, e o som da tela dela, sim.
    leo.set_unheard([ana_as(&leo).id].into());
    talk(4);
    let before = heard(2);
    talk(40);
    until("Leo ouvir só a tela", || (heard(2).1 >= before.1 + 35).then_some(()));
    assert!(heard(2).0 <= before.0 + 2, "{:?} {before:?}", heard(2));
    // Ao voltar a ouvir, o som vem de novo. Ao desligar, para na hora, mesmo o que já vinha.
    bia.set_muted(true, false);
    until("Ana saber", || {
        ana.snapshot().people.iter().all(|person| !person.deafened).then_some(())
    });
    talk(40);
    until("Bia ouvir", || (heard(1).0 >= 35 && heard(1).1 >= 35).then_some(()));
    bia.set_muted(true, true);
    talk(4);
    let before = heard(1);
    talk(40);
    thread::sleep(Duration::from_millis(200));
    assert_eq!(heard(1), before, "continuou chegando");
}

struct Friend {
    room: Room,
    heard: Heard,
    events: Vec<Event>,
}

impl Friend {
    fn new(open: impl FnOnce(Sinks) -> Room) -> Self {
        let heard = Heard::default();
        let ears = heard.clone();
        let room = open(Box::new(move |id| Box::new(Ear(id, ears.clone()))));
        Self { room, heard, events: Vec::new() }
    }

    fn host() -> Self {
        Self::new(|sinks| Room::host("Ana", "Sala", (false, false), network(), sinks).unwrap())
    }

    fn join(name: &str, invite: &Invite) -> Self {
        Self::new(|sinks| Room::join(invite.clone(), name, (false, false), network(), sinks))
    }

    fn reopen(name: &str, key: &Key) -> Self {
        Self::new(|sinks| {
            Room::reopen(key.clone(), "Sala".into(), name, (false, false), network(), sinks)
        })
    }

    #[track_caller]
    fn key(&self) -> Key {
        until("chave", || self.room.snapshot().key)
    }

    fn is_host(&self) -> bool {
        self.room.snapshot().is_host
    }

    #[track_caller]
    fn invite(&self) -> Invite {
        until("convite", || self.room.snapshot().invite)
    }

    #[track_caller]
    fn event(&mut self, wanted: impl Fn(&Event) -> bool) -> Event {
        until("evento", || {
            self.events.extend(std::iter::from_fn(|| self.room.poll()));
            self.events.iter().position(&wanted).map(|index| self.events.remove(index))
        })
    }

    #[track_caller]
    fn hears(&self, others: &[&Self]) {
        self.heard.lock().unwrap().clear();
        until("vozes", || {
            for other in others {
                other.room.media().voice(nekoyobu_clock::now(), &[7; 40]);
            }
            (self.heard.lock().unwrap().len() == others.len()).then_some(())
        });
    }

    #[track_caller]
    fn id_of(&self, name: &str) -> PeerId {
        until("pessoa", || {
            self.room.snapshot().people.iter().find(|p| p.name == name).map(|p| p.id)
        })
    }

    /// Espera a conexão direta com `count` pessoas.
    #[track_caller]
    fn meets(&self, count: usize) {
        let limit = Instant::now() + Duration::from_secs(20);
        loop {
            let snapshot = self.room.snapshot();
            let people = &snapshot.people;
            if people.len() == count && people.iter().all(|person| person.connected) {
                return;
            }
            assert!(Instant::now() < limit, "não aconteceu: {count} conexões. {snapshot:#?}");
            thread::sleep(Duration::from_millis(10));
        }
    }
}

/// O ponto de encontro destes testes ou, com `NEKO_MEETING`, o de verdade rodando neste computador.
fn network() -> Network {
    static SERVER: LazyLock<Server> = LazyLock::new(Server::start);
    let server = std::env::var("NEKO_MEETING").unwrap_or_else(|_| SERVER.address.clone());
    through(&[&server])
}

fn through(servers: &[&str]) -> Network {
    let meeting = servers.iter().map(|&server| server.to_owned()).collect();
    Network { meeting, ..Network::default() }
}

#[track_caller]
fn until<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let limit = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(Instant::now() < limit, "não aconteceu: {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn everyone_hears_everyone_and_sees_who_leaves() {
    let mut host = Friend::host();
    let invite = host.invite();
    let mut friends: Vec<_> =
        ["Bia", "Leo", "Mateus"].iter().map(|name| Friend::join(name, &invite)).collect();
    host.meets(3);
    for friend in &mut friends {
        friend.event(|event| *event == Event::Entered);
        friend.meets(3);
        assert_eq!(friend.room.snapshot().room, "Sala");
    }
    // Cada um fala uma coisa diferente. Todos ouvem os outros três.
    let all: Vec<_> = std::iter::once(&host).chain(&friends).collect();
    until("vozes", || {
        for (index, friend) in all.iter().enumerate() {
            friend.room.media().voice(nekoyobu_clock::now(), &[index as u8; 40]);
        }
        all.iter().all(|friend| friend.heard.lock().unwrap().len() == 3).then_some(())
    });

    friends[0].room.set_muted(true, false);
    until("mudo", || {
        let people = friends[1].room.snapshot().people;
        people.iter().any(|person| person.name == "Bia" && person.mic_muted).then_some(())
    });

    let gone = friends.remove(2);
    gone.room.leave();
    host.event(|event| matches!(event, Event::Left(_)));
    host.meets(2);
    friends[0].event(|event| matches!(event, Event::Left(_)));
    friends[0].meets(2);

    // O anfitrião fecha a sala: todos são avisados, em vez de parecer queda.
    host.room.close();
    for friend in &mut friends {
        friend.event(|event| *event == Event::Over(End::Closed));
        assert_eq!(friend.room.snapshot().phase, Phase::Over);
    }
}

#[test]
fn room_survives_empty_and_changes_invite() {
    let mut host = Friend::host();
    let old = host.invite();
    let guest = Friend::join("Bia", &old);
    host.event(|event| matches!(event, Event::Joined(_)));
    guest.room.leave();
    host.event(|event| matches!(event, Event::Left(_)));

    host.room.renew_invite();
    let new = until("convite novo", || host.room.snapshot().invite.filter(|invite| *invite != old));
    let mut refused = Friend::join("Leo", &old);
    refused.event(|event| *event == Event::Over(End::Refused(Refusal::WrongInvite)));
    let mut accepted = Friend::join("Leo", &new);
    accepted.event(|event| *event == Event::Entered);
}

/// Nenhum programa atende na porta 9.
const NOBODY: &str = "127.0.0.1:9";

#[test]
fn nobody_answers_without_any_server() {
    let invite = Friend::host().invite();
    let mut lost = Friend::new(|sinks| {
        Room::join(invite, "Bia", (false, false), through(&[NOBODY, NOBODY]), sinks)
    });
    lost.event(|event| *event == Event::Over(End::Unreachable));
    let alone = Friend::new(|sinks| {
        Room::host("Ana", "Sala", (false, false), through(&[NOBODY]), sinks).unwrap()
    });
    alone.invite();
    assert_eq!(alone.room.snapshot().reach, Reach::MeetingDown);
}

/// O principal fora do ar, antes ou durante a chamada, não impede ninguém de entrar ou voltar.
#[test]
fn the_backup_takes_over() {
    let (main, backup) = (Server::start(), Server::start());
    let both = [main.address.clone(), backup.address.clone()];
    let both = || through(&[&both[0], &both[1]]);
    let ana =
        Friend::new(|sinks| Room::host("Ana", "Sala", (false, false), both(), sinks).unwrap());
    let invite = ana.invite();
    // Uma versão antiga procura no servidor que está no convite.
    assert_eq!(invite.server.as_deref(), Some(&*main.address));
    let join = |name: &'static str, network: Network| {
        Friend::new(|sinks| Room::join(invite.clone(), name, (false, false), network, sinks))
    };
    let bia = join("Bia", through(&[NOBODY, &backup.address]));
    bia.meets(1);
    drop(main);
    let leo = join("Leo", both());
    for friend in [&ana, &bia, &leo] {
        friend.meets(2);
    }
    assert_eq!(ana.room.snapshot().reach, Reach::Meeting);
    // Leo cai e volta só com a reserva.
    leo.room.unplug(true);
    until("queda", || (leo.room.snapshot().phase == Phase::Reconnecting).then_some(()));
    leo.room.unplug(false);
    leo.meets(2);
}

/// Cada um só alcança um dos servidores, e os dois abrem a sala. Quando se enxergam, fica uma só.
#[test]
fn two_servers_never_keep_two_rooms() {
    let (main, backup) = (Server::start(), Server::start());
    let both = || through(&[&main.address, &backup.address]);
    let reopen = |name: &'static str, key: &Key, network: Network| {
        Friend::new(|sinks| {
            Room::reopen(key.clone(), "Sala".into(), name, (false, false), network, sinks)
        })
    };
    let first =
        Friend::new(|sinks| Room::host("Ana", "Sala", (false, false), both(), sinks).unwrap());
    let key = first.key();
    first.room.leave();
    let ana = reopen("Ana", &key, through(&[&main.address]));
    until("Ana abre", || ana.is_host().then_some(()));
    let bia = reopen("Bia", &key, through(&[&backup.address]));
    until("Bia abre", || bia.is_host().then_some(()));
    // Ana sai e volta alcançando os dois: encontra Bia.
    ana.room.leave();
    let ana = reopen("Ana", &key, both());
    ana.meets(1);
    assert!(bia.is_host() != ana.is_host() && bia.key() == ana.key());
}

fn full_room(names: &[&str]) -> (Friend, Vec<Friend>) {
    let host = Friend::host();
    let invite = host.invite();
    let mut friends = Vec::new();
    for (index, name) in names.iter().enumerate() {
        friends.push(Friend::join(name, &invite));
        // Um de cada vez, para a ordem de chegada ser conhecida.
        host.meets(index + 1);
    }
    for friend in &friends {
        friend.meets(names.len());
    }
    (host, friends)
}

/// "Sai e entra de novo", os dois ao mesmo tempo: a sala que fechou não pode segurar quem volta.
#[test]
fn two_people_leave_together_and_come_right_back() {
    for round in 0..4 {
        let host = Friend::host();
        let bia = Friend::join("Bia", &host.invite());
        host.meets(1);
        bia.meets(1);
        let key = until("a chave", || host.room.snapshot().key);
        let started = Instant::now();
        let leaving = [host.room, bia.room].map(|room| thread::spawn(move || room.leave()));
        leaving.into_iter().for_each(|thread| thread.join().unwrap());
        let left = started.elapsed();
        assert!(left < Duration::from_millis(1500), "{round}: demorou {left:?} para fechar");
        let back = [Friend::reopen("Ana", &key), Friend::reopen("Bia", &key)];
        until("os dois juntos", || {
            let has = |friend: &Friend| {
                friend.room.snapshot().people.iter().filter(|person| person.connected).count() == 1
            };
            back.iter().all(has).then_some(())
        });
        println!("{round}: fechou em {left:?}, de volta em {:?}", started.elapsed());
    }
}

#[test]
fn host_leaves_and_the_room_goes_on() {
    let (host, mut friends) = full_room(&["Bia", "Leo", "Mateus"]);
    let old = host.invite();
    let start = Instant::now();
    host.room.leave();
    assert!(start.elapsed() < Duration::from_secs(2), "{:?}", start.elapsed());
    for friend in &mut friends {
        friend.event(|event| matches!(event, Event::HostChanged(_)));
        friend.meets(2);
        assert_eq!(friend.room.snapshot().phase, Phase::InRoom);
    }
    // Assume quem chegou primeiro, com a mesma senha de convite.
    let new = friends[0].invite();
    assert!(friends[0].room.snapshot().is_host && new.secret == old.secret);
    until("convite repassado", || (friends[2].invite() == new).then_some(()));
    friends[1].hears(&[&friends[0], &friends[2]]);
    let late = Friend::join("Duda", &new);
    late.meets(3);
}

#[test]
fn host_crashes_and_the_majority_elects_another() {
    let (host, mut friends) = full_room(&["Bia", "Leo", "Mateus"]);
    let start = Instant::now();
    host.room.crash();
    for friend in &mut friends {
        friend.event(|event| matches!(event, Event::HostChanged(_)));
    }
    println!("nova anfitriã em {:?}", start.elapsed());
    assert!(start.elapsed() < Duration::from_secs(6));
    assert!(friends[0].room.snapshot().is_host);
    assert!(friends[1..].iter().all(|friend| !friend.room.snapshot().is_host));
    friends[1].hears(&[&friends[0], &friends[2]]);
    // O lugar de quem caiu fica guardado, à vista de todos.
    let people = friends[1].room.snapshot().people;
    assert!(people.iter().any(|person| person.name == "Ana" && !person.connected));
}

#[test]
fn guest_without_network_returns_to_the_same_place() {
    let (host, mut friends) = full_room(&["Bia", "Leo"]);
    let id = host.id_of("Leo");
    let leo = friends.pop().unwrap();
    leo.room.unplug(true);
    until("queda", || (leo.room.snapshot().phase == Phase::Reconnecting).then_some(()));
    until("aviso", || {
        host.room.snapshot().people.iter().any(|p| p.id == id && p.returning).then_some(())
    });
    leo.room.unplug(false);
    leo.meets(2);
    host.meets(2);
    friends[0].meets(2);
    assert_eq!(host.id_of("Leo"), id);
    assert!(host.room.poll().is_none_or(|event| !matches!(event, Event::Left(_))));
    leo.hears(&[&host, &friends[0]]);
}

#[test]
fn old_host_returns_as_a_guest() {
    let (host, friends) = full_room(&["Bia", "Leo"]);
    host.room.unplug(true);
    until("eleição", || friends[0].room.snapshot().is_host.then_some(()));
    host.room.unplug(false);
    until("volta", || {
        let snapshot = host.room.snapshot();
        (!snapshot.is_host && snapshot.phase == Phase::InRoom).then_some(())
    });
    let everyone = [&host, &friends[0], &friends[1]];
    let met = || {
        everyone.iter().all(|friend| {
            let people = friend.room.snapshot().people;
            people.len() == 2 && people.iter().all(|person| person.connected)
        })
    };
    let limit = Instant::now() + Duration::from_secs(12);
    while !met() {
        let states = everyone.map(|friend| friend.room.snapshot());
        assert!(Instant::now() < limit, "{states:#?}");
        thread::sleep(Duration::from_millis(20));
    }
    let hosts = [&host, &friends[0], &friends[1]];
    assert_eq!(hosts.iter().filter(|friend| friend.room.snapshot().is_host).count(), 1);
}

#[test]
fn host_reviews_removes_and_hands_over() {
    let (mut host, mut friends) = full_room(&["Bia"]);
    host.room.set_approval(true);
    until("aprovação ligada", || host.room.snapshot().approval.then_some(()));
    let invite = host.invite();

    let mut stranger = Friend::join("Estranho", &invite);
    host.event(|event| *event == Event::Arrived);
    until("espera", || (stranger.room.snapshot().phase == Phase::Waiting).then_some(()));
    let arrival = host.room.snapshot().arrivals[0].clone();
    assert_eq!(arrival.name, "Estranho");
    host.room.decide(arrival.id, false);
    stranger.event(|event| *event == Event::Over(End::Refused(Refusal::Denied)));

    let mut leo = Friend::join("Leo", &invite);
    host.event(|event| *event == Event::Arrived);
    host.room.decide(host.room.snapshot().arrivals[0].id, true);
    host.meets(2);
    leo.meets(2);

    host.room.remove(host.id_of("Leo"));
    leo.event(|event| *event == Event::Over(End::Removed));
    host.meets(1);
    friends[0].meets(1);
    // O convite que ele conhecia deixou de valer.
    let mut again = Friend::join("Leo", &invite);
    again.event(|event| *event == Event::Over(End::Refused(Refusal::WrongInvite)));

    host.room.make_host(host.id_of("Bia"));
    friends[0].event(|event| matches!(event, Event::HostChanged(_)));
    until("nova anfitriã", || {
        (friends[0].room.snapshot().is_host && !host.room.snapshot().is_host).then_some(())
    });
    host.meets(1);
    // Quem deixou de ser anfitrião não manda mais.
    host.room.remove(host.id_of("Bia"));
    thread::sleep(Duration::from_millis(300));
    host.meets(1);
}

#[test]
fn what_happens_while_entering_is_not_lost() {
    let host = Friend::host();
    let guest = Friend::join("Bia", &host.invite());
    guest.room.set_muted(true, true);
    until("mudo", || {
        host.room.snapshot().people.first().is_some_and(|p| p.mic_muted && p.deafened).then_some(())
    });
    // Desistir antes de entrar não deixa ninguém na sala.
    let quitter = Friend::join("Leo", &host.invite());
    quitter.room.leave();
    thread::sleep(Duration::from_secs(1));
    host.meets(1);
}

/// Sala por ponto de encontro em que Ana e Bia já conversaram e da qual saíram.
fn closed_room() -> Key {
    let (host, mut friends) = full_room(&["Bia"]);
    let key = host.key();
    until("mesma chave", || (friends[0].key() == key).then_some(()));
    assert_eq!(key.to_string().parse(), Ok(key.clone()));
    // Ana sai, Bia fica com a sala, e o convite não muda.
    host.room.leave();
    until("Bia assume", || friends[0].is_host().then_some(()));
    assert_eq!(friends[0].key(), key);
    friends.remove(0).room.close();
    key
}

#[test]
fn anyone_who_was_there_reopens_with_the_same_invite() {
    let key = closed_room();
    // Só com o convite não se abre a sala.
    let mut stranger = Friend::join("Duda", &key.invite);
    stranger.event(|event| *event == Event::Over(End::Refused(Refusal::WrongInvite)));

    let mut bia = Friend::reopen("Bia", &key);
    bia.event(|event| *event == Event::Entered);
    assert_eq!(bia.key(), key);
    assert!(bia.is_host() && bia.room.snapshot().room == "Sala");
    // Quem volta depois entra na sala aberta, e quem tem o código também.
    let ana = Friend::reopen("Ana", &key);
    ana.meets(1);
    let duda = Friend::join("Duda", &key.invite);
    duda.meets(2);
    assert!(!ana.is_host() && !duda.is_host());
    ana.hears(&[&bia, &duda]);

    // Quem é tirado não volta com nada do que guardou.
    bia.room.remove(bia.id_of("Duda"));
    bia.meets(1);
    until("chave nova", || (ana.key() != key && ana.key() == bia.key()).then_some(()));
    let new = ana.key();
    assert!(new.pass != key.pass && new.invite != key.invite);
}

#[test]
fn opening_together_ends_in_one_room() {
    let key = closed_room();
    let friends = ["Ana", "Bia", "Leo"].map(|name| Friend::reopen(name, &key));
    for friend in &friends {
        friend.meets(2);
    }
    assert_eq!(friends.iter().filter(|friend| friend.is_host()).count(), 1);
    assert!(friends.iter().all(|friend| friend.key() == key));
}

#[test]
fn silent_host_does_not_hold_the_room() {
    let key = closed_room();
    let ana = Friend::reopen("Ana", &key);
    until("Ana abre", || ana.is_host().then_some(()));
    ana.key();
    // O ponto de encontro ainda a vê, mas ela não responde a ninguém.
    ana.room.unplug(true);
    let bia = Friend::reopen("Bia", &key);
    until("Bia abre", || bia.is_host().then_some(()));
    // Ana percebe que a sala está com Bia e vai para lá.
    ana.meets(1);
    assert!(bia.is_host() && !ana.is_host() && bia.key() == key);
}

#[test]
fn messages_reach_the_right_people_once_even_after_a_drop() {
    let (mut host, mut friends) = full_room(&["Bia", "Leo"]);
    let said = |text: &str, private| {
        let text = text.to_owned();
        move |event: &Event| matches!(event, Event::Said { text: t, private: p, .. } if *t == text && *p == private)
    };
    friends[0].room.say(None, " oi, turma \n".into());
    for friend in [&mut host, &mut friends[1]] {
        friend.event(said("oi, turma", false));
    }
    let leo = friends[0].id_of("Leo");
    friends[0].room.say(Some(leo), "só para você".into());
    friends[1].event(said("só para você", true));

    // A prévia de um link segue a mensagem, e só vai a quem a recebeu.
    let preview = |link: &str| Preview {
        link: link.into(),
        title: " Um   gol\u{7} ".into(),
        picture: Some(vec![0xFF, 0xD8, 0xFF, 9].into()),
    };
    let shown = |link: &'static str| move |event: &Event| matches!(event, Event::Previewed { preview, .. } if preview.link == link && preview.title == "Um gol" && preview.picture.is_some());
    let number = friends[0].room.say(Some(leo), "https://so.leo".into());
    friends[0].room.preview(number, Some(leo), preview("https://so.leo"));
    friends[1].event(shown("https://so.leo"));
    let number = friends[0].room.say(None, "https://todos.com".into());
    friends[0].room.preview(number, None, preview("https://todos.com"));
    for friend in [&mut host, &mut friends[1]] {
        friend.event(said("https://todos.com", false));
        friend.event(shown("https://todos.com"));
    }
    friends[1].event(said("https://so.leo", true));
    let leaked = host.events.iter().any(|event| matches!(event, Event::Previewed { .. }));
    assert!(!leaked, "a prévia privada chegou a mais alguém");

    // Leo cai. O que for escrito enquanto isso chega quando ele voltar, uma vez só.
    until("entregues", || friends[0].room.snapshot().undelivered.is_empty().then_some(()));
    friends[1].room.unplug(true);
    let number = friends[0].room.say(None, "cadê você?".into());
    host.event(said("cadê você?", false));
    until("queda", || (friends[1].room.snapshot().phase == Phase::Reconnecting).then_some(()));
    assert_eq!(friends[0].room.snapshot().undelivered, [(number, leo)]);
    friends[1].room.unplug(false);
    friends[1].event(said("cadê você?", false));
    until("entregue", || friends[0].room.snapshot().undelivered.is_empty().then_some(()));
    thread::sleep(Duration::from_millis(500));
    for friend in [&mut host, &mut friends[1]] {
        friend.events.extend(std::iter::from_fn(|| friend.room.poll()));
        let extra: Vec<_> =
            friend.events.iter().filter(|event| matches!(event, Event::Said { .. })).collect();
        assert!(extra.is_empty(), "{extra:?}");
    }
}

fn identity() -> Option<Arc<Identity>> {
    Identity::from_seed(&Identity::new_seed().unwrap()).map(Arc::new)
}

/// Cada mensagem leva a prova de quem a escreveu, que vale também depois da chamada.
#[test]
fn what_is_written_is_signed_by_its_author() {
    let [mine, bias, leos] = [identity(), identity(), identity()];
    let key = |identity: &Option<Arc<Identity>>| identity.as_ref().unwrap().key();
    let with =
        |identity: &Option<Arc<Identity>>| Network { identity: identity.clone(), ..network() };
    let mut ana =
        Friend::new(|sinks| Room::host("Ana", "Sala", (false, false), with(&mine), sinks).unwrap());
    let invite = ana.invite();
    let join = |name: &'static str, network: Network| {
        Friend::new(|sinks| Room::join(invite.clone(), name, (false, false), network, sinks))
    };
    let (mut bia, mut leo) = (join("Bia", with(&bias)), join("Leo", with(&leos)));
    for friend in [&ana, &bia, &leo] {
        until("provas", || {
            let people = friend.room.snapshot().people;
            let is_known = people.iter().all(|person| person.identity.is_some());
            (people.len() == 2 && is_known).then_some(())
        });
    }
    let proof_of = |event: Event| match event {
        Event::Said { proof, .. } => proof.expect("sem assinatura"),
        Event::Spoke { proof, .. } => proof,
        other => panic!("{other:?}"),
    };
    bia.room.say(None, "oi, turma".into());
    let own = proof_of(bia.event(|event| matches!(event, Event::Spoke { to: None, .. })));
    for friend in [&mut ana, &mut leo] {
        let proof = proof_of(friend.event(|event| matches!(event, Event::Said { .. })));
        assert_eq!(proof, own);
        assert!(proof.is_valid() && proof.key == key(&bias) && proof.statement.to.is_none());
    }
    bia.room.say(Some(bia.id_of("Leo")), "só você".into());
    let proof = proof_of(leo.event(|event| matches!(event, Event::Said { private: true, .. })));
    assert!(proof.is_valid() && proof.statement.to == Some(key(&leos)));
    // O endereço de cada um também é conhecido, porque a ligação é direta.
    assert!(ana.room.snapshot().people.iter().all(|person| person.address.is_some()));
}

/// Um bloqueado sai da sala e não volta. O convite dos outros continua valendo.
#[test]
fn blocked_people_stay_out() {
    let [mine, eves] = [identity(), identity()];
    let ana = Friend::new(|sinks| {
        let network = Network { identity: mine.clone(), ..network() };
        Room::host("Ana", "Sala", (false, false), network, sinks).unwrap()
    });
    let invite = ana.invite();
    let enter = |name: &'static str, identity: &Option<Arc<Identity>>| {
        let network = Network { identity: identity.clone(), ..network() };
        Friend::new(|sinks| Room::join(invite.clone(), name, (false, false), network, sinks))
    };
    let mut eve = enter("Eva", &eves);
    let bia = enter("Bia", &identity());
    ana.meets(2);
    ana.room.set_blocked(vec![eves.as_ref().unwrap().key()]);
    eve.event(|event| *event == Event::Over(End::Removed));
    for friend in [&ana, &bia] {
        friend.meets(1);
    }
    assert_eq!(ana.invite(), invite);
    let mut again = enter("Outro nome", &eves);
    again.event(|event| *event == Event::Over(End::Refused(Refusal::Denied)));
    let leo = enter("Leo", &identity());
    leo.meets(2);
}

/// Em um canal de um servidor, a senha não basta: só entram os membros. E quem clica junto cai na
/// mesma conversa.
#[test]
fn a_channel_is_only_for_its_members() {
    let people: Vec<_> = (0..4).map(|_| identity().unwrap()).collect();
    let only: Vec<_> = people[..3].iter().map(|it| it.key()).collect();
    let key = closed_room();
    let enter = |name: &'static str, identity: Option<Arc<Identity>>, only: &[PublicKey]| {
        let network = Network { identity, only: Some(only.to_vec()), ..network() };
        let about = About { keeping: Keeping::Nobody, ..About::from("voz") };
        let key = key.clone();
        Friend::new(|sinks| Room::reopen(key, about, name, (false, false), network, sinks))
    };
    let together = [("Ana", 0), ("Bia", 1), ("Leo", 2)];
    let mut inside = together.map(|(name, at)| enter(name, Some(people[at].clone()), &only));
    inside.iter().for_each(|friend| friend.meets(2));
    assert_eq!(inside.iter().filter(|friend| friend.is_host()).count(), 1);
    // Eva descobriu a senha: não entra com a identidade dela, nem sem nenhuma.
    for identity in [Some(people[3].clone()), None] {
        let mut eve = enter("Ana", identity, &only);
        eve.event(|event| *event == Event::Over(End::Refused(Refusal::Denied)));
    }
    // Deixou de ser membro: sai, mesmo que fosse quem recebia os outros.
    let gone = inside.iter().position(Friend::is_host).unwrap();
    let left: Vec<_> = only.iter().filter(|key| **key != only[gone]).copied().collect();
    for (at, friend) in inside.iter().enumerate() {
        if at != gone {
            friend.room.set_only(left.clone(), key.invite.secret.clone());
        }
    }
    for (at, friend) in inside.iter_mut().enumerate() {
        if at != gone {
            friend.event(|event| *event == Event::Over(End::Closed));
        }
    }
}

/// Quem criou a sala é reconhecido ao voltar, e só ele pode pedir a sala de volta.
#[test]
fn owner_is_recognized_and_takes_the_room_back() {
    let person = |name: &'static str, how: &dyn Fn(Network, Sinks) -> Room| {
        let seed = Identity::new_seed().unwrap();
        let identity = Identity::from_seed(&seed).map(Arc::new);
        let key = identity.as_ref().unwrap().key();
        let network = Network { identity, ..network() };
        (Friend::new(|sinks| how(network, sinks)), key, name)
    };
    let (ana, ana_key, _) = person("Ana", &|network, sinks| {
        Room::host("Ana", "Sala", (false, false), network, sinks).unwrap()
    });
    let invite = ana.invite();
    let (leo, leo_key, _) = person("Leo", &|network, sinks| {
        Room::join(invite.clone(), "Leo", (false, false), network, sinks)
    });
    // Sem chave, como nas versões antigas: entra, mas ninguém sabe quem é.
    let bia = Friend::join("Bia", &invite);
    for friend in [&ana, &leo, &bia] {
        friend.meets(2);
    }
    let identity_of = |seen_by: &Friend, name: &str| {
        let people = seen_by.room.snapshot().people;
        people.iter().find(|person| person.name == name).and_then(|person| person.identity)
    };
    until("provas", || {
        (identity_of(&ana, "Leo") == Some(leo_key)
            && identity_of(&leo, "Ana") == Some(ana_key)
            && identity_of(&bia, "Leo") == Some(leo_key))
        .then_some(())
    });
    assert_eq!(identity_of(&ana, "Bia"), None);
    assert_eq!(leo.room.snapshot().owner, Some(ana_key));

    ana.room.rename("  Toca  dos gatos ");
    ana.room.rename("   ");
    for friend in [&ana, &leo, &bia] {
        until("nome", || (friend.room.snapshot().room == "Toca dos gatos").then_some(()));
    }
    // Um convidado não manda no nome.
    bia.room.rename("Outro");

    ana.room.make_host(ana.id_of("Leo"));
    until("troca", || leo.is_host().then_some(()));
    // Quem não é o dono pede e nada acontece. O dono pede e recebe.
    bia.room.claim();
    thread::sleep(Duration::from_millis(500));
    assert!(leo.is_host());
    ana.room.claim();
    until("volta", || (ana.is_host() && !leo.is_host()).then_some(()));
    until("dono", || (bia.room.snapshot().owner == Some(ana_key)).then_some(()));
    assert_eq!(bia.room.snapshot().room, "Toca dos gatos");
}

/// Quem cria decide se os outros também podem abrir a sala outro dia.
#[test]
fn only_the_creator_reopens_when_so_decided() {
    let seed = Identity::new_seed().unwrap();
    let mine = Identity::from_seed(&seed).map(Arc::new);
    let owner = mine.as_ref().map(|identity| identity.key());
    let about = |name: &str| About { name: name.into(), owner, keeping: Keeping::Owner };
    let with_key = || Network { identity: mine.clone(), ..network() };
    let ana = Friend::new(|sinks| {
        Room::host("Ana", about("Sala"), (false, false), with_key(), sinks).unwrap()
    });
    let bia = Friend::join("Bia", &ana.invite());
    bia.meets(1);
    until("regra", || (bia.room.snapshot().keeping == Keeping::Owner).then_some(()));
    let key = ana.key();
    // No meio da chamada nada muda: a sala segue com quem ficou.
    ana.room.leave();
    until("Bia assume", || bia.is_host().then_some(()));
    assert_eq!(bia.room.snapshot().keeping, Keeping::Owner);
    bia.room.close();

    let visit = |name: &'static str| {
        Friend::new(|sinks| {
            Room::reopen(key.clone(), about("Sala"), name, (false, false), network(), sinks)
        })
    };
    let mut early = visit("Bia");
    early.event(|event| *event == Event::Over(End::Asleep));
    // Quem chega um pouco antes dela espera, e entra.
    let bia = visit("Bia");
    thread::sleep(Duration::from_secs(1));
    let ana = Friend::new(|sinks| {
        Room::reopen(key.clone(), about("Sala"), "Ana", (false, false), with_key(), sinks)
    });
    for friend in [&ana, &bia] {
        friend.meets(1);
    }
    assert!(ana.is_host() && ana.key() == key);
}

#[test]
fn an_open_room_is_seen_from_outside() {
    let ana =
        Friend::new(|sinks| Room::host("Ana", "Sala", (false, false), network(), sinks).unwrap());
    let invite = ana.invite();
    let servers = network().meeting;
    until("aberta", || (is_open(&servers, &invite.secret) == Some(true)).then_some(()));
    // Olhar não é bater: quem está na sala não percebe.
    assert!(ana.room.snapshot().people.is_empty() && ana.room.snapshot().arrivals.is_empty());
    ana.room.close();
    until("fechada", || (is_open(&servers, &invite.secret) == Some(false)).then_some(()));
    assert_eq!(is_open(&["127.0.0.1:1".to_owned()], &invite.secret), None);
}

#[test]
fn photos_reach_everyone_and_change_during_the_call() {
    let photo = |mark: u8| -> Photo {
        let mut photo = vec![mark; MOST_PHOTO];
        photo[..3].copy_from_slice(&[0xFF, 0xD8, 0xFF]);
        Some(photo.into())
    };
    let with = |photo: Photo| Network { photo, ..network() };
    let ana = Friend::new(|sinks| {
        Room::host("Ana", "Sala", (false, false), with(photo(1)), sinks).unwrap()
    });
    let invite = ana.invite();
    let join = |name: &'static str, network: Network| {
        Friend::new(|sinks| Room::join(invite.clone(), name, (false, false), network, sinks))
    };
    let (bia, leo) = (join("Bia", with(photo(2))), join("Leo", network()));
    for friend in [&ana, &bia, &leo] {
        friend.meets(2);
    }
    let sees = |friend: &Friend, name: &str, wanted: &Photo| {
        until("foto", || {
            let people = friend.room.snapshot().people;
            people.iter().any(|it| it.name == name && it.photo == *wanted).then_some(())
        });
    };
    sees(&leo, "Ana", &photo(1));
    sees(&leo, "Bia", &photo(2));
    sees(&ana, "Leo", &None);
    // Quanto cada um reduziu o próprio áudio também chega a todos, até a quem entra depois.
    bia.room.set_reduced(50);
    let late = join("Duda", network());
    for friend in [&ana, &leo, &late] {
        until("redução", || {
            let people = friend.room.snapshot().people;
            people.iter().any(|it| it.name == "Bia" && it.reduced == 50).then_some(())
        });
    }
    let motion: Photo = Some(vec![9; MOST_MOTION].into());
    leo.room.set_photo(photo(3), motion.clone());
    bia.room.set_photo(None, None);
    sees(&ana, "Leo", &photo(3));
    sees(&bia, "Leo", &photo(3));
    sees(&ana, "Bia", &None);
    // A animada chega depois, também a quem entra mais tarde, e some com a troca da foto.
    let moves = |friend: &Friend, wanted: &Photo| {
        until("foto animada", || {
            let people = friend.room.snapshot().people;
            people.iter().any(|it| it.name == "Leo" && it.motion == *wanted).then_some(())
        });
    };
    moves(&ana, &motion);
    moves(&join("Zé", network()), &motion);
    // A imagem larga do perfil vai do mesmo jeito, e trocar a foto no meio não a corta.
    let banner = Look { still: photo(7), motion: Some(vec![8; MOST_MOTION].into()) };
    leo.room.set_banner(banner.clone());
    leo.room.set_photo(photo(4), None);
    moves(&ana, &None);
    let shows = |friend: &Friend, wanted: &Look| {
        until("banner", || {
            let people = friend.room.snapshot().people;
            people.iter().any(|it| it.name == "Leo" && it.banner == *wanted).then_some(())
        });
    };
    shows(&ana, &banner);
    shows(&join("Rui", network()), &banner);
    leo.room.set_banner(Look::default());
    shows(&ana, &Look::default());
    // E o efeito em volta da foto, também com o banner mudando no meio.
    let effect = Look { still: photo(5), motion: Some(vec![6; MOST_MOTION].into()) };
    leo.room.set_effect(effect.clone());
    leo.room.set_banner(banner.clone());
    let wears = |friend: &Friend, wanted: &Look| {
        until("efeito", || {
            let people = friend.room.snapshot().people;
            people.iter().any(|it| it.name == "Leo" && it.effect == *wanted).then_some(())
        });
    };
    wears(&ana, &effect);
    shows(&ana, &banner);
    wears(&join("Ivo", network()), &effect);
    leo.room.set_effect(Look::default());
    wears(&ana, &Look::default());
}

fn person() -> Arc<Identity> {
    Arc::new(Identity::from_seed(&Identity::new_seed().unwrap()).unwrap())
}

/// Com a aprovação ligada, só espera quem o anfitrião não conhece.
#[test]
fn known_people_come_in_and_strangers_wait() {
    let [ana, bia, leo] = [person(), person(), person()];
    let me = |who: &Arc<Identity>| Network { identity: Some(who.clone()), ..network() };
    let host = Network { known: vec![bia.key()], approval: true, ..me(&ana) };
    let mut host =
        Friend::new(|sinks| Room::host("Ana", "Sala", (false, false), host, sinks).unwrap());
    let invite = host.invite();
    assert!(host.room.snapshot().approval);
    let join = |name: &'static str, network: Network| {
        let invite = invite.clone();
        Friend::new(move |sinks| Room::join(invite, name, (false, false), network, sinks))
    };
    let mut known = join("Bia", me(&bia));
    known.event(|event| *event == Event::Entered);
    host.meets(1);
    assert!(!host.events.contains(&Event::Arrived));

    let mut stranger = join("Leo", me(&leo));
    host.event(|event| *event == Event::Arrived);
    let arrival = host.room.snapshot().arrivals[0].clone();
    assert_eq!((arrival.name.as_str(), arrival.key), ("Leo", Some(leo.key())));
    host.room.decide(arrival.id, true);
    stranger.event(|event| *event == Event::Entered);
    host.meets(2);
    assert!(host.room.snapshot().people.iter().all(|person| !person.unproven));
    // Agora conhecido, volta sem esperar. Sem provar quem é, espera como qualquer um.
    host.room.set_known(vec![bia.key(), leo.key()]);
    stranger.room.leave();
    host.meets(1);
    join("Leo", me(&leo)).event(|event| *event == Event::Entered);
    let nobody = join("Leo", network());
    host.event(|event| *event == Event::Arrived);
    assert_eq!(host.room.snapshot().arrivals[0].key, None);
    drop(nobody);
}

/// Quem tem só o convite pode atender no lugar do anfitrião. Quem volta percebe antes de entrar.
#[test]
fn a_saved_room_opened_by_a_stranger_is_not_entered() {
    let [ana, bia, eve] = [person(), person(), person()];
    let open = |who: &Arc<Identity>, name: &str| {
        let network = Network { identity: Some(who.clone()), ..network() };
        let name = name.to_owned();
        Friend::new(move |sinks| Room::host(&name, "Sala", (false, false), network, sinks).unwrap())
    };
    let back = |key: &Key, known: Vec<PublicKey>| {
        let network = Network { identity: Some(bia.clone()), known, wary: true, ..network() };
        let key = key.clone();
        Friend::new(move |sinks| {
            Room::reopen(key, "Sala".into(), "Bia", (false, false), network, sinks)
        })
    };
    let host = open(&eve, "Ana");
    let key = host.key();
    let mut wary = back(&key, vec![ana.key()]);
    let end = Event::Over(End::Stranger { name: "Ana".into(), key: Some(eve.key()) });
    wary.event(|event| *event == end);
    assert!(!wary.events.contains(&Event::Entered));
    assert!(wary.room.snapshot().people.iter().all(|person| person.name == "Ana"));
    until("sair", || host.room.snapshot().people.is_empty().then_some(()));

    // Se é quem se espera, entra como sempre, e a foto e a voz chegam depois.
    let mut sure = back(&key, vec![eve.key()]);
    sure.event(|event| *event == Event::Entered);
    sure.meets(1);
    host.hears(&[&sure]);
    sure.hears(&[&host]);
}
