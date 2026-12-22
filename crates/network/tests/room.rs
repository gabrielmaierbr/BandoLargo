//! Salas de verdade neste computador, com voz de mentira.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use bandolargo_network::{End, Event, Invite, PeerId, Phase, Refusal, Room, Sinks, VoiceSink};

type Heard = Arc<Mutex<HashMap<PeerId, Vec<u8>>>>;

struct Ear(PeerId, Heard);

impl VoiceSink for Ear {
    fn play(&mut self, _: u64, packet: &[u8], _: u64) -> u32 {
        self.1.lock().unwrap().insert(self.0, packet.to_vec());
        0
    }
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
        Self::new(|sinks| Room::host("Ana", "Sala", (false, false), sinks).unwrap())
    }

    fn join(name: &str, invite: &Invite) -> Self {
        Self::new(|sinks| Room::join(invite.clone(), name, (false, false), sinks))
    }

    fn invite(&self) -> Invite {
        until("convite", || self.room.snapshot().invite)
    }

    fn event(&mut self, wanted: impl Fn(&Event) -> bool) -> Event {
        until("evento", || {
            self.events.extend(std::iter::from_fn(|| self.room.poll()));
            self.events.iter().position(&wanted).map(|index| self.events.remove(index))
        })
    }

    /// Espera a conexão direta com `count` pessoas.
    fn meets(&self, count: usize) {
        until("conexões", || {
            let people = self.room.snapshot().people;
            (people.len() == count && people.iter().all(|person| person.connected)).then_some(())
        });
    }
}

fn until<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let limit = Instant::now() + Duration::from_secs(12);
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
            friend.room.voice().send(bandolargo_clock::now(), &[index as u8; 40]);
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
    host.room.leave();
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

#[test]
fn nobody_at_the_address() {
    let mut invite = Friend::host().invite();
    invite.address.set_port(9);
    let mut lost = Friend::join("Bia", &invite);
    lost.event(|event| *event == Event::Over(End::Unreachable));
}

#[test]
fn leaving_frees_the_port() {
    let host = Friend::host();
    let port = host.invite().address.port();
    host.room.leave();
    until("porta livre", || std::net::TcpListener::bind(("0.0.0.0", port)).ok());
}
