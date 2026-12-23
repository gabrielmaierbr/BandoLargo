//! Registro de cada passo de uma conexão, para entender por que ela falhou.
//!
//! Fica só neste computador, em um arquivo pequeno. Os endereços vão pela metade, para a pessoa
//! poder mandá-lo a quem for ajudar. Nunca leva convites, nomes nem mensagens.

use std::collections::HashSet;
use std::fmt::Display;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

/// Passando disto, o começo sai.
const MOST: u64 = 256 * 1024;

struct Log {
    file: File,
    since: Instant,
    /// O que já foi dito uma vez, e se repetiria sem fim.
    said: HashSet<String>,
}

static LOG: Mutex<Option<Log>> = Mutex::new(None);

fn log() -> MutexGuard<'static, Option<Log>> {
    LOG.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Passa a registrar neste arquivo. `head` diz a versão e a hora. Sem onde gravar, nada muda.
pub fn trace_to(path: &Path, head: &str) {
    if fs::metadata(path).is_ok_and(|it| it.len() > MOST) {
        let old = fs::read_to_string(path).unwrap_or_default();
        let from = old.len().saturating_sub(MOST as usize / 2);
        let from = (from..old.len()).find(|at| old.is_char_boundary(*at)).unwrap_or(old.len());
        let kept = old[from..].split_once('\n').map_or("", |(_, kept)| kept);
        let _ = fs::write(path, kept);
    }
    let file = OpenOptions::new().create(true).append(true).open(path);
    *log() = file.ok().map(|file| Log { file, since: Instant::now(), said: HashSet::new() });
    note(format_args!("== {head}"));
}

pub fn note(words: impl Display) {
    if let Some(log) = &mut *log() {
        let at = log.since.elapsed().as_secs_f32();
        let _ = writeln!(log.file, "[{at:9.3}] {words}");
    }
}

/// Só na primeira vez que `key` aparece, até a próxima conversa.
pub fn note_once(key: String, words: impl Display) {
    let is_new = log().as_mut().is_some_and(|log| log.said.insert(key));
    if is_new {
        note(words);
    }
}

/// Uma conversa nova: tudo pode ser dito de novo.
pub fn note_start(words: impl Display) {
    if let Some(log) = &mut *log() {
        log.said.clear();
    }
    note(words);
}

/// Só a primeira metade do endereço.
pub fn half(address: SocketAddr) -> String {
    let port = address.port();
    match address.ip() {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            format!("{a}.{b}.x.x:{port}")
        }
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            format!("[{a:x}:{b:x}:…]:{port}")
        }
    }
}

pub fn halves<'a>(all: impl IntoIterator<Item = &'a SocketAddr>) -> String {
    let all: Vec<_> = all.into_iter().map(|address| half(*address)).collect();
    if all.is_empty() { "nenhum".to_owned() } else { all.join(", ") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_never_whole_and_the_file_stays_small() {
        let v4 = half("201.18.33.44:5000".parse().unwrap());
        let v6 = half("[2804:14d:1:2:3:4:5:6]:7".parse().unwrap());
        assert_eq!((v4.as_str(), v6.as_str()), ("201.18.x.x:5000", "[2804:14d:…]:7"));
        let path = std::env::temp_dir().join(format!("bando-trace-{}.log", std::process::id()));
        fs::write(&path, "começo\n".repeat(60_000)).unwrap();
        trace_to(&path, "versão");
        note_once("a".into(), "uma vez");
        note_once("a".into(), "uma vez");
        note_start("de novo");
        note_once("a".into(), "uma vez");
        *log() = None;
        note("ninguém ouve");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.len() < MOST as usize && text.starts_with("começo\n"));
        assert_eq!(text.matches("uma vez").count(), 2);
        assert!(text.contains("== versão") && !text.contains("ninguém"));
        fs::remove_file(path).unwrap();
    }
}
