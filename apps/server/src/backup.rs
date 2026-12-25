//! Backup automático de um servidor, em qualquer pasta: outro disco, ou uma que vai para a nuvem.
//!
//! De cada vez, o banco e a configuração viram um arquivo só. Os arquivos do chat, que não mudam,
//! vão uma vez só, e saem quando nenhuma cópia os cita mais. Tudo é cifrado com um código. Sem o
//! código, quem guarda a pasta não lê nada, nem descobre que arquivos há nela.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use aws_lc_rs::{hmac, rand};
use bandolargo_hub::{Result, Setup};
use serde::{Deserialize, Serialize};

use crate::{DATABASE, files, store};

const MARK: &[u8; 16] = b"BandoLargo bkp1\0";
const SALT: usize = 32;
const PIECE: usize = 64 * 1024;
const TAG: usize = 16;
/// Letras que não se confundem ao copiar à mão.
const LETTERS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const CODE: usize = 25;
const FILES: &str = "arquivos";
/// Está ao lado das cópias quando a pessoa escolhe não proteger a pasta.
const CODE_FILE: &str = "codigo do backup.txt";
const READ_ME: &str = "Backup de um servidor do BandoLargo. Para restaurar, no programa: Criar \
    servidor, Restaurar backup. Na VPS: bandolargo-servidor restaurar <esta pasta>.\r\n";
/// De quanto em quanto tempo confere se já é hora.
const LOOK: Duration = Duration::from_secs(60);
/// Depois de falhar, por uma nuvem parada ou um disco fora do lugar.
const AGAIN: Duration = Duration::from_secs(900);

/// Onde, de quanto em quanto tempo e quantas cópias manter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Plan {
    /// Só do backup deste servidor. A de cima precisa existir.
    pub folder: PathBuf,
    pub hours: u32,
    pub keep: u32,
    pub code: String,
    /// O código fica fora da pasta, e só quem o tem a abre.
    pub locked: bool,
}

impl Default for Plan {
    fn default() -> Self {
        Self { folder: PathBuf::new(), hours: 24, keep: 7, code: String::new(), locked: false }
    }
}

impl Plan {
    /// O que quem hospeda escreveu no `servidor.toml`. `None` sem pasta.
    ///
    /// # Errors
    /// Quando o código escrito não serve.
    pub fn of(setup: &Setup) -> Result<Option<Self>> {
        if setup.backup.trim().is_empty() {
            return Ok(None);
        }
        let folder = PathBuf::from(setup.backup.trim());
        let locked = !setup.backup_code.trim().is_empty();
        let code = if locked {
            clean(&setup.backup_code).ok_or("o backup_code precisa ter 25 letras")?
        } else {
            code_in(&folder).map_or_else(new_code, Ok)?
        };
        let (hours, keep) = (setup.backup_hours.max(1), setup.backup_keep.max(1));
        Ok(Some(Self { folder, hours, keep, code, locked }))
    }
}

/// Um código novo, em grupos de cinco letras.
///
/// # Errors
/// Quando o sistema não consegue sortear.
pub fn new_code() -> Result<String> {
    let mut bytes = [0; CODE];
    rand::fill(&mut bytes)?;
    let letters = bytes.map(|byte| char::from(LETTERS[usize::from(byte) % LETTERS.len()]));
    let groups: Vec<String> = letters.chunks(5).map(|group| group.iter().collect()).collect();
    Ok(groups.join("-"))
}

fn clean(code: &str) -> Option<String> {
    let code: String = code.chars().filter(char::is_ascii_alphanumeric).collect();
    let code = code.to_ascii_uppercase();
    let is_right = code.len() == CODE && code.bytes().all(|letter| LETTERS.contains(&letter));
    is_right.then_some(code)
}

/// O que o código abre. Ele já é sorteado, com 125 bits: não precisa de uma conta lenta.
struct Secret(hmac::Key);

impl Secret {
    fn of(code: &str) -> Option<Self> {
        let first = hmac::Key::new(hmac::HMAC_SHA256, b"BandoLargo backup 1");
        let code = clean(code)?;
        let all = hmac::sign(&first, code.as_bytes());
        Some(Self(hmac::Key::new(hmac::HMAC_SHA256, all.as_ref())))
    }

    fn derive(&self, what: &str, data: &[u8]) -> [u8; 32] {
        let mut all = what.as_bytes().to_vec();
        all.push(0);
        all.extend(data);
        let mut made = [0; 32];
        made.copy_from_slice(hmac::sign(&self.0, &all).as_ref());
        made
    }

    fn cipher(&self, salt: &[u8]) -> io::Result<LessSafeKey> {
        let key = UnboundKey::new(&AES_256_GCM, &self.derive("dados", salt));
        Ok(LessSafeKey::new(key.map_err(|_| broken())?))
    }

    /// O nome de um arquivo do chat no backup. O resumo dele diria a quem guarda a pasta o que é.
    fn name(&self, sha256: &str) -> String {
        let made = self.derive("nome", sha256.as_bytes());
        made.iter().fold(String::new(), |all, byte| format!("{all}{byte:02x}"))
    }
}

fn broken() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "backup estragado, ou código errado")
}

/// O último pedaço é diferente: um arquivo cortado não passa por inteiro.
fn nonce(number: u32, is_last: bool) -> Nonce {
    let mut bytes = [0; 12];
    bytes[7] = u8::from(is_last);
    bytes[8..].copy_from_slice(&number.to_be_bytes());
    Nonce::assume_unique_for_key(bytes)
}

struct Sealer<W: Write> {
    out: W,
    key: LessSafeKey,
    number: u32,
    held: Vec<u8>,
}

impl<W: Write> Sealer<W> {
    fn new(secret: &Secret, mut out: W) -> io::Result<Self> {
        // Uma chave por arquivo: a contagem dos pedaços recomeça sem repetir nada.
        let mut salt = [0; SALT];
        rand::fill(&mut salt).map_err(|_| broken())?;
        out.write_all(MARK)?;
        out.write_all(&salt)?;
        Ok(Self { out, key: secret.cipher(&salt)?, number: 0, held: Vec::new() })
    }

    fn seal(&mut self, mut piece: Vec<u8>, is_last: bool) -> io::Result<()> {
        let nonce = nonce(self.number, is_last);
        self.key.seal_in_place_append_tag(nonce, Aad::empty(), &mut piece).map_err(|_| broken())?;
        self.number = self.number.checked_add(1).ok_or_else(broken)?;
        self.out.write_all(&piece)
    }

    fn finish(mut self) -> io::Result<W> {
        let last = std::mem::take(&mut self.held);
        self.seal(last, true)?;
        self.out.flush()?;
        Ok(self.out)
    }
}

impl<W: Write> Write for Sealer<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.held.extend_from_slice(data);
        // Sempre sobra algo: só no fim se sabe qual é o último.
        while self.held.len() > PIECE {
            let rest = self.held.split_off(PIECE);
            let piece = std::mem::replace(&mut self.held, rest);
            self.seal(piece, false)?;
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

struct Opener<R: Read> {
    from: R,
    key: LessSafeKey,
    number: u32,
    next: Vec<u8>,
    ready: Vec<u8>,
    at: usize,
    is_over: bool,
}

impl<R: Read> Opener<R> {
    fn new(secret: &Secret, mut from: R) -> io::Result<Self> {
        let mut head = [0; MARK.len() + SALT];
        from.read_exact(&mut head)?;
        let (mark, salt) = head.split_at(MARK.len());
        if mark != MARK {
            return Err(broken());
        }
        let key = secret.cipher(salt)?;
        let next = Self::take(&mut from)?;
        Ok(Self { from, key, number: 0, next, ready: Vec::new(), at: 0, is_over: false })
    }

    fn take(from: &mut R) -> io::Result<Vec<u8>> {
        let mut piece = Vec::with_capacity(PIECE + TAG);
        from.take((PIECE + TAG) as u64).read_to_end(&mut piece)?;
        Ok(piece)
    }
}

impl<R: Read> Read for Opener<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        while self.at == self.ready.len() {
            if self.is_over {
                return Ok(0);
            }
            let after = Self::take(&mut self.from)?;
            let mut piece = std::mem::replace(&mut self.next, after);
            self.is_over = self.next.is_empty();
            let nonce = nonce(self.number, self.is_over);
            let open = self.key.open_in_place(nonce, Aad::empty(), &mut piece);
            let len = open.map_err(|_| broken())?.len();
            piece.truncate(len);
            self.number = self.number.checked_add(1).ok_or_else(broken)?;
            (self.ready, self.at) = (piece, 0);
        }
        let len = buffer.len().min(self.ready.len() - self.at);
        buffer[..len].copy_from_slice(&self.ready[self.at..self.at + len]);
        self.at += len;
        Ok(len)
    }
}

/// O começo de cada cópia. Depois dele vem o banco.
#[derive(Serialize, Deserialize)]
struct Head {
    setup: Setup,
    /// O resumo de cada arquivo que o servidor tinha.
    files: Vec<String>,
}

fn write_head(out: &mut impl Write, head: &Head) -> io::Result<()> {
    let data = serde_json::to_vec(head)?;
    let len = u32::try_from(data.len()).map_err(|_| broken())?;
    out.write_all(&len.to_le_bytes())?;
    out.write_all(&data)
}

fn read_head(from: &mut impl Read) -> io::Result<Head> {
    let mut len = [0; 4];
    from.read_exact(&mut len)?;
    let mut data = Vec::new();
    from.take(u32::from_le_bytes(len).into()).read_to_end(&mut data)?;
    Ok(serde_json::from_slice(&data)?)
}

fn open(folder: &Path, at: u64, secret: &Secret) -> io::Result<(Head, impl Read + use<>)> {
    let file = BufReader::new(File::open(file_of(folder, at))?);
    let mut from = Opener::new(secret, file)?;
    Ok((read_head(&mut from)?, from))
}

/// A cópia desta hora, com o nome que ela tiver.
fn file_of(folder: &Path, at: u64) -> PathBuf {
    brand::find(|brand| folder.join(format!("copia-{at}{}", brand.backup)))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |now| now.as_secs())
}

/// Quando cada cópia foi feita, em segundos desde 1970, da mais nova à mais antiga.
pub fn all(folder: &Path) -> Vec<u64> {
    let names = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut all: Vec<u64> = names
        .filter_map(|file| {
            let name = file.file_name().into_string().ok()?;
            let name = name.strip_prefix("copia-")?;
            brand::ALL.iter().find_map(|brand| name.strip_suffix(brand.backup))?.parse().ok()
        })
        .collect();
    all.sort_unstable_by(|a, b| b.cmp(a));
    all
}

/// O código, se quem fez o backup o deixou na pasta.
pub fn code_in(folder: &Path) -> Option<String> {
    clean(fs::read_to_string(folder.join(CODE_FILE)).ok()?.lines().next()?)
}

/// Troca o nome no fim. Um antivírus ou o programa da nuvem pode estar com o arquivo na mão por um
/// instante.
///
/// # Errors
/// Quando não soltam, ou não dá mesmo.
pub fn settle(from: &Path, to: &Path) -> io::Result<()> {
    for _ in 0..20 {
        match fs::rename(from, to) {
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                thread::sleep(Duration::from_millis(50));
            }
            other => return other,
        }
    }
    fs::rename(from, to)
}

/// Escreve ao lado e troca no fim: uma queda não deixa um pela metade com o nome de um inteiro.
fn whole(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> io::Result<()> {
    let part = path.with_extension("parte");
    let mut out = BufWriter::new(File::create(&part)?);
    let done = write(&mut out).and_then(|()| out.into_inner()?.sync_all());
    match done {
        Ok(()) => settle(&part, path),
        Err(error) => {
            let _ = fs::remove_file(part);
            Err(error)
        }
    }
}

/// Faz uma cópia agora, com o servidor ligado, e tira as que passam do combinado. Devolve quando
/// ela foi feita.
///
/// # Errors
/// Quando a pasta não está lá, falta espaço ou o código não serve.
pub fn make(server: &Path, setup: &Setup, plan: &Plan) -> Result<u64> {
    let secret = Secret::of(&plan.code).ok_or("o código do backup não serve")?;
    let folder = &plan.folder;
    // Um disco fora do lugar não vira uma pasta nova no lugar errado.
    if !folder.parent().is_some_and(Path::is_dir) {
        return Err("a pasta do backup não está lá".into());
    }
    let kept = folder.join(FILES);
    fs::create_dir_all(&kept)?;
    fs::write(folder.join("LEIA-ME.txt"), READ_ME)?;
    let code = folder.join(CODE_FILE);
    if plan.locked {
        match fs::remove_file(&code) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
    } else {
        fs::write(code, format!("{}\r\n", plan.code))?;
    }
    // O que uma queda deixou pela metade.
    for file in fs::read_dir(folder)?.flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        if name.starts_with("copia-") && name.ends_with(".parte") {
            let _ = fs::remove_file(file.path());
        }
    }
    // Primeiro o banco: um arquivo que chegar depois só sobra, e não falta.
    let copy = server.join("backup.tmp");
    let _ = fs::remove_file(&copy);
    store::copy(&server.join(DATABASE), &copy)?;
    let made = write_copy(server, setup, &secret, (&kept, &copy), folder);
    let _ = fs::remove_file(&copy);
    let at = made?;
    // Lida de volta antes de apagar qualquer outra.
    io::copy(&mut open(folder, at, &secret)?.1, &mut io::sink())?;
    trim(folder, plan, &secret);
    Ok(at)
}

fn write_copy(
    server: &Path,
    setup: &Setup,
    secret: &Secret,
    (kept, copy): (&Path, &Path),
    folder: &Path,
) -> Result<u64> {
    let mut names = Vec::new();
    for (sha256, path) in files::all(server)? {
        let to = kept.join(secret.name(&sha256));
        if !to.exists() {
            let from = match File::open(&path) {
                Ok(from) => from,
                // Apagado agora, por quem o mandou.
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error.into()),
            };
            whole(&to, |out| {
                let mut out = Sealer::new(secret, out)?;
                io::copy(&mut BufReader::new(from), &mut out)?;
                out.finish().map(|_| ())
            })?;
        }
        names.push(sha256);
    }
    let head = Head { setup: setup.clone(), files: names };
    // Duas no mesmo segundo não podem ter o mesmo nome.
    let at = now().max(all(folder).first().map_or(0, |last| last + 1));
    whole(&file_of(folder, at), |out| {
        let mut out = Sealer::new(secret, out)?;
        write_head(&mut out, &head)?;
        io::copy(&mut BufReader::new(File::open(copy)?), &mut out)?;
        out.finish().map(|_| ())
    })?;
    Ok(at)
}

/// Deixa só as mais novas, e os arquivos que elas citam.
fn trim(folder: &Path, plan: &Plan, secret: &Secret) {
    let all = all(folder);
    let keep = usize::try_from(plan.keep.max(1)).unwrap_or(usize::MAX).min(all.len());
    for old in &all[keep..] {
        let _ = fs::remove_file(file_of(folder, *old));
    }
    let mut cited = HashSet::new();
    for at in &all[..keep] {
        // Sem saber o que uma cópia cita, não se apaga nada.
        let Ok((head, _)) = open(folder, *at, secret) else { return };
        cited.extend(head.files.iter().map(|it| secret.name(it)));
    }
    for file in fs::read_dir(folder.join(FILES)).into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().into_owned();
        // Só o que tem o jeito dos nossos: a pessoa pode ter posto algo ali.
        let stem = name.strip_suffix(".parte").unwrap_or(&name);
        let is_ours = files::is_hash(stem);
        if is_ours && !cited.contains(&name) {
            let _ = fs::remove_file(file.path());
        }
    }
}

/// Traz uma cópia de volta para uma pasta sem servidor. Devolve a configuração dela, com a chave, e
/// quantos arquivos faltaram.
///
/// # Errors
/// Quando o código está errado, a cópia está estragada ou já há um servidor em `to`.
pub fn restore(folder: &Path, at: u64, code: &str, to: &Path) -> Result<(Setup, usize)> {
    let secret = Secret::of(code).ok_or("código errado")?;
    if to.join(DATABASE).exists() {
        return Err("já há um servidor nessa pasta".into());
    }
    let (head, mut from) = open(folder, at, &secret)?;
    fs::create_dir_all(to)?;
    let mut missing = 0;
    for sha256 in head.files.iter().filter(|it| files::is_hash(it)) {
        let Ok(file) = File::open(folder.join(FILES).join(secret.name(sha256))) else {
            missing += 1;
            continue;
        };
        let place = files::place_in(to, sha256);
        if let Some(drawer) = place.parent() {
            fs::create_dir_all(drawer)?;
        }
        let mut file = Opener::new(&secret, BufReader::new(file))?;
        whole(&place, |out| io::copy(&mut file, out).map(|_| ()))?;
    }
    // Por último: a pasta só vira um servidor quando está inteira.
    whole(&to.join(DATABASE), |out| io::copy(&mut from, out).map(|_| ()))?;
    Ok((head.setup, missing))
}

/// Como está o backup.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Status {
    /// Segundos desde 1970.
    pub last: Option<u64>,
    pub is_busy: bool,
    pub trouble: Option<String>,
}

#[derive(Default)]
struct Shared {
    status: Mutex<Status>,
    wants: AtomicBool,
    closed: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Faz as cópias na hora, em segundo plano. Descartar para depois da que estiver em andamento.
pub struct Backups {
    shared: Arc<Shared>,
    worker: thread::Thread,
    pub plan: Plan,
}

impl Backups {
    pub fn start(server: PathBuf, setup: Setup, plan: Plan) -> Self {
        let shared = Arc::new(Shared::default());
        lock(&shared.status).last = all(&plan.folder).first().copied();
        let (status, kept) = (shared.clone(), plan.clone());
        let worker = thread::spawn(move || work(&server, &setup, &plan, &status));
        Self { shared, worker: worker.thread().clone(), plan: kept }
    }

    pub fn status(&self) -> Status {
        lock(&self.shared.status).clone()
    }

    /// Uma agora, sem esperar a hora.
    pub fn now(&self) {
        self.shared.wants.store(true, Ordering::Relaxed);
        lock(&self.shared.status).is_busy = true;
        self.worker.unpark();
    }
}

impl Drop for Backups {
    fn drop(&mut self) {
        self.shared.closed.store(true, Ordering::Relaxed);
        self.worker.unpark();
    }
}

fn work(server: &Path, setup: &Setup, plan: &Plan, shared: &Shared) {
    let mut failed: Option<Instant> = None;
    while !shared.closed.load(Ordering::Relaxed) {
        let wants = shared.wants.swap(false, Ordering::Relaxed);
        let last = lock(&shared.status).last;
        let is_time =
            last.is_none_or(|last| now().saturating_sub(last) >= u64::from(plan.hours) * 3600);
        let may = failed.is_none_or(|at| at.elapsed() > AGAIN);
        if wants || (is_time && may) {
            lock(&shared.status).is_busy = true;
            let made = make(server, setup, plan);
            let mut status = lock(&shared.status);
            status.is_busy = false;
            match made {
                Ok(at) => (status.last, status.trouble, failed) = (Some(at), None, None),
                Err(error) => {
                    // Em uma VPS, é só aqui que se fica sabendo.
                    eprintln!("o backup não deu certo: {error}");
                    status.trouble = Some(error.to_string());
                    failed = Some(Instant::now());
                }
            }
            continue;
        }
        thread::park_timeout(LOOK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Com outra palavra aqui, nenhum backup já feito abriria.
    #[test]
    fn words_inside_the_math_never_change() {
        let secret = Secret::of(&"A".repeat(CODE)).unwrap();
        assert_eq!(brand::print(&[MARK, &secret.derive("dados", b"sal")]), 0xc3b7_1db4_0a91_6b66);
    }

    fn sealed(secret: &Secret, data: &[u8]) -> Vec<u8> {
        let mut out = Sealer::new(secret, Vec::new()).unwrap();
        // Em pedaços de tamanhos tortos.
        data.chunks(7_777).for_each(|piece| out.write_all(piece).unwrap());
        out.finish().unwrap()
    }

    fn opened(secret: &Secret, data: &[u8]) -> io::Result<Vec<u8>> {
        let mut all = Vec::new();
        Opener::new(secret, data)?.read_to_end(&mut all)?;
        Ok(all)
    }

    #[test]
    fn only_the_code_opens_it_and_nothing_can_be_cut_or_moved() {
        let code = new_code().unwrap();
        assert_eq!((code.len(), code.matches('-').count()), (29, 4));
        assert_ne!(code, new_code().unwrap());
        let secret = Secret::of(&code).unwrap();
        // Digitado de outro jeito, é o mesmo.
        let same = Secret::of(&format!(" {} ", code.to_lowercase().replace('-', " "))).unwrap();
        assert!(Secret::of("ABC").is_none() && Secret::of(&"1".repeat(25)).is_none());
        for len in [0, 1, PIECE - 1, PIECE, PIECE + 1, 3 * PIECE, 3 * PIECE + 5] {
            let data: Vec<u8> = (0..len).map(|at| (at % 251) as u8).collect();
            let made = sealed(&secret, &data);
            assert_eq!(opened(&same, &made).unwrap(), data, "{len}");
            assert_ne!(made, sealed(&secret, &data), "nunca sai igual");
        }
        let data = vec![7; 3 * PIECE];
        let made = sealed(&secret, &data);
        assert!(made.windows(32).all(|piece| piece != [7; 32]), "à vista");
        let other = Secret::of(&new_code().unwrap()).unwrap();
        assert!(opened(&other, &made).is_err());
        let head = MARK.len() + SALT;
        let step = PIECE + TAG;
        // Cortado no fim de um pedaço, e com dois trocados.
        assert!(opened(&secret, &made[..head + step]).is_err());
        let mut moved = made[..head].to_vec();
        moved.extend(&made[head + step..head + 2 * step]);
        moved.extend(&made[head..head + step]);
        moved.extend(&made[head + 2 * step..]);
        assert!(opened(&secret, &moved).is_err());
        let mut touched = made;
        touched[head + 100] ^= 1;
        assert!(opened(&secret, &touched).is_err());
        assert!(opened(&secret, b"outra coisa").is_err());
    }
}
