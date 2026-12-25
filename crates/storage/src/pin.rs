//! O PIN de um perfil. Ele não é só uma porta na tela: tudo o que o perfil guarda cifrado (a
//! identidade, as conversas, as salas e os servidores) ganha mais uma camada, que só o PIN abre.
//!
//! A chave da camada é sorteada. O PIN só abre a chave, e por isso trocá-lo é rápido.

use std::fs;
use std::io::{self, ErrorKind};
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aws_lc_rs::aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey};
use aws_lc_rs::pbkdf2;
use serde::{Deserialize, Serialize};

use crate::secret::{self, Layer};

const FILE: &str = "pin.toml";
/// Uns décimos de segundo por tentativa, para quem quiser testar todos.
const ROUNDS: NonZeroU32 = NonZeroU32::new(600_000).unwrap();
/// Depois de tantos erros, cada novo erro faz esperar o dobro.
const FREE_TRIES: u32 = 5;
const FIRST_WAIT: u64 = 30;
const LONGEST_WAIT: u64 = 3600;

pub const LEAST: usize = 4;
pub const MOST: usize = 32;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Lock {
    salt: String,
    /// A chave da camada, fechada com o PIN.
    sealed: String,
    tries: u32,
    /// Em segundos desde 1970: antes disso, nenhum PIN é aceito.
    until: u64,
    /// A camada está sendo posta ou tirada, e uma queda pode ter deixado pela metade.
    changing: Option<bool>,
}

/// O PIN de um perfil, para valer também onde ele chegar. Só viaja dentro do arquivo cifrado que
/// leva a própria identidade.
#[derive(Clone, Serialize, Deserialize)]
pub struct Carried {
    salt: String,
    sealed: String,
    layer: Layer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    Wrong,
    /// Erros demais: falta esperar isto.
    Wait(Duration),
    /// Curto ou comprido demais.
    Size,
    /// O disco, ou o arquivo dele, não deixou.
    Broken,
}

impl From<io::Error> for Trouble {
    fn from(_: io::Error) -> Self {
        Self::Broken
    }
}

type Answer<T = ()> = Result<T, Trouble>;

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |it| it.as_secs())
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn bytes(hex: &str) -> Option<Vec<u8>> {
    (0..hex.len()).step_by(2).map(|at| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok()).collect()
}

fn path(data: &Path) -> PathBuf {
    data.join("Settings").join(FILE)
}

fn read(data: &Path) -> Option<Lock> {
    toml::from_str(&fs::read_to_string(path(data)).ok()?).ok()
}

/// Inteiro antes de valer: sem este arquivo, nada do perfil abre.
fn write(data: &Path, lock: &Lock) -> io::Result<()> {
    let (path, text) = (path(data), toml::to_string(lock).map_err(io::Error::other)?);
    replace(&path, &text)
}

fn replace(path: &Path, text: &str) -> io::Result<()> {
    use std::io::Write;

    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let draft = path.with_extension("novo");
    let mut file = fs::File::create(&draft)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(draft, path)
}

fn key_of(pin: &str, salt: &[u8]) -> Option<RandomizedNonceKey> {
    let mut key = [0; 32];
    pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256, ROUNDS, salt, pin.as_bytes(), &mut key);
    RandomizedNonceKey::new(&AES_256_GCM, &key).ok()
}

fn close(layer: &Layer, pin: &str) -> Option<(String, String)> {
    let mut salt = [0; 16];
    aws_lc_rs::rand::fill(&mut salt).ok()?;
    let mut sealed = layer.to_vec();
    let nonce = key_of(pin, &salt)?.seal_in_place_append_tag(Aad::empty(), &mut sealed).ok()?;
    Some((hex(&salt), hex(&[&nonce.as_ref()[..], &sealed].concat())))
}

fn open(lock: &Lock, pin: &str) -> Option<Layer> {
    let sealed = bytes(&lock.sealed)?;
    let (nonce, sealed) = sealed.split_at_checked(NONCE_LEN)?;
    let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
    let mut data = sealed.to_vec();
    let key = key_of(pin, &bytes(&lock.salt)?)?;
    (*key.open_in_place(nonce, Aad::empty(), &mut data).ok()?).try_into().ok()
}

fn check_size(pin: &str) -> Answer {
    let is_fine = (LEAST..=MOST).contains(&pin.chars().count());
    if is_fine { Ok(()) } else { Err(Trouble::Size) }
}

/// Se este perfil pede um PIN. Um arquivo que não dá para ler conta: abrir sem ele criaria outra
/// identidade por cima.
pub fn is_set(data: &Path) -> bool {
    path(data).exists()
}

/// Quanto falta para poder tentar de novo.
pub fn wait(data: &Path) -> Option<Duration> {
    let left = read(data)?.until.saturating_sub(now()).min(LONGEST_WAIT);
    (left > 0).then(|| Duration::from_secs(left))
}

/// Confere o PIN, e conta o erro. Não muda o que está aberto.
fn check(data: &Path, pin: &str) -> Answer<(Lock, Layer)> {
    let mut lock = read(data).ok_or(Trouble::Broken)?;
    if let Some(left) = wait(data) {
        return Err(Trouble::Wait(left));
    }
    if let Some(layer) = open(&lock, pin) {
        if lock.tries > 0 {
            (lock.tries, lock.until) = (0, 0);
            write(data, &lock)?;
        }
        return Ok((lock, layer));
    }
    lock.tries = lock.tries.saturating_add(1);
    if lock.tries >= FREE_TRIES {
        let double = (lock.tries - FREE_TRIES).min(10);
        lock.until = now() + (FIRST_WAIT << double).min(LONGEST_WAIT);
    }
    write(data, &lock)?;
    Err(wait(data).map_or(Trouble::Wrong, Trouble::Wait))
}

/// Abre o perfil: daqui em diante, o que ele guarda pode ser lido.
///
/// # Errors
/// Com o PIN errado, ou erros demais.
pub fn unlock(data: &Path, pin: &str) -> Answer {
    let (lock, layer) = check(data, pin)?;
    secret::set_layer(Some(layer));
    // O programa caiu no meio de uma troca: termina.
    match lock.changing {
        Some(true) => finish(data, lock)?,
        Some(false) => take_off(data, lock)?,
        None => {}
    }
    Ok(())
}

/// Fecha o que estiver aberto.
pub fn lock() {
    secret::set_layer(None);
}

/// Põe um PIN no perfil aberto, ou troca o que há. `old` só é olhado quando já existe um.
///
/// # Errors
/// Com o PIN de antes errado, ou o novo fora do tamanho.
pub fn set(data: &Path, old: &str, new: &str) -> Answer {
    check_size(new)?;
    if is_set(data) {
        let (lock, layer) = check(data, old)?;
        let (salt, sealed) = close(&layer, new).ok_or(Trouble::Broken)?;
        return Ok(write(data, &Lock { salt, sealed, ..lock })?);
    }
    let mut layer = Layer::default();
    aws_lc_rs::rand::fill(&mut layer).map_err(|_| Trouble::Broken)?;
    let (salt, sealed) = close(&layer, new).ok_or(Trouble::Broken)?;
    let lock = Lock { salt, sealed, changing: Some(true), ..Lock::default() };
    write(data, &lock)?;
    secret::set_layer(Some(layer));
    Ok(finish(data, lock)?)
}

/// O PIN do perfil aberto, para levar. `None` se ele não tem um.
pub fn pack(data: &Path) -> Option<Carried> {
    let Lock { salt, sealed, .. } = read(data)?;
    Some(Carried { salt, sealed, layer: secret::layer()? })
}

/// Põe, no perfil aberto, o PIN que ele tinha no outro computador.
///
/// # Errors
/// Quando já há um aqui, ou o disco não deixa.
pub fn unpack(data: &Path, carried: Carried) -> Answer {
    if is_set(data) {
        return Err(Trouble::Broken);
    }
    let Carried { salt, sealed, layer } = carried;
    let lock = Lock { salt, sealed, changing: Some(true), ..Lock::default() };
    write(data, &lock)?;
    secret::set_layer(Some(layer));
    Ok(finish(data, lock)?)
}

fn finish(data: &Path, lock: Lock) -> io::Result<()> {
    rewrite(data, true)?;
    write(data, &Lock { changing: None, ..lock })
}

/// Tira o PIN do perfil aberto.
///
/// # Errors
/// Com o PIN errado.
pub fn remove(data: &Path, pin: &str) -> Answer {
    let (lock, layer) = check(data, pin)?;
    secret::set_layer(Some(layer));
    let lock = Lock { changing: Some(false), ..lock };
    write(data, &lock)?;
    Ok(take_off(data, lock)?)
}

fn take_off(data: &Path, _: Lock) -> io::Result<()> {
    rewrite(data, false)?;
    // Só agora: enquanto faltar um arquivo, a chave ainda é necessária.
    fs::remove_file(path(data))?;
    secret::set_layer(None);
    Ok(())
}

/// Passa cada segredo já gravado para o jeito novo, um arquivo por vez.
fn rewrite(data: &Path, layered: bool) -> io::Result<()> {
    let _turn = crate::record::hold();
    for (folder, kind) in [("Settings", "toml"), ("Record", "log")] {
        let all = match fs::read_dir(data.join(folder)) {
            Ok(all) => all,
            Err(error) if error.kind() == ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        for entry in all {
            let path = entry?.path();
            let is_ours = path.extension().is_some_and(|it| it == kind)
                && path.file_name().is_some_and(|name| name != FILE);
            if !is_ours {
                continue;
            }
            let text = fs::read_to_string(&path)?;
            let new = secret::rewrite(&text, layered);
            if new != text {
                replace(&path, &new)?;
            }
        }
    }
    Ok(())
}
