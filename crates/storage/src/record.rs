//! Registro das conversas: um arquivo por dia, com cada linha cifrada como as senhas.
//!
//! Só este usuário, neste computador, consegue ler. O que passa do prazo é apagado sozinho.

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use crate::{place, secret};

const DAY: u64 = 24 * 3600;

/// Quem apaga lê e escreve o arquivo inteiro: uma linha nova não pode cair no meio disso.
static TURN: Mutex<()> = Mutex::new(());

/// Pasta do registro.
#[derive(Debug, Clone)]
pub struct Record(PathBuf);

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
        let sealed = secret::protect(line);
        if sealed.is_empty() {
            // Sem como cifrar, melhor não guardar do que deixar à mostra.
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        fs::create_dir_all(&self.0)?;
        let path = self.0.join(date(now / DAY)).with_extension("log");
        let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let mut file = OpenOptions::new().create(true).append(true).open(path)?;
        file.write_all(format!("{sealed}\n").as_bytes())
    }

    /// Quanto o registro ocupa, em bytes.
    pub fn size(&self) -> u64 {
        self.files().iter().filter_map(|path| Some(fs::metadata(path).ok()?.len())).sum()
    }

    /// Todas as linhas, da mais antiga à mais nova. As estragadas ficam de fora.
    pub fn read(&self) -> Vec<String> {
        let texts = self.files().into_iter().filter_map(|path| fs::read_to_string(path).ok());
        let lines = texts.flat_map(|text| text.lines().map(secret::unprotect).collect::<Vec<_>>());
        lines.filter(|line| !line.is_empty()).collect()
    }

    /// Apaga as linhas que `is_it` reconhece. O arquivo novo só toma o lugar do antigo inteiro.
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
        let text = fs::read_to_string(path)?;
        let gone: HashSet<_> =
            text.lines().filter(|line| is_it(&secret::unprotect(line))).collect();
        if gone.is_empty() {
            return Ok(());
        }
        let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let now = fs::read_to_string(path)?;
        let kept: Vec<_> = now.lines().filter(|line| !gone.contains(line)).collect();
        if kept.is_empty() {
            return fs::remove_file(path);
        }
        let draft = path.with_extension("novo");
        fs::write(&draft, kept.join("\n") + "\n")?;
        fs::rename(draft, path)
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
        let data = std::env::temp_dir().join(format!("bando-registro-{}", std::process::id()));
        let record = Record::at(&data);
        assert!(record.read().is_empty());
        let start = 1_790_000_000;
        record.write(start, "primeira ção").unwrap();
        record.write(start + 1, "segunda").unwrap();
        record.write(start + 20 * DAY, "terceira").unwrap();
        let raw = fs::read_to_string(&record.files()[0]).unwrap();
        assert!(!raw.contains("primeira") && raw.lines().count() == 2);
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
}
