//! As conversas com amigos de outros dias, lidas do registro deste computador.

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use bandolargo_i18n::Language;
use bandolargo_network::{FileId, PeerId, PublicKey};
use bandolargo_storage::Record;

use crate::chat::{Author, FileCard, Line, MOST, MOST_FILES};
use crate::journal::{Entry, What, Who};

/// Dono dos arquivos de outros dias, de que só se sabe o nome. Nenhuma pessoa tem este número.
pub const OLD: PeerId = PeerId(2);
/// O que foi mandado junto chega ao registro em linhas separadas, em milésimos.
const TOGETHER: u64 = 2000;

/// Cada mensagem precisa de um instante só dela, para saber qual foi copiada.
static START: LazyLock<Instant> = LazyLock::new(Instant::now);

/// O que já se conversou com um amigo.
#[derive(Debug, Clone, Default)]
pub struct Past {
    pub lines: Vec<Line>,
    /// A última vez, para uma denúncia.
    pub call: u64,
}

/// Com quem foi esta conversa particular, se eu, `me`, estava nela.
fn partner(entry: &Entry, me: PublicKey) -> Option<PublicKey> {
    // Uma mensagem particular dentro de uma sala fica com a sala.
    if Language::ALL.iter().all(|language| language.texts().friends.room != entry.room) {
        return None;
    }
    let key = |who: Option<&Who>| who.and_then(|who| who.key);
    let (who, to) = entry.what.ends()?;
    match (key(Some(who))?, key(to)?) {
        (from, to) if from == me => Some(to),
        (from, to) if to == me => Some(from),
        _ => None,
    }
}

fn entries(record: &Record) -> impl Iterator<Item = Entry> {
    record.read().into_iter().filter_map(|line| serde_json::from_str(&line).ok())
}

/// As últimas mensagens com cada pessoa, até `before`, em milésimos desde 1970. Demora: chame fora
/// da janela.
pub fn recall(record: &Record, me: PublicKey, before: u64) -> HashMap<PublicKey, Past> {
    let mut all: HashMap<PublicKey, (Past, u64)> = HashMap::new();
    let mut number = 0;
    for entry in entries(record).filter(|entry| entry.at < before) {
        let Some(key) = partner(&entry, me) else { continue };
        let (who, text, file) = match entry.what {
            What::Said { who, text, .. } => (who, text, None),
            What::File { who, name, size, .. } => (who, String::new(), Some((name, size))),
            _ => continue,
        };
        number += 1;
        let author = if who.key == Some(me) { Author::Me(0) } else { Author::Peer(OLD) };
        let file = file.map(|(name, size)| FileCard {
            id: FileId { owner: Some(OLD), number },
            name,
            size,
            from: who.name.clone(),
            picture: None,
            mine: None,
            passing: false,
        });
        let (past, last) = all.entry(key).or_default();
        past.call = past.call.max(entry.call);
        let is_near = author_of(past) == Some(author) && entry.at.abs_diff(*last) < TOGETHER;
        *last = entry.at;
        let line = past.lines.last_mut().filter(|line| {
            is_near
                && !line.files.is_empty() | file.is_some()
                && (file.is_some() || line.text.is_empty())
                && line.files.len() < MOST_FILES
        });
        if let Some(line) = line {
            line.files.extend(file);
            line.text.push_str(&text);
            continue;
        }
        past.lines.push(Line {
            author,
            name: who.name,
            private: true,
            text,
            time: None,
            since: Some(entry.at / 1000),
            at: *START + Duration::from_micros(number.into()),
            files: file.into_iter().collect(),
            number: 0,
            preview: None,
            waits_for: None,
            seems_late: None,
        });
    }
    let recent = |mut past: Past| {
        let extra = past.lines.len().saturating_sub(MOST);
        past.lines.drain(..extra);
        past
    };
    all.into_iter().map(|(key, (past, _))| (key, recent(past))).collect()
}

fn author_of(past: &Past) -> Option<Author> {
    past.lines.last().map(|line| line.author)
}

/// Apaga do registro tudo o que eu, `me`, conversei em particular com `key`, com quem estava lá e
/// os endereços. Demora: chame fora da janela.
///
/// # Errors
/// Quando algum arquivo não pôde ser escrito.
pub fn erase(record: &Record, me: PublicKey, key: PublicKey) -> io::Result<()> {
    let ours = entries(record).filter(|entry| partner(entry, me) == Some(key));
    let calls: HashSet<_> = ours.map(|entry| entry.call).collect();
    record.erase(|line| {
        serde_json::from_str::<Entry>(line).is_ok_and(|entry| calls.contains(&entry.call))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn who(name: &str, key: u8) -> Who {
        Who { name: name.into(), key: Some(PublicKey([key; 32])), address: None, mine: key == 1 }
    }

    #[test]
    fn talks_with_friends_come_back_and_can_be_erased() {
        let data = std::env::temp_dir().join(format!("bando-antes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let record = Record::at(&data);
        let (me, leo, bia) = (who("Ana", 1), who("Leo", 2), who("Bia", 3));
        let private = Language::Spanish.texts().friends.room;
        let start = 1_790_000_000_000;
        let note = |at: u64, call, room: &str, what| {
            let entry = Entry { at: start + at, call, room: room.into(), what };
            record.write(entry.at / 1000, &serde_json::to_string(&entry).unwrap()).unwrap();
        };
        let said = |who: &Who, to: Option<&Who>, text: &str| What::Said {
            who: who.clone(),
            to: to.cloned(),
            text: text.into(),
            proof: None,
        };
        let file = |who: &Who, to: &Who, name: &str| What::File {
            who: who.clone(),
            to: Some(to.clone()),
            number: 1,
            name: name.into(),
            size: 10,
        };
        note(0, 1, private, What::Here(leo.clone()));
        note(1, 1, private, said(&leo, Some(&me), "bora?"));
        note(50_000, 1, private, said(&me, Some(&leo), "olha isso"));
        note(50_100, 1, private, file(&me, &leo, "a.png"));
        note(50_200, 1, private, file(&me, &leo, "b.png"));
        note(50_300, 1, private, said(&leo, Some(&me), "um"));
        note(50_400, 1, private, said(&leo, Some(&me), "dois"));
        // Na sala, em outra conta deste computador, com outra pessoa e já nesta abertura.
        note(60_000, 2, "Sala", said(&leo, Some(&me), "na sala"));
        note(61_000, 3, private, said(&leo, Some(&bia), "outra conta"));
        note(62_000, 4, private, said(&bia, Some(&me), "oi"));
        note(90_000, 5, private, said(&leo, Some(&me), "agora"));
        let all = recall(&record, PublicKey([1; 32]), start + 80_000);
        let past = &all[&PublicKey([2; 32])];
        let lines: Vec<_> =
            past.lines.iter().map(|line| (line.text.as_str(), line.files.len())).collect();
        assert_eq!(lines, [("bora?", 0), ("olha isso", 2), ("um", 0), ("dois", 0)]);
        assert_eq!((all.len(), past.call, past.lines[0].since), (2, 1, Some(start / 1000)));
        assert!(past.lines.iter().flat_map(|line| &line.files).all(FileCard::is_past));

        let before = record.read().len();
        erase(&record, PublicKey([1; 32]), PublicKey([2; 32])).unwrap();
        // As sete da conversa de antes e a de agora. O resto fica como estava.
        assert_eq!(record.read().len(), before - 8);
        let all = recall(&record, PublicKey([1; 32]), u64::MAX);
        assert_eq!(all.keys().collect::<Vec<_>>(), [&PublicKey([3; 32])]);
        std::fs::remove_dir_all(data).unwrap();
    }
}
