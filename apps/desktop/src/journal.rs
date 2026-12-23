//! O que o registro das conversas guarda, e como ele é lido de volta.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use bandolargo_network::{PeerId, Person, Proof, PublicKey};
use bandolargo_storage::Record;
use serde::{Deserialize, Serialize};

/// Uma linha do registro.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Milésimos desde 1970, no relógio deste computador.
    pub at: u64,
    /// Quando a chamada começou, que também a distingue das outras.
    pub call: u64,
    pub room: String,
    pub what: What,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum What {
    /// Está na sala, com este nome e endereço. Uma nova linha a cada mudança.
    Here(Who),
    Left(Who),
    Said {
        who: Who,
        /// Só entre quem escreveu e esta pessoa.
        to: Option<Who>,
        text: String,
        proof: Option<Box<Proof>>,
    },
    /// Um arquivo oferecido. Nunca o conteúdo.
    File {
        who: Who,
        to: Option<Who>,
        number: u32,
        name: String,
        size: u64,
    },
    /// A assinatura e o resumo de um arquivo, que só se conhecem depois.
    Proven(Box<Proof>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Who {
    pub name: String,
    /// `None` nas versões que não provam quem são.
    pub key: Option<PublicKey>,
    /// IP e porta. A operadora precisa dos dois para saber quem era.
    pub address: Option<String>,
    /// Este computador.
    pub mine: bool,
}

impl Who {
    pub fn of(person: &Person) -> Self {
        Self {
            name: person.name.clone(),
            key: person.identity,
            address: person.address.map(|address| address.to_string()),
            mine: false,
        }
    }

    /// A mesma pessoa, mesmo com outro nome ou endereço.
    pub fn is(&self, other: &Self) -> bool {
        match (self.key, other.key) {
            (Some(one), Some(two)) => one == two,
            (None, None) => self.name == other.name && self.mine == other.mine,
            _ => false,
        }
    }
}

impl What {
    /// Quem escreveu e, em particular, para quem.
    pub const fn ends(&self) -> Option<(&Who, Option<&Who>)> {
        match self {
            Self::Said { who, to, .. } | Self::File { who, to, .. } => Some((who, to.as_ref())),
            Self::Here(who) | Self::Left(who) => Some((who, None)),
            Self::Proven(_) => None,
        }
    }
}

/// Milésimos desde 1970.
pub fn now() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    u64::try_from(now.as_millis()).unwrap_or_default()
}

/// Uma chamada do registro.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallLog {
    pub call: u64,
    pub room: String,
    pub entries: Vec<Entry>,
}

impl CallLog {
    /// Os outros, na ordem em que apareceram, com o último nome de cada um.
    pub fn others(&self) -> Vec<Who> {
        let mut all: Vec<Who> = Vec::new();
        let seen = self.entries.iter().filter_map(|entry| Some(entry.what.ends()?.0));
        for who in seen.filter(|who| !who.mine) {
            match all.iter_mut().find(|known| known.is(who)) {
                Some(known) => known.name.clone_from(&who.name),
                None => all.push(who.clone()),
            }
        }
        all
    }

    pub fn messages(&self) -> usize {
        let is_message = |what: &What| matches!(what, What::Said { .. } | What::File { .. });
        self.entries.iter().filter(|entry| is_message(&entry.what)).count()
    }
}

/// As chamadas em que alguém escreveu ou entrou, a mais nova primeiro. Demora: chame fora da janela.
pub fn calls(record: &Record) -> Vec<CallLog> {
    let mut all: Vec<CallLog> = Vec::new();
    let entries = record.read();
    for entry in entries.iter().filter_map(|line| serde_json::from_str::<Entry>(line).ok()) {
        match all.iter_mut().rev().find(|log| log.call == entry.call) {
            Some(log) => {
                log.room.clone_from(&entry.room);
                log.entries.push(entry);
            }
            None => all.push(CallLog {
                call: entry.call,
                room: entry.room.clone(),
                entries: vec![entry],
            }),
        }
    }
    all.retain(|log| !log.others().is_empty());
    all.sort_by_key(|log| std::cmp::Reverse(log.call));
    all
}

/// Escreve o registro da chamada em andamento.
#[derive(Debug, Default)]
pub struct Journal {
    /// `None` quando não há onde guardar.
    pub record: Option<Record>,
    pub call: u64,
    /// O que já foi anotado de cada pessoa.
    noted: HashMap<PeerId, Who>,
}

impl Journal {
    /// O registro de outra conversa, no mesmo lugar.
    pub fn another(&self) -> Self {
        Self { record: self.record.clone(), ..Self::default() }
    }

    pub fn open() -> Self {
        let record = Record::beside_program().ok();
        if let Some(record) = &record {
            record.forget_old(now() / 1000);
        }
        Self { record, ..Self::default() }
    }

    /// Outra chamada começou.
    pub fn begin(&mut self) {
        (self.call, self.noted) = (now(), HashMap::new());
        if let Some(record) = &self.record {
            record.forget_old(self.call / 1000);
        }
    }

    /// O mesmo, uma vez só: a conversa com um amigo não tem hora marcada para começar.
    pub fn start(&mut self) {
        if self.call == 0 {
            self.begin();
        }
    }

    pub fn note(&self, room: &str, what: What) {
        let Some(record) = &self.record else { return };
        let entry = Entry { at: now(), call: self.call, room: room.to_owned(), what };
        // Sem disco, a chamada continua. O que já foi escrito fica.
        if let Ok(line) = serde_json::to_string(&entry) {
            let _ = record.write(entry.at / 1000, &line);
        }
    }

    /// Anota quem está na sala, e cada mudança de nome, chave ou endereço.
    pub fn follow(&mut self, room: &str, people: &[Person]) {
        for person in people.iter().filter(|person| person.connected) {
            let who = Who::of(person);
            if self.noted.get(&person.id) != Some(&who) {
                self.note(room, What::Here(who.clone()));
                self.noted.insert(person.id, who);
            }
        }
    }

    /// Quem é, mesmo que já não esteja na lista.
    pub fn who(&self, id: PeerId) -> Option<&Who> {
        self.noted.get(&id)
    }

    /// Acabou para todos.
    pub fn leave(&mut self, room: &str) {
        for (_, who) in std::mem::take(&mut self.noted) {
            self.note(room, What::Left(who));
        }
    }

    pub fn left(&mut self, room: &str, id: PeerId) {
        if let Some(who) = self.noted.remove(&id) {
            self.note(room, What::Left(who));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calls_come_back_whole_and_people_are_followed_by_key() {
        let data = std::env::temp_dir().join(format!("bando-diario-{}", std::process::id()));
        let record = Record::at(&data);
        let mut journal = Journal { record: Some(record.clone()), ..Journal::default() };
        journal.begin();
        let mut leo = crate::ui::tests::person(PeerId(1), "Leo");
        journal.follow("Sala", std::slice::from_ref(&leo));
        journal.follow("Sala", std::slice::from_ref(&leo));
        // Provou quem é, e depois mudou de nome.
        leo.identity = Some(PublicKey([7; 32]));
        leo.address = Some("200.1.2.3:4000".parse().unwrap());
        journal.follow("Sala", std::slice::from_ref(&leo));
        leo.name = "Leozinho".into();
        journal.follow("Sala", std::slice::from_ref(&leo));
        let (who, to) = (journal.who(PeerId(1)).unwrap().clone(), None);
        journal.note("Sala", What::Said { who, to, text: "oi".into(), proof: None });
        journal.left("Sala", PeerId(1));
        let logs = calls(&record);
        let [log] = &logs[..] else { panic!("{logs:?}") };
        assert_eq!((log.room.as_str(), log.entries.len(), log.messages()), ("Sala", 5, 1));
        let others = log.others();
        assert_eq!(others.last().unwrap().name, "Leozinho");
        assert_eq!(others.last().unwrap().address.as_deref(), Some("200.1.2.3:4000"));
        // Uma chamada em que ninguém apareceu não interessa.
        journal.call += 1;
        journal.note("Vazia", What::Proven(Box::new(proof())));
        assert_eq!(calls(&record).len(), 1);
        std::fs::remove_dir_all(data).unwrap();
    }

    fn proof() -> Proof {
        use bandolargo_network::{Content, Statement};
        let content = Content::Text("oi".into());
        let statement = Statement { at: 1, room: "Vazia".into(), number: 1, to: None, content };
        Proof { statement, key: PublicKey([7; 32]), signature: String::new() }
    }
}
