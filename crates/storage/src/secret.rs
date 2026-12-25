//! Senhas cifradas: só este usuário, neste computador, consegue ler.
#![allow(unsafe_code)] // Chamadas à proteção de dados do Windows.

use std::sync::{Mutex, PoisonError};

use aws_lc_rs::aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey};

#[cfg(windows)]
mod system {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    fn blob(data: &[u8]) -> Option<CRYPT_INTEGER_BLOB> {
        // As chamadas só leem a entrada, apesar do ponteiro mutável.
        Some(CRYPT_INTEGER_BLOB {
            cbData: data.len().try_into().ok()?,
            pbData: data.as_ptr().cast_mut(),
        })
    }

    /// Copia o resultado e devolve a memória ao Windows.
    fn take(output: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        // SAFETY: a chamada que preencheu `output` deu certo, então ele aponta `cbData` bytes
        // que são nossos até `LocalFree`.
        unsafe {
            let copy = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
            LocalFree(Some(HLOCAL(output.pbData.cast())));
            copy
        }
    }

    pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
        let (input, mut output) = (blob(data)?, CRYPT_INTEGER_BLOB::default());
        let flags = CRYPTPROTECT_UI_FORBIDDEN;
        // SAFETY: entrada e saída vivem durante a chamada.
        unsafe {
            CryptProtectData(&raw const input, None, None, None, None, flags, &raw mut output)
        }
        .ok()?;
        Some(take(output))
    }

    pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
        let (input, mut output) = (blob(data)?, CRYPT_INTEGER_BLOB::default());
        let flags = CRYPTPROTECT_UI_FORBIDDEN;
        // SAFETY: entrada e saída vivem durante a chamada.
        unsafe {
            CryptUnprotectData(&raw const input, None, None, None, None, flags, &raw mut output)
        }
        .ok()?;
        Some(take(output))
    }
}

/// No Linux, com uma chave que fica na pasta da pessoa, só para ela, longe dos dados. Levar a
/// pasta do programa a outro computador não leva as senhas junto.
#[cfg(not(windows))]
mod system {
    use std::fs::{self, OpenOptions, Permissions};
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};

    use aws_lc_rs::aead::{AES_256_GCM, Aad, NONCE_LEN, Nonce, RandomizedNonceKey};

    const KEY: usize = 32;

    fn place() -> Option<PathBuf> {
        let variable = |name| std::env::var_os(name).filter(|value| !value.is_empty());
        let config = variable("XDG_CONFIG_HOME").map(PathBuf::from).filter(|it| it.is_absolute());
        let config = config.or_else(|| Some(PathBuf::from(variable("HOME")?).join(".config")))?;
        Some(brand::find(|brand| config.join(brand.name).join("key")))
    }

    /// A chave deste usuário. `create` faz uma, se ainda não houver.
    fn key(create: bool) -> Option<RandomizedNonceKey> {
        let place = place()?;
        let mut bytes = fs::read(&place).unwrap_or_default();
        if bytes.is_empty() && create {
            bytes = vec![0; KEY];
            aws_lc_rs::rand::fill(&mut bytes).ok()?;
            let folder = place.parent()?;
            fs::create_dir_all(folder).ok()?;
            let _ = fs::set_permissions(folder, Permissions::from_mode(0o700));
            // Escrita inteira antes de ganhar o nome. Se outro criou a dele agora mesmo, ela vale,
            // e esta é descartada.
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let draft = folder.join(format!("key-{}-{number}", std::process::id()));
            let mut options = OpenOptions::new();
            // Só o dono lê.
            let mut file = options.write(true).create_new(true).mode(0o600).open(&draft).ok()?;
            let written = file.write_all(&bytes).and_then(|()| file.sync_all());
            let _ = fs::hard_link(&draft, &place);
            let _ = fs::remove_file(&draft);
            written.ok()?;
            bytes = fs::read(&place).ok()?;
        }
        RandomizedNonceKey::new(&AES_256_GCM, bytes.get(..KEY)?).ok()
    }

    pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
        let mut sealed = data.to_vec();
        let nonce = key(true)?.seal_in_place_append_tag(Aad::empty(), &mut sealed).ok()?;
        Some([&nonce.as_ref()[..], &sealed].concat())
    }

    pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
        let (nonce, sealed) = data.split_at_checked(NONCE_LEN)?;
        let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
        let mut open = sealed.to_vec();
        let len = key(false)?.open_in_place(nonce, Aad::empty(), &mut open).ok()?.len();
        open.truncate(len);
        Some(open)
    }
}

/// A chave da camada do PIN.
pub type Layer = [u8; 32];

/// A do perfil aberto. Há um só por vez.
static LAYER: Mutex<Option<Layer>> = Mutex::new(None);
/// Vem antes do que está dentro da camada.
const MARK: &[u8] = b"\0pin1";

pub fn layer() -> Option<Layer> {
    *LAYER.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn set_layer(new: Option<Layer>) {
    *LAYER.lock().unwrap_or_else(PoisonError::into_inner) = new;
}

fn cover(layer: &Layer, data: &[u8]) -> Option<Vec<u8>> {
    let mut sealed = data.to_vec();
    let key = RandomizedNonceKey::new(&AES_256_GCM, layer).ok()?;
    let nonce = key.seal_in_place_append_tag(Aad::from(MARK), &mut sealed).ok()?;
    Some([MARK, &nonce.as_ref()[..], &sealed].concat())
}

fn uncover(layer: &Layer, data: &[u8]) -> Option<Vec<u8>> {
    let (nonce, sealed) = data.split_at_checked(NONCE_LEN)?;
    let nonce = Nonce::try_assume_unique_for_key(nonce).ok()?;
    let mut open = sealed.to_vec();
    let key = RandomizedNonceKey::new(&AES_256_GCM, layer).ok()?;
    let len = key.open_in_place(nonce, Aad::from(MARK), &mut open).ok()?.len();
    open.truncate(len);
    Some(open)
}

/// Texto cifrado, em hexadecimal. Vazio quando não há o que ou como guardar.
pub fn protect(text: &str) -> String {
    protect_with(text, layer().as_ref())
}

fn protect_with(text: &str, layer: Option<&Layer>) -> String {
    if text.is_empty() {
        return String::new();
    }
    let covered = layer.map(|layer| cover(layer, text.as_bytes()));
    let data = match covered {
        None => system::protect(text.as_bytes()),
        // Sem conseguir pôr a camada, melhor não guardar do que guardar sem ela.
        Some(covered) => covered.and_then(|covered| system::protect(&covered)),
    };
    data.unwrap_or_default().iter().map(|byte| format!("{byte:02x}")).collect()
}

/// O mesmo arquivo, com cada segredo dele de novo cifrado: com a camada do PIN ou sem ela. O que não
/// é um segredo daqui fica como está.
pub fn rewrite(text: &str, layered: bool) -> String {
    /// Um segredo cifrado é bem maior que uma chave ou um resumo.
    const LEAST: usize = 72;
    let layer = layer().filter(|_| layered);
    let is_hex = |letter: char| letter.is_ascii_digit() || ('a'..='f').contains(&letter);
    let mut new = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(is_hex) {
        let (before, from) = rest.split_at(start);
        let end = from.find(|letter| !is_hex(letter)).unwrap_or(from.len());
        let (word, after) = from.split_at(end);
        let open = if word.len() >= LEAST { unprotect(word) } else { String::new() };
        new.push_str(before);
        let hidden = protect_with(&open, layer.as_ref());
        new.push_str(if hidden.is_empty() { word } else { &hidden });
        rest = after;
    }
    new + rest
}

/// Está fechado por um PIN que ninguém digitou ainda.
pub fn is_locked(hex: &str) -> bool {
    layer().is_none() && plain(hex).is_some_and(|data| data.starts_with(MARK))
}

fn plain(hex: &str) -> Option<Vec<u8>> {
    let bytes: Option<Vec<u8>> = (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok())
        .collect();
    bytes.filter(|bytes| !bytes.is_empty()).and_then(|bytes| system::unprotect(&bytes))
}

/// Vazio quando o texto veio de outro computador, está estragado ou fechado por um PIN.
pub fn unprotect(hex: &str) -> String {
    let open = plain(hex).and_then(|data| match data.strip_prefix(MARK) {
        Some(covered) => uncover(&layer()?, covered),
        None => Some(data),
    });
    open.and_then(|data| String::from_utf8(data).ok()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_system_can_read_it_back() {
        let hidden = protect("senha ção");
        assert!(!hidden.is_empty() && !hidden.contains("senha"));
        assert_eq!(unprotect(&hidden), "senha ção");
        assert_eq!(protect(""), "");
        for broken in ["", "zz", "abc", "00ff00", &hidden[2..], "çç"] {
            assert_eq!(unprotect(broken), "");
        }
    }
}
