//! Reconhece as pessoas de uma chamada para outra, pela chave que cada uma prova ter.

use bandolargo_network::{Person, PublicKey};
use bandolargo_storage::{Audio, Bond, Friend, KnownPerson};

/// Quem acabou de provar quem é.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Meeting {
    Known,
    New,
    /// Usa o nome de alguém conhecido, com outra chave: outro computador, ou outra pessoa.
    SameName,
}

fn find<'a>(people: &'a [KnownPerson], person: &Person) -> Option<&'a KnownPerson> {
    let key = person.identity?.to_string();
    people.iter().find(|known| known.key == key)
}

/// Guarda, ou atualiza, quem provou quem é. `now` em segundos desde 1970.
pub fn meet(
    people: &mut Vec<KnownPerson>,
    person: &Person,
    audio: &Audio,
    now: u64,
) -> Option<Meeting> {
    let key = person.identity?.to_string();
    let same = |name: &str| name.to_lowercase() == person.name.to_lowercase();
    let old = people.iter().position(|known| known.key == key).map(|index| people.remove(index));
    let meeting = match &old {
        Some(_) => Meeting::Known,
        None if people.iter().any(|known| same(&known.name)) => Meeting::SameName,
        None => Meeting::New,
    };
    // O volume que valia para o apelido passa a ser da pessoa.
    let blocked = old.as_ref().is_some_and(|known| known.blocked);
    let checked = old.as_ref().is_some_and(|known| known.checked);
    let silenced = old.as_ref().is_some_and(|known| known.silenced);
    let volume = old.map_or_else(|| audio.volume_of(&person.name), |known| known.volume);
    let name = person.name.clone();
    people.insert(0, KnownPerson { key, name, last: now, volume, blocked, silenced, checked });
    // Um bloqueio não some com o tempo, nem conhecendo muita gente.
    let mut room = KnownPerson::MOST;
    people.retain(|known| {
        room = room.saturating_sub(usize::from(!known.blocked));
        known.blocked || room > 0
    });
    Some(meeting)
}

pub fn is_blocked(people: &[KnownPerson], person: &Person) -> bool {
    find(people, person).is_some_and(|known| known.blocked)
}

/// Se eu a silenciei, só para mim. Bloqueada é outra coisa.
pub fn is_silenced(people: &[KnownPerson], key: PublicKey) -> bool {
    let key = key.to_string();
    let known = people.iter().find(|known| known.key == key && !known.blocked);
    known.is_some_and(|known| known.silenced || known.volume == 0)
}

pub fn is_checked(people: &[KnownPerson], key: PublicKey) -> bool {
    let key = key.to_string();
    people.iter().any(|known| known.checked && known.key == key)
}

pub fn set_checked(people: &mut [KnownPerson], key: PublicKey, on: bool) {
    let key = key.to_string();
    if let Some(known) = people.iter_mut().find(|known| known.key == key) {
        known.checked = on;
    }
}

/// Quem entra nas minhas salas sem esperar: os amigos e quem já esteve comigo em uma chamada.
pub fn known(people: &[KnownPerson], friends: &[Friend]) -> Vec<PublicKey> {
    let blocked = blocked(people);
    let people = people.iter().map(|known| &known.key);
    let friends = friends.iter().filter(|it| it.bond == Bond::Friends).map(|it| &it.key);
    let mut all: Vec<PublicKey> =
        people.chain(friends).filter_map(|key| key.parse().ok()).collect();
    all.retain(|key| blocked.iter().all(|(blocked, _)| blocked != key));
    all
}

/// Usa o nome de alguém que conheço, sem provar que é essa pessoa.
pub fn is_namesake(
    people: &[KnownPerson],
    friends: &[Friend],
    name: &str,
    key: Option<PublicKey>,
) -> bool {
    let (name, key) = (name.to_lowercase(), key.map(|key| key.to_string()));
    let people = people.iter().map(|known| (&known.name, &known.key));
    let friends = friends.iter().map(|friend| (&friend.name, &friend.key));
    let mut same =
        people.chain(friends).filter(|(known, _)| known.to_lowercase() == name).peekable();
    same.peek().is_some() && same.all(|(_, known)| Some(known) != key.as_ref())
}

/// As chaves de quem está bloqueado, com o último nome.
pub fn blocked(people: &[KnownPerson]) -> Vec<(PublicKey, String)> {
    let blocked = people.iter().filter(|known| known.blocked);
    blocked.filter_map(|known| Some((known.key.parse().ok()?, known.name.clone()))).collect()
}

/// `now` em segundos desde 1970. Quem ainda não era conhecido passa a ser.
pub fn set_blocked(
    people: &mut Vec<KnownPerson>,
    (key, name): (PublicKey, &str),
    on: bool,
    now: u64,
) {
    let key = key.to_string();
    if let Some(known) = people.iter_mut().find(|known| known.key == key) {
        known.blocked = on;
    } else if on {
        let (name, usual) = (name.to_owned(), KnownPerson::default());
        people.insert(0, KnownPerson { key, name, last: now, blocked: true, ..usual });
    }
}

pub fn volume_of(people: &[KnownPerson], audio: &Audio, person: &Person) -> u16 {
    find(people, person)
        .map_or_else(
            || audio.volume_of(&person.name),
            |known| if known.silenced { 0 } else { known.volume },
        )
        .min(audio.limit())
}

pub fn set_volume_of(people: &mut [KnownPerson], audio: &mut Audio, person: &Person, volume: u16) {
    let key = person.identity.map(|key| key.to_string());
    match people.iter_mut().find(|known| Some(&known.key) == key.as_ref()) {
        Some(known) => (known.volume, known.silenced) = (volume, false),
        None => audio.set_volume_of(&person.name, volume),
    }
}

/// Deixa de ouvir esta pessoa, ou volta a ouvir no volume de antes.
pub fn silence(people: &mut [KnownPerson], audio: &mut Audio, person: &Person, on: bool) {
    let key = person.identity.map(|key| key.to_string());
    match people.iter_mut().find(|known| Some(&known.key) == key.as_ref()) {
        Some(known) => {
            known.silenced = on;
            // Quem já estava em zero pela barra volta ao normal.
            if !on && known.volume == 0 {
                known.volume = 100;
            }
        }
        None => audio.set_volume_of(&person.name, if on { 0 } else { 100 }),
    }
}

#[cfg(test)]
mod tests {
    use bandolargo_network::PeerId;

    use super::*;

    #[test]
    fn blocks_outlive_every_new_friend() {
        let person = |key: [u8; 2]| Person {
            identity: Some(PublicKey(std::array::from_fn(|at| key[at % 2]))),
            ..crate::ui::tests::person(PeerId(1), "Eva")
        };
        let (mut people, audio) = (Vec::new(), Audio::default());
        let eve = person([255, 255]);
        meet(&mut people, &eve, &audio, 1);
        set_blocked(&mut people, (eve.identity.unwrap(), "Eva"), true, 1);
        for number in 0..=250 {
            meet(&mut people, &person([number, 1]), &audio, 2);
        }
        assert!(is_blocked(&people, &eve) && people.len() <= KnownPerson::MOST + 1);
        assert_eq!(blocked(&people), [(eve.identity.unwrap(), "Eva".to_owned())]);
        // De volta, continua bloqueada até a pessoa decidir o contrário.
        meet(&mut people, &eve, &audio, 3);
        assert!(is_blocked(&people, &eve));
        set_blocked(&mut people, (eve.identity.unwrap(), ""), false, 4);
        assert!(!is_blocked(&people, &eve) && blocked(&people).is_empty());
    }

    /// Silenciar não perde o volume escolhido, e mexer na barra volta a ouvir.
    #[test]
    fn silence_keeps_the_chosen_volume() {
        let leo = Person {
            identity: Some(PublicKey([4; 32])),
            ..crate::ui::tests::person(PeerId(1), "Leo")
        };
        let (mut people, mut audio) = (Vec::new(), Audio::default());
        meet(&mut people, &leo, &audio, 1);
        set_volume_of(&mut people, &mut audio, &leo, 140);
        silence(&mut people, &mut audio, &leo, true);
        assert_eq!(volume_of(&people, &audio, &leo), 0);
        meet(&mut people, &leo, &audio, 2);
        assert_eq!(volume_of(&people, &audio, &leo), 0, "na próxima chamada também");
        silence(&mut people, &mut audio, &leo, false);
        assert_eq!(volume_of(&people, &audio, &leo), 140);
        silence(&mut people, &mut audio, &leo, true);
        set_volume_of(&mut people, &mut audio, &leo, 60);
        assert_eq!(volume_of(&people, &audio, &leo), 60);
        // Sem provar quem é, vale o apelido.
        let nobody = crate::ui::tests::person(PeerId(2), "Eva");
        silence(&mut people, &mut audio, &nobody, true);
        assert_eq!(volume_of(&people, &audio, &nobody), 0);
        silence(&mut people, &mut audio, &nobody, false);
        assert_eq!(volume_of(&people, &audio, &nobody), 100);
    }

    #[test]
    fn friends_and_people_i_met_are_known_unless_blocked() {
        let key = |number: u8| PublicKey([number; 32]);
        let person = |number, name: &str, blocked| KnownPerson {
            key: key(number).to_string(),
            name: name.into(),
            blocked,
            ..KnownPerson::default()
        };
        let friend = |number, name: &str, bond| Friend {
            key: key(number).to_string(),
            name: name.into(),
            bond,
            ..Friend::default()
        };
        let mut people = vec![person(1, "Leo", false), person(2, "Eva", true)];
        let friends = [friend(3, "Bia", Bond::Friends), friend(4, "Zé", Bond::Wants)];
        assert_eq!(known(&people, &friends), [key(1), key(3)]);
        let looks = |name, key| is_namesake(&people, &friends, name, key);
        assert!(looks("LEO", Some(key(9))) && looks("bia", None));
        assert!(!looks("Leo", Some(key(1))) && !looks("Ana", None));
        // A marca de conferido fica com a pessoa quando ela volta com outro nome.
        set_checked(&mut people, key(1), true);
        let back =
            Person { identity: Some(key(1)), ..crate::ui::tests::person(PeerId(1), "Leozinho") };
        meet(&mut people, &back, &Audio::default(), 5);
        assert!(is_checked(&people, key(1)) && !is_checked(&people, key(2)));
    }

    #[test]
    fn people_are_recognized_by_key_and_not_by_name() {
        let person = |name: &str, key: Option<u8>| Person {
            identity: key.map(|key| PublicKey([key; 32])),
            ..crate::ui::tests::person(PeerId(1), name)
        };
        let (mut people, mut audio) = (Vec::new(), Audio::default());
        audio.set_volume_of("Leo", 150);
        let leo = person("Leo", Some(1));
        assert_eq!(meet(&mut people, &leo, &audio, 1), Some(Meeting::New));
        assert_eq!(volume_of(&people, &audio, &leo), 150);
        // Mudou de apelido e continua sendo ele, no volume dele.
        let renamed = person("Leozinho", Some(1));
        assert_eq!(meet(&mut people, &renamed, &audio, 2), Some(Meeting::Known));
        assert_eq!(volume_of(&people, &audio, &renamed), 150);
        let other = person("leozinho", Some(2));
        assert_eq!(meet(&mut people, &other, &audio, 3), Some(Meeting::SameName));
        set_volume_of(&mut people, &mut audio, &other, 60);
        assert_eq!(volume_of(&people, &audio, &other), 60);
        assert_eq!(volume_of(&people, &audio, &renamed), 150);
        // Versões antigas não provam nada: vale o apelido, como antes.
        let old = person("Bia", None);
        assert_eq!(meet(&mut people, &old, &audio, 4), None);
        set_volume_of(&mut people, &mut audio, &old, 70);
        assert_eq!((volume_of(&people, &audio, &old), people.len()), (70, 2));
    }
}
