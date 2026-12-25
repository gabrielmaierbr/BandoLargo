//! Registro das conversas: um arquivo por dia, com cada linha comprimida e cifrada.
//!
//! Só este usuário, neste computador, consegue ler. O que passa do prazo é apagado sozinho.
//!
//! Cada arquivo começa com a chave dele, cifrada como as senhas. Até a 0.14.0, era cada linha que
//! o sistema cifrava: abrir seis meses assim levaria muitos segundos, e ocuparia o dobro.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use aws_lc_rs::aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey};
use base64::Engine;
use base64::engine::general_purpose::STANDARD_NO_PAD as BASE64;
use flate2::Compression;
use flate2::read::{DeflateDecoder, DeflateEncoder};

use crate::{place, secret};

const DAY: u64 = 24 * 3600;
/// Antes da chave, no começo de um arquivo.
const KEY: &str = "chave ";
/// Uma linha aberta. Uma mensagem inteira, com a prova, não chega perto disto.
const LARGEST_LINE: u64 = 1024 * 1024;

type Key = [u8; 32];

/// Quem apaga lê e escreve o arquivo inteiro: uma linha nova não pode cair no meio disso. Guarda
/// também a chave do arquivo em que se escreveu por último.
static TURN: Mutex<Option<(PathBuf, Key)>> = Mutex::new(None);

/// Enquanto existir, ninguém escreve no registro, e a chave da vez é esquecida.
pub fn hold() -> impl Drop {
    let mut turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    *turn = None;
    turn
}

/// Pasta do registro.
#[derive(Debug, Clone)]
pub struct Record(PathBuf);

fn seal(key: &Key, line: &str) -> Option<String> {
    let mut data = Vec::new();
    DeflateEncoder::new(line.as_bytes(), Compression::default()).read_to_end(&mut data).ok()?;
    let key = RandomizedNonceKey::new(&AES_256_GCM, key).ok()?;
    let nonce = key.seal_in_place_append_tag(Aad::empty(), &mut data).ok()?;
    Some(BASE64.encode([&nonce.as_ref()[..], &data].concat()))
}

fn open(key: &Key, sealed: &str) -> Option<String> {
    let data = BASE64.decode(sealed).ok()?;
    let (nonce, data) = data.split_at_checked(NONCE_LEN)?;
    let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
    let mut data = data.to_vec();
    let key = RandomizedNonceKey::new(&AES_256_GCM, key).ok()?;
    let data = key.open_in_place(nonce, Aad::empty(), &mut data).ok()?;
    let mut line = String::new();
    DeflateDecoder::new(&*data).take(LARGEST_LINE).read_to_string(&mut line).ok()?;
    Some(line)
}

/// Uma chave nova, e a linha que a guarda. Sem como cifrar, melhor não guardar do que deixar à
/// mostra.
fn new_key() -> io::Result<(Key, String)> {
    let mut key = Key::default();
    aws_lc_rs::rand::fill(&mut key).map_err(|_| io::ErrorKind::Other)?;
    let hidden = secret::protect(&BASE64.encode(key));
    if hidden.is_empty() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok((key, format!("{KEY}{hidden}\n")))
}

fn key_in(line: &str) -> Option<Key> {
    let key = BASE64.decode(secret::unprotect(line.strip_prefix(KEY)?)).ok()?;
    key.try_into().ok()
}

/// Uma linha de um arquivo.
enum Kept {
    Key,
    /// Aberta. `old` é do jeito de até a 0.14.0.
    Line {
        text: String,
        old: bool,
    },
    /// Cortada, ou de outro computador.
    Broken,
}

/// Cada linha como está no arquivo, e o que ela diz.
fn lines(content: &str) -> impl Iterator<Item = (&str, Kept)> {
    let mut key = None;
    content.lines().map(move |raw| {
        if raw.starts_with(KEY) {
            key = key_in(raw);
            return (raw, Kept::Key);
        }
        if let Some(text) = key.as_ref().and_then(|key| open(key, raw)) {
            return (raw, Kept::Line { text, old: false });
        }
        let text = secret::unprotect(raw);
        (raw, if text.is_empty() { Kept::Broken } else { Kept::Line { text, old: true } })
    })
}

fn texts(content: &str) -> Vec<String> {
    let text = |(_, kept)| if let Kept::Line { text, .. } = kept { Some(text) } else { None };
    lines(content).filter_map(text).collect()
}

/// O arquivo novo só toma o lugar do antigo inteiro.
fn replace(path: &Path, content: &str) -> io::Result<()> {
    let draft = path.with_extension("novo");
    let mut file = fs::File::create(&draft)?;
    file.write_all(content.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(draft, path)
}

/// O dia como nome de arquivo, que em ordem alfabética também está na ordem do tempo.
fn date(day: u64) -> String {
    // De dias desde 1970 para o calendário, contando a partir de 1º de março do ano 0.
    let days = day + 719_468;
    let era = days / 146_097;
    let day_of_era = days % 146_097;
    let year = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year + year / 4 - year / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    let year = year + era * 400 + u64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

impl Record {
    /// Por quantos dias cada conversa fica: seis meses, o prazo que o Marco Civil da Internet usa
    /// para registros de acesso.
    pub const DAYS: u64 = 183;

    /// `Record`, ao lado das preferências.
    pub fn open() -> io::Result<Self> {
        Ok(Self::at(&place::data().ok_or(io::ErrorKind::NotFound)?))
    }

    pub fn at(data: &Path) -> Self {
        Self(data.join("Record"))
    }

    fn files(&self) -> Vec<PathBuf> {
        let all = fs::read_dir(&self.0).into_iter().flatten().flatten().map(|file| file.path());
        let mut all: Vec<_> =
            all.filter(|path| path.extension().is_some_and(|kind| kind == "log")).collect();
        all.sort();
        all
    }

    /// Acrescenta uma linha. `now` em segundos desde 1970.
    pub fn write(&self, now: u64, line: &str) -> io::Result<()> {
        let path = self.0.join(date(now / DAY)).with_extension("log");
        let mut turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let known = turn.as_ref().filter(|(last, _)| *last == path && path.exists());
        let mut start = String::new();
        let key = if let Some((_, key)) = known {
            *key
        } else {
            let content = fs::read_to_string(&path).unwrap_or_default();
            // Uma linha cortada por uma queda de luz não pode levar a próxima.
            if !content.is_empty() && !content.ends_with('\n') {
                start.push('\n');
            }
            if let Some(key) = content.lines().rev().find_map(key_in) {
                key
            } else {
                let (key, first) = new_key()?;
                start.push_str(&first);
                key
            }
        };
        let sealed = seal(&key, line).ok_or(io::ErrorKind::PermissionDenied)?;
        fs::create_dir_all(&self.0)?;
        let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
        file.write_all(format!("{start}{sealed}\n").as_bytes())?;
        *turn = Some((path, key));
        Ok(())
    }

    /// Quanto o registro ocupa, em bytes.
    pub fn size(&self) -> u64 {
        self.files().iter().filter_map(|path| Some(fs::metadata(path).ok()?.len())).sum()
    }

    /// Todas as linhas, da mais antiga à mais nova. As estragadas ficam de fora.
    pub fn read(&self) -> Vec<String> {
        let all = self.files().into_iter().filter_map(|path| fs::read_to_string(path).ok());
        all.flat_map(|content| texts(&content)).collect()
    }

    /// Passa para o jeito de hoje o que foi escrito até a 0.14.0. Um arquivo em que algo não
    /// confere fica como está. Demora só na primeira vez.
    pub fn renew(&self) {
        for path in self.files() {
            let _ = Self::renew_file(&path);
        }
    }

    fn renew_file(path: &Path) -> io::Result<()> {
        let is_old = |content: &str| {
            lines(content).any(|(_, kept)| matches!(kept, Kept::Line { old: true, .. }))
        };
        if !is_old(&fs::read_to_string(path)?) {
            return Ok(());
        }
        let mut turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let content = fs::read_to_string(path)?;
        let (key, mut new) = new_key()?;
        for (raw, kept) in lines(&content) {
            match kept {
                Kept::Key => continue,
                Kept::Line { text, .. } => {
                    new.push_str(&seal(&key, &text).ok_or(io::ErrorKind::PermissionDenied)?);
                }
                // Não dá para abrir, mas também não é daqui que some.
                Kept::Broken => new.push_str(raw),
            }
            new.push('\n');
        }
        if texts(&new) != texts(&content) {
            return Err(io::ErrorKind::InvalidData.into());
        }
        *turn = None;
        replace(path, &new)
    }

    /// Apaga as linhas que `is_it` reconhece.
    ///
    /// # Errors
    /// Quando algum arquivo não pôde ser lido ou escrito. Os outros são apagados mesmo assim.
    pub fn erase(&self, is_it: impl Fn(&str) -> bool) -> io::Result<()> {
        let mut result = Ok(());
        for path in self.files() {
            result = result.and(Self::erase_in(&path, &is_it));
        }
        result
    }

    fn erase_in(path: &Path, is_it: impl Fn(&str) -> bool) -> io::Result<()> {
        // Abrir as linhas demora, e não impede ninguém de escrever.
        let content = fs::read_to_string(path)?;
        let is_gone = |kept: &Kept| matches!(kept, Kept::Line { text, .. } if is_it(text));
        let gone = lines(&content).filter(|(_, kept)| is_gone(kept)).map(|(raw, _)| raw);
        let gone: HashSet<_> = gone.collect();
        if gone.is_empty() {
            return Ok(());
        }
        let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let now = fs::read_to_string(path)?;
        let kept: Vec<_> = now.lines().filter(|line| !gone.contains(line)).collect();
        if kept.iter().all(|line| line.starts_with(KEY)) {
            return fs::remove_file(path);
        }
        replace(path, &(kept.join("\n") + "\n"))
    }

    /// Apaga o que passou do prazo. Um dia começado conta inteiro.
    pub fn forget_old(&self, now: u64) {
        let oldest = date((now / DAY).saturating_sub(Self::DAYS));
        for path in self.files() {
            if path.file_stem().is_some_and(|day| day < oldest.as_str()) {
                let _ = fs::remove_file(path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_follow_the_calendar() {
        for (seconds, expected) in [
            (0, "1970-01-01"),
            (951_782_400, "2000-02-29"),
            (1_798_761_599, "2026-12-31"),
            (1_798_761_600, "2027-01-01"),
        ] {
            assert_eq!(date(seconds / DAY), expected);
        }
    }

    #[test]
    fn lines_are_hidden_and_kept_for_six_months() {
        let data = std::env::temp_dir().join(format!("turma-registro-{}", std::process::id()));
        let record = Record::at(&data);
        assert!(record.read().is_empty());
        let start = 1_790_000_000;
        record.write(start, "primeira ção").unwrap();
        record.write(start + 1, "segunda").unwrap();
        record.write(start + 20 * DAY, "terceira").unwrap();
        let raw = fs::read_to_string(&record.files()[0]).unwrap();
        assert!(!raw.contains("primeira") && raw.lines().count() == 3, "a chave e as duas");
        // Uma linha cortada por uma queda de luz não leva as outras.
        fs::write(&record.files()[0], format!("{raw}00ff")).unwrap();
        assert_eq!(record.read(), ["primeira ção", "segunda", "terceira"]);
        record.write(start + 2, "quarta").unwrap();
        record.erase(|line| line == "quarta").unwrap();
        assert_eq!(record.read(), ["primeira ção", "segunda", "terceira"]);
        record.write(start + 40 * DAY, "sozinha").unwrap();
        record.erase(|line| line == "sozinha").unwrap();
        assert_eq!(record.files().len(), 2, "um dia vazio não fica");
        record.forget_old(start + Record::DAYS * DAY);
        assert_eq!(record.read().len(), 3);
        record.forget_old(start + (Record::DAYS + 1) * DAY);
        assert_eq!(record.read(), ["terceira"]);
        fs::remove_dir_all(data).unwrap();
    }

    /// O que a 0.14.0 escreveu continua aqui, menor, e o que não abre não some.
    #[test]
    fn old_files_shrink_without_losing_anything() {
        let data = std::env::temp_dir().join(format!("turma-antigo-{}", std::process::id()));
        let _ = fs::remove_dir_all(&data);
        let record = Record::at(&data);
        let start = 1_790_000_000;
        let words = |number: u32| {
            let key = "0123456789abcdef".repeat(4);
            format!(r#"{{"at":{number},"room":"Sala","who":{{"name":"Leo","key":"{key}"}}}}"#)
        };
        fs::create_dir_all(&record.0).unwrap();
        let path = record.0.join(date(start / DAY)).with_extension("log");
        let old: Vec<_> = (0..200).map(|number| secret::protect(&words(number))).collect();
        fs::write(&path, format!("{}\n00ff\n", old.join("\n"))).unwrap();
        // Uma linha nova no mesmo dia, antes de passar tudo para o jeito novo.
        record.write(start, "nova").unwrap();
        let mut all: Vec<_> = (0..200).map(words).collect();
        all.push("nova".into());
        assert_eq!(record.read(), all);
        let before = record.size();
        record.renew();
        assert_eq!(record.read(), all);
        assert!(record.size() * 2 < before, "{before} para {}", record.size());
        assert!(fs::read_to_string(&path).unwrap().contains("\n00ff\n"));
        let size = record.size();
        record.renew();
        assert_eq!(record.size(), size, "de novo, nada muda");
        record.write(start + 1, "depois").unwrap();
        all.push("depois".into());
        assert_eq!(record.read(), all);
        fs::remove_dir_all(data).unwrap();
    }
}
