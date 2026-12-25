//! Amigos que se acham pelo ID, com um ponto de encontro neste computador.

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use bandolargo_meeting_point::Server;
use bandolargo_network::{
    Book, Contact, End, Event, FriendEvent, Friends, Identity, Invite, Linked, Network, Pair,
    PublicKey, Room, Roster, Rosters, code,
};

struct Friend {
    identity: Arc<Identity>,
    linked: Option<Arc<Linked>>,
    rosters: Rosters,
    unlinked: Option<Roster>,
    elsewhere: bool,
    name: &'static str,
    servers: Vec<String>,
    desk: Option<Friends>,
    book: Book,
    wants: Vec<Contact>,
    delivered: Vec<String>,
    room: Option<(PublicKey, u64, Room)>,
    links: usize,
    said: Vec<String>,
    ends: Vec<End>,
    called: Option<(Invite, String)>,
    ringing: bool,
}

impl Friend {
    fn new(name: &'static str, servers: &[&Server]) -> Self {
        let identity = Identity::from_seed(&Identity::new_seed().unwrap()).unwrap();
        let mut friend = Self {
            identity: Arc::new(identity),
            linked: None,
            rosters: Rosters::default(),
            unlinked: None,
            elsewhere: false,
            name,
            servers: match std::env::var("BANDO_MEETING") {
                // O de verdade, rodando neste computador.
                Ok(real) => vec![real],
                Err(_) => servers.iter().map(|server| server.address.clone()).collect(),
            },
            desk: None,
            book: Book::default(),
            wants: Vec::new(),
            delivered: Vec::new(),
            room: None,
            links: 0,
            said: Vec::new(),
            ends: Vec::new(),
            called: None,
            ringing: false,
        };
        friend.open();
        friend
    }

    fn open(&mut self) {
        let network = Network {
            identity: Some(self.identity.clone()),
            linked: self.linked.clone(),
            rosters: self.rosters.clone(),
            meeting: self.servers.clone(),
            ..Network::default()
        };
        self.desk = Friends::open(self.name, network, self.book.clone());
    }

    /// Fecha o programa. `crash` sem se despedir.
    fn quit(&mut self, crash: bool) {
        self.desk = None;
        if let Some((.., room)) = self.room.take() {
            if crash { room.crash() } else { room.leave() }
        }
    }

    fn code(&self) -> String {
        code(self.identity.key())
    }

    fn ask(&mut self, other: &Self) {
        self.book.asked.push(other.code());
        self.desk.as_ref().unwrap().set_book(self.book.clone());
    }

    fn befriend(&mut self, contact: &Contact) {
        self.book.asked.retain(|asked| *asked != code(contact.key));
        self.book.friends.push((contact.key, contact.mailbox));
        self.desk.as_ref().unwrap().set_book(self.book.clone());
    }

    fn follow(&mut self) {
        while let Some(event) = self.desk.as_ref().and_then(Friends::poll) {
            match event {
                FriendEvent::Wants(contact) => self.wants.push(contact),
                FriendEvent::Accepted(contact) => self.befriend(&contact),
                FriendEvent::Delivered(code) => self.delivered.push(code),
                FriendEvent::Elsewhere(on) => self.elsewhere = on,
                FriendEvent::Linked { key, link, room } => {
                    self.links += 1;
                    self.room = Some((key, link, room));
                }
            }
        }
        while let Some((key, link, room)) = &self.room {
            match room.poll() {
                Some(Event::Said { text, proof, .. }) => {
                    assert!(proof.unwrap().is_valid());
                    self.said.push(text);
                }
                Some(Event::Called { invite, room }) => self.called = Some((invite, room)),
                Some(Event::Ringing) => self.ringing = true,
                Some(Event::Listed(key, roster)) => {
                    self.rosters.insert(key, *roster);
                    let desk = self.desk.as_ref().unwrap();
                    desk.set_links(self.linked.clone(), self.rosters.clone());
                }
                Some(Event::Unlinked(roster)) => self.unlinked = Some(*roster),
                Some(Event::Over(end)) => {
                    let farewell = end == End::Closed;
                    self.desk.as_ref().unwrap().ended(*key, *link, true, farewell);
                    self.ends.push(end);
                    self.room = None;
                }
                Some(_) => {}
                None => return,
            }
        }
    }

    /// Ligado a `other`, que provou quem é.
    fn sees(&self, other: &Self) -> bool {
        self.room.as_ref().is_some_and(|(.., room)| {
            let people = room.snapshot().people;
            people.iter().any(|it| it.connected && it.identity == Some(other.identity.key()))
        })
    }

    fn say(&self, text: &str) {
        self.room.as_ref().unwrap().2.say(None, text.into());
    }
}

fn until(all: &mut [&mut Friend], what: &str, done: impl Fn(&[&mut Friend]) -> bool) {
    let limit = Instant::now() + Duration::from_secs(25);
    loop {
        all.iter_mut().for_each(|friend| friend.follow());
        if done(all) {
            return;
        }
        let state: Vec<_> = all.iter().map(|it| (it.name, it.links, &it.ends)).collect();
        assert!(Instant::now() < limit, "não aconteceu: {what} {state:?}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn together(all: &[&mut Friend]) -> bool {
    all[0].sees(all[1]) && all[1].sees(all[0])
}

/// Amigos, os dois com o programa aberto.
fn pair(servers: &[&Server]) -> (Friend, Friend) {
    let (mut ana, mut leo) = (Friend::new("Ana", servers), Friend::new("Leo", servers));
    ana.ask(&leo);
    until(&mut [&mut ana, &mut leo], "pedido", |it| !it[1].wants.is_empty());
    let contact = leo.wants.remove(0);
    assert_eq!((contact.key, contact.name.as_str()), (ana.identity.key(), "Ana"));
    until(&mut [&mut ana, &mut leo], "entregue", |it| it[0].delivered == [it[1].code()]);
    leo.befriend(&contact);
    until(&mut [&mut ana, &mut leo], "ligados", together);
    assert_eq!(ana.book.friends[0].0, leo.identity.key());
    (ana, leo)
}

#[test]
fn friends_meet_by_code_and_talk() {
    let server = Server::start();
    let (mut ana, mut leo) = pair(&[&server]);
    ana.say("oi, Leo");
    leo.say("oi, Ana");
    until(&mut [&mut ana, &mut leo], "conversa", |it| {
        it[0].said == ["oi, Ana"] && it[1].said == ["oi, Leo"]
    });
    // Leo sai e volta: Ana percebe na hora, e os dois se ligam de novo sozinhos.
    leo.quit(false);
    until(&mut [&mut ana], "despedida", |it| it[0].ends == [End::Closed]);
    leo.open();
    until(&mut [&mut ana, &mut leo], "de volta", together);
    // O programa de um some sem avisar, e abre outra vez na mesma hora. Vale para os dois lados: só
    // um deles começa a ligação.
    leo.quit(true);
    leo.open();
    until(&mut [&mut ana, &mut leo], "depois da queda de Leo", together);
    ana.quit(true);
    ana.open();
    until(&mut [&mut ana, &mut leo], "depois da queda", together);
    ana.say("voltei");
    until(&mut [&mut ana, &mut leo], "conversa nova", |it| {
        it[1].said.last().is_some_and(|it| it == "voltei")
    });
}

/// Ana usa a conta em dois computadores. Leo a reconhece nos dois, até ela desvincular um.
#[test]
fn an_unlinked_computer_is_nobody_to_the_friends() {
    let server = Server::start();
    let seed = Identity::new_seed().unwrap();
    let account = Pair::from_seed(seed).unwrap();
    let [keeper, desktop, laptop] = [(); 3].map(|()| Pair::random().unwrap());
    let roster = |version, all: &[&Pair]| {
        Roster::new(&account, &keeper, version, all.iter().map(|it| it.public()).collect())
    };
    let (both, one) = (roster(1, &[&desktop, &laptop]), roster(2, &[&desktop]));
    let desktop_seed = desktop.seed();
    let on = |device, roster: &Roster| Some(Arc::new(Linked { device, roster: roster.clone() }));

    let mut leo = Friend::new("Leo", &[&server]);
    let mut main = Friend::new("Ana", &[&server]);
    main.quit(false);
    main.identity = Arc::new(Identity::from_seed(&seed).unwrap());
    main.linked = on(desktop, &both);
    main.open();
    main.ask(&leo);
    until(&mut [&mut main, &mut leo], "pedido", |it| !it[1].wants.is_empty());
    let contact = leo.wants.remove(0);
    leo.befriend(&contact);
    until(&mut [&mut main, &mut leo], "ligados", together);
    assert_eq!(leo.rosters.get(&account.public()), Some(&both));

    // Abre o outro: ele passa a atender, e o primeiro fica sabendo.
    let mut other = Friend::new("Ana", &[&server]);
    other.quit(false);
    (other.identity, other.linked) = (main.identity.clone(), on(laptop, &both));
    other.book.clone_from(&main.book);
    other.open();
    until(&mut [&mut other, &mut leo, &mut main], "no outro", |it| together(it) && it[2].elsewhere);
    // E o primeiro pode tomar de volta.
    main.desk.as_ref().unwrap().claim();
    until(&mut [&mut main, &mut leo, &mut other], "de volta", |it| {
        together(it) && it[2].elsewhere && !it[0].elsewhere
    });

    // Desvincula o outro, com Leo por perto.
    main.linked = on(Pair::from_seed(desktop_seed).unwrap(), &one);
    let (linked, rosters) = (main.linked.clone(), Rosters::default());
    main.desk.as_ref().unwrap().set_links(linked.clone(), rosters.clone());
    main.room.as_ref().unwrap().2.set_links(linked, rosters);
    until(&mut [&mut main, &mut leo], "a lista nova", |it| {
        it[1].rosters.get(&account.public()) == Some(&one)
    });
    assert!(together(&[&mut main, &mut leo]) && main.unlinked.is_none());
    main.quit(false);
    until(&mut [&mut leo], "despedida", |it| it[0].room.is_none());
    // O que ficou de fora ainda tem a chave da conta, mas Leo não o aceita, e ele fica sabendo.
    other.desk.as_ref().unwrap().claim();
    until(&mut [&mut other, &mut leo], "recusado", |it| {
        assert!(!it[1].sees(it[0]), "aceitou quem ficou de fora");
        it[0].unlinked.as_ref() == Some(&one)
    });
    // Nem fingindo ser de uma versão que não conhece a lista, e nem abrindo de novo.
    other.quit(false);
    (other.linked, other.unlinked) = (None, None);
    other.open();
    until(&mut [&mut other, &mut leo], "recusado sem lista", |it| {
        assert!(!it[1].sees(it[0]), "aceitou quem calou");
        it[0].unlinked.is_some()
    });
    other.quit(false);
    main.open();
    until(&mut [&mut main, &mut leo], "o principal continua", together);
}

/// O pedido espera por quem está fora, chega uma vez só, e a resposta também.
#[test]
fn a_request_waits_for_whoever_is_away() {
    let (first, second) = (Server::start(), Server::start());
    let (mut ana, mut leo) =
        (Friend::new("Ana", &[&first, &second]), Friend::new("Leo", &[&first, &second]));
    leo.quit(false);
    thread::sleep(Duration::from_millis(500));
    ana.ask(&leo);
    until(&mut [&mut ana], "à espera", |it| it[0].delivered.len() == 1);
    // Insistir, abrindo de novo, não faz chegar dois.
    ana.quit(false);
    ana.open();
    until(&mut [&mut ana], "de novo", |it| it[0].delivered.len() == 2);
    ana.quit(false);
    // Os dois nunca estiveram abertos juntos.
    leo.open();
    until(&mut [&mut leo], "chegou", |it| !it[0].wants.is_empty());
    for _ in 0..100 {
        leo.follow();
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(leo.wants.len(), 1);
    let contact = leo.wants.remove(0);
    assert_eq!((contact.key, contact.name.as_str()), (ana.identity.key(), "Ana"));
    // Já entregue, não volta a cada vez que ele abre.
    leo.quit(false);
    leo.open();
    for _ in 0..150 {
        leo.follow();
        thread::sleep(Duration::from_millis(10));
    }
    assert!(leo.wants.is_empty());
    leo.befriend(&contact);
    ana.open();
    until(&mut [&mut ana, &mut leo], "ligados", together);
}

#[test]
fn a_request_given_up_never_arrives() {
    let server = Server::start();
    let (mut ana, mut leo) = (Friend::new("Ana", &[&server]), Friend::new("Leo", &[&server]));
    leo.quit(false);
    thread::sleep(Duration::from_millis(500));
    ana.ask(&leo);
    until(&mut [&mut ana], "à espera", |it| it[0].delivered.len() == 1);
    ana.book.asked.clear();
    ana.desk.as_ref().unwrap().set_book(ana.book.clone());
    thread::sleep(Duration::from_secs(1));
    leo.open();
    for _ in 0..200 {
        leo.follow();
        thread::sleep(Duration::from_millis(10));
    }
    assert!(leo.wants.is_empty());
}

#[test]
fn a_friend_is_called_to_a_room() {
    let server = Server::start();
    let (mut ana, mut leo) = pair(&[&server]);
    let invite = Invite { server: Some("x".into()), ..Invite::new(Vec::new()).unwrap() };
    ana.room.as_ref().unwrap().2.call(&invite, "Toca");
    until(&mut [&mut ana, &mut leo], "chamado", |it| {
        it[1].called.as_ref().is_some_and(|(got, room)| *got == invite && room == "Toca")
            && it[0].ringing
    });
}

#[test]
fn a_short_cut_does_not_end_the_talk() {
    let server = Server::start();
    let (mut ana, mut leo) = pair(&[&server]);
    let links = (ana.links, leo.links);
    let gone = |it: &[&mut Friend]| !it[0].sees(it[1]) && !it[1].sees(it[0]);
    leo.room.as_ref().unwrap().2.unplug(true);
    until(&mut [&mut ana, &mut leo], "sem rede", gone);
    ana.say("chegou?");
    leo.room.as_ref().unwrap().2.unplug(false);
    until(&mut [&mut ana, &mut leo], "rede de volta", together);
    until(&mut [&mut ana, &mut leo], "guardada", |it| it[1].said == ["chegou?"]);
    assert_eq!((ana.links, leo.links), links, "trocou de conversa");
}

#[test]
fn whoever_opens_later_finds_the_other() {
    let (first, second) = (Server::start(), Server::start());
    let (mut ana, mut leo) = pair(&[&first, &second]);
    // Os dois fecham. Quem abre primeiro espera, seja quem for.
    for ana_first in [true, false] {
        ana.quit(false);
        leo.quit(false);
        let (early, late) = if ana_first { (&mut ana, &mut leo) } else { (&mut leo, &mut ana) };
        early.open();
        thread::sleep(Duration::from_millis(700));
        early.follow();
        late.open();
        until(&mut [early, late], "acharam-se", together);
    }
    // Os dois ao mesmo tempo também, sem ficar trocando de conversa.
    ana.quit(false);
    leo.quit(false);
    (ana.links, leo.links) = (0, 0);
    ana.open();
    leo.open();
    until(&mut [&mut ana, &mut leo], "juntos", together);
    for _ in 0..100 {
        ana.follow();
        leo.follow();
        thread::sleep(Duration::from_millis(10));
    }
    assert!(together(&[&mut ana, &mut leo]) && ana.links <= 2 && leo.links <= 2);
}

#[test]
fn strangers_and_blocked_people_get_nothing() {
    let server = Server::start();
    let (mut ana, mut leo) = pair(&[&server]);
    let mut eve = Friend::new("Ana", &[&server]);
    // Eva se diz amiga de Leo sem ele saber. Ninguém atende.
    let leo_mailbox = ana.book.friends[0].1;
    eve.befriend(&Contact { key: leo.identity.key(), mailbox: leo_mailbox, name: "Leo".into() });
    // Bloqueada, nem o pedido dela aparece.
    leo.book.blocked.push(eve.identity.key());
    leo.desk.as_ref().unwrap().set_book(leo.book.clone());
    let mut fan = Friend::new("Fã", &[&server]);
    fan.ask(&leo);
    until(&mut [&mut leo, &mut fan], "pedido de fã", |it| it[0].wants.len() == 1);
    eve.book.friends.clear();
    eve.ask(&leo);
    until(&mut [&mut eve, &mut leo], "a resposta é a mesma", |it| it[0].delivered.len() == 1);
    leo.follow();
    assert!(leo.wants.len() == 1 && leo.wants[0].name == "Fã");
    assert!(!eve.sees(&leo) && ana.sees(&leo) && leo.sees(&ana));
    // Leo tira Ana da lista: a conversa acaba, e ela não consegue outra.
    leo.book.friends.clear();
    leo.desk.as_ref().unwrap().set_book(leo.book.clone());
    leo.room = None;
    until(&mut [&mut ana, &mut leo], "acabou", |it| it[0].ends == [End::Closed]);
    ana.quit(false);
    ana.open();
    for _ in 0..150 {
        ana.follow();
        leo.follow();
        thread::sleep(Duration::from_millis(10));
    }
    assert!(ana.room.is_none() && leo.room.is_none());
}
