//! O que o registro das conversas guarda, e como ele é lido de volta.

use std::cell::Cell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bandolargo_network::{PeerId, Person, Proof, PublicKey, Stamp, hash, link, stamp};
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
    /// O servidor assinou a hora em que as primeiras `lines` linhas desta chamada já existiam.
    Stamped {
        lines: usize,
        stamp: Stamp,
    },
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
            Self::Proven(_) | Self::Stamped { .. } => None,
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
    /// Cada linha como foi escrita, sem os carimbos, na mesma ordem.
    pub lines: Vec<String>,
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

    /// O resumo antes da primeira linha, e depois de cada uma.
    fn chain(&self) -> Vec<[u8; 32]> {
        let mut chain = vec![[0; 32]];
        for line in &self.lines {
            chain.push(link(&chain[chain.len() - 1], &hash(line.as_bytes())));
        }
        chain
    }

    /// Os carimbos que conferem com as linhas de hoje: quantas cobrem, e a hora do servidor.
    pub fn stamps(&self) -> Vec<(usize, &Stamp)> {
        let chain = self.chain();
        let stamps = self.entries.iter().filter_map(|entry| match &entry.what {
            What::Stamped { lines, stamp } => Some((*lines, stamp)),
            _ => None,
        });
        let hex = |hash: &[u8; 32]| PublicKey(*hash).to_string();
        let fits = |(lines, stamp): &(usize, &Stamp)| {
            chain.get(*lines).is_some_and(|hash| hex(hash) == stamp.hash) && stamp.is_valid()
        };
        stamps.filter(fits).collect()
    }

    pub fn messages(&self) -> usize {
        let is_message = |what: &What| matches!(what, What::Said { .. } | What::File { .. });
        self.entries.iter().filter(|entry| is_message(&entry.what)).count()
    }
}

/// As chamadas em que alguém escreveu ou entrou, a mais nova primeiro. Demora: chame fora da janela.
pub fn calls(record: &Record) -> Vec<CallLog> {
    let mut all: Vec<CallLog> = Vec::new();
    for line in record.read() {
        let Ok(entry) = serde_json::from_str::<Entry>(&line) else { continue };
        let index = all.iter().rposition(|log| log.call == entry.call).unwrap_or_else(|| {
            let (entries, lines) = (Vec::new(), Vec::new());
            all.push(CallLog { call: entry.call, room: String::new(), entries, lines });
            all.len() - 1
        });
        let log = &mut all[index];
        if !matches!(entry.what, What::Stamped { .. }) {
            log.room.clone_from(&entry.room);
            log.lines.push(line);
        }
        log.entries.push(entry);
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
    /// Quem carimba. Vazio, ninguém.
    pub servers: Vec<String>,
    chain: Cell<Chain>,
}

/// O resumo de tudo o que já foi escrito nesta chamada.
#[derive(Debug, Clone, Copy, Default)]
struct Chain {
    hash: [u8; 32],
    lines: usize,
    /// Desde quando há mensagem sem carimbo.
    since: Option<Instant>,
}

/// Espera por mais mensagens antes de pedir um carimbo só para todas.
const GATHER: Duration = Duration::from_secs(600);
/// Carimbos ainda a caminho.
static ON_THE_WAY: AtomicUsize = AtomicUsize::new(0);

/// Espera os carimbos pedidos, para o programa não sair no meio.
pub fn settle(limit: Duration) {
    let until = Instant::now() + limit;
    while ON_THE_WAY.load(Ordering::SeqCst) > 0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(10));
    }
}

impl Journal {
    /// O registro de outra conversa, no mesmo lugar.
    pub fn another(&self) -> Self {
        let (record, servers) = (self.record.clone(), self.servers.clone());
        Self { record, servers, ..Self::default() }
    }

    pub fn open(servers: Vec<String>) -> Self {
        let record = Record::beside_program().ok();
        if let Some(record) = &record {
            record.forget_old(now() / 1000);
        }
        Self { record, servers, ..Self::default() }
    }

    /// Outra chamada começou.
    pub fn begin(&mut self) {
        (self.call, self.noted, self.chain) = (now(), HashMap::new(), Cell::default());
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
        let is_said = matches!(what, What::Said { .. } | What::File { .. });
        let entry = Entry { at: now(), call: self.call, room: room.to_owned(), what };
        // Sem disco, a chamada continua. O que já foi escrito fica.
        if let Ok(line) = serde_json::to_string(&entry)
            && record.write(entry.at / 1000, &line).is_ok()
        {
            let mut chain = self.chain.get();
            chain.hash = link(&chain.hash, &hash(line.as_bytes()));
            chain.lines += 1;
            if is_said {
                chain.since.get_or_insert_with(Instant::now);
            }
            self.chain.set(chain);
        }
    }

    /// Pede o carimbo das mensagens que ainda não têm. Sem pressa, junta as de dez minutos.
    pub fn stamp(&self, in_a_hurry: bool) {
        let mut chain = self.chain.get();
        let is_time = chain.since.is_some_and(|since| in_a_hurry || since.elapsed() > GATHER);
        let Some(record) = self.record.clone().filter(|_| is_time && !self.servers.is_empty())
        else {
            return;
        };
        chain.since = None;
        self.chain.set(chain);
        let (servers, call) = (self.servers.clone(), self.call);
        ON_THE_WAY.fetch_add(1, Ordering::SeqCst);
        std::thread::spawn(move || {
            if let Some(stamp) = stamp(&servers, &chain.hash) {
                let what = What::Stamped { lines: chain.lines, stamp };
                let entry = Entry { at: now(), call, room: String::new(), what };
                if let Ok(line) = serde_json::to_string(&entry) {
                    let _ = record.write(entry.at / 1000, &line);
                }
            }
            ON_THE_WAY.fetch_sub(1, Ordering::SeqCst);
        });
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
        self.stamp(true);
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
        // O resumo feito ao escrever é o mesmo de quem lê depois.
        assert_eq!((log.lines.len(), log.chain()[5]), (5, journal.chain.get().hash));
        let others = log.others();
        assert_eq!(others.last().unwrap().name, "Leozinho");
        assert_eq!(others.last().unwrap().address.as_deref(), Some("200.1.2.3:4000"));
        // Uma chamada em que ninguém apareceu não interessa.
        journal.call += 1;
        journal.note("Vazia", What::Proven(Box::new(proof())));
        assert_eq!(calls(&record).len(), 1);
        std::fs::remove_dir_all(data).unwrap();
    }

    /// Com o servidor de `meeting-point` neste computador: `BANDO_CARIMBO=127.0.0.1:8788`.
    #[test]
    #[ignore = "precisa de um servidor com a chave de verdade"]
    fn a_real_stamp_fits_and_notices_a_change() {
        let data = std::env::temp_dir().join(format!("bando-carimbo-{}", std::process::id()));
        let record = Record::at(&data);
        let servers = vec![std::env::var("BANDO_CARIMBO").expect("BANDO_CARIMBO")];
        let mut journal = Journal { record: Some(record.clone()), servers, ..Journal::default() };
        journal.begin();
        let leo = crate::ui::tests::person(PeerId(1), "Leo");
        journal.follow("Sala", std::slice::from_ref(&leo));
        journal.stamp(true);
        settle(Duration::from_secs(10));
        // Ninguém disse nada: não há o que carimbar.
        assert!(calls(&record)[0].stamps().is_empty());
        for text in ["oi", "tudo bem?"] {
            let (who, to) = (journal.who(PeerId(1)).unwrap().clone(), None);
            journal.note("Sala", What::Said { who, to, text: text.into(), proof: None });
        }
        journal.stamp(false);
        assert_eq!(calls(&record)[0].stamps().len(), 0, "ainda juntando");
        let before = record.size();
        journal.stamp(true);
        settle(Duration::from_secs(10));
        println!("um carimbo ocupa {} bytes no registro", record.size() - before);
        journal.leave("Sala");
        settle(Duration::from_secs(10));
        let mut log = calls(&record).remove(0);
        let stamps = log.stamps();
        assert_eq!((stamps.len(), stamps[0].0), (1, 3));
        assert!(stamps[0].1.at.abs_diff(now()) < 60_000);
        let about = log.others().remove(0);
        for language in bandolargo_i18n::Language::ALL {
            let page = crate::report::page(language.texts(), &log, &about, now());
            assert!(page.contains(language.texts().safety.doc_stamps));
        }
        log.lines[1] = log.lines[1].replace("oi", "outra coisa");
        assert!(log.stamps().is_empty(), "uma linha trocada");
        std::fs::remove_dir_all(data).unwrap();
    }

    fn proof() -> Proof {
        use bandolargo_network::{Content, Statement};
        let content = Content::Text("oi".into());
        let statement = Statement { at: 1, room: "Vazia".into(), number: 1, to: None, content };
        Proof { statement, key: PublicKey([7; 32]), signature: String::new() }
    }
}
