//! Fecha o perfil em um arquivo, para levá-lo a outro computador.
//!
//! O código que abre é sorteado aqui: uma senha inventada pela pessoa seria mais fácil de adivinhar,
//! e quem abrisse o arquivo poderia se passar por ela.

use aws_lc_rs::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::digest::{SHA256, digest};
use bandolargo_protocol::group_letters;

use crate::Result;

const MARK: &[u8] = b"BandoLargo perfil 1\0";
const OWN: &[u8] = b"BandoLargo conta 1\0";
/// Dezesseis letras: 80 bits sorteados.
const GROUPS: usize = 4;

/// Sem espaços, traços nem minúsculas, que se perdem ao anotar.
fn plain(code: &str) -> String {
    code.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_uppercase()
}

fn key_from(mark: &[u8], secret: &[u8]) -> Option<LessSafeKey> {
    let key = digest(&SHA256, &[mark, secret].concat());
    Some(LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, key.as_ref()).ok()?))
}

fn key_of(code: &str) -> Option<LessSafeKey> {
    key_from(MARK, plain(code).as_bytes())
}

/// Fecha algo que só os computadores desta conta abrem. `seed` é o segredo dela.
pub fn seal_own(seed: &[u8; 32], content: &[u8]) -> Option<Vec<u8>> {
    let mut nonce = [0; NONCE_LEN];
    aws_lc_rs::rand::fill(&mut nonce).ok()?;
    let mut sealed = content.to_vec();
    let once = Nonce::assume_unique_for_key(nonce);
    let key = key_from(OWN, seed)?;
    key.seal_in_place_append_tag(once, Aad::from(OWN), &mut sealed).ok()?;
    Some([&nonce[..], &sealed].concat())
}

/// `None` se veio de outra conta, ou estragado.
pub fn open_own(seed: &[u8; 32], sealed: &[u8]) -> Option<Vec<u8>> {
    let (nonce, sealed) = sealed.split_first_chunk::<NONCE_LEN>()?;
    let mut content = sealed.to_vec();
    let once = Nonce::assume_unique_for_key(*nonce);
    let len = key_from(OWN, seed)?.open_in_place(once, Aad::from(OWN), &mut content).ok()?.len();
    content.truncate(len);
    Some(content)
}

/// O arquivo e o código que o abre.
///
/// # Errors
/// Quando o sistema não consegue sortear.
pub fn pack(content: &[u8]) -> Result<(Vec<u8>, String)> {
    let (mut seed, mut nonce) = ([0; 10], [0; NONCE_LEN]);
    for part in [&mut seed[..], &mut nonce[..]] {
        aws_lc_rs::rand::fill(part).map_err(|_| "sem números aleatórios")?;
    }
    let code = group_letters(&seed, GROUPS);
    let mut sealed = content.to_vec();
    key_of(&code)
        .ok_or("sem chave")?
        .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(MARK), &mut sealed)
        .map_err(|_| "não foi possível cifrar")?;
    Ok(([MARK, &nonce, &sealed].concat(), code))
}

/// `None` com o código errado, ou um arquivo estragado.
pub fn unpack(file: &[u8], code: &str) -> Option<Vec<u8>> {
    let (nonce, sealed) = file.strip_prefix(MARK)?.split_first_chunk::<NONCE_LEN>()?;
    let mut content = sealed.to_vec();
    let nonce = Nonce::assume_unique_for_key(*nonce);
    let len = key_of(code)?.open_in_place(nonce, Aad::from(MARK), &mut content).ok()?.len();
    content.truncate(len);
    Some(content)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Com outra palavra aqui, nenhum perfil já exportado abriria.
    #[test]
    fn words_inside_the_math_never_change() {
        assert_eq!(brand::print(&[MARK, OWN]), 0xa013_acfd_c897_464e);
    }

    #[test]
    fn only_the_account_opens_its_own() {
        let sealed = seal_own(&[1; 32], b"frase").unwrap();
        assert_eq!(open_own(&[1; 32], &sealed).unwrap(), b"frase");
        assert!(open_own(&[2; 32], &sealed).is_none() && open_own(&[1; 32], b"x").is_none());
        assert_ne!(sealed, seal_own(&[1; 32], b"frase").unwrap());
    }

    #[test]
    fn only_the_code_opens_the_file() {
        let (file, code) = pack("segredo ção".as_bytes()).unwrap();
        assert_eq!(code.len(), 19, "{code}");
        assert!(!file.windows(7).any(|part| part == b"segredo"));
        let typed = format!(" {} ", code.to_lowercase().replace('-', " "));
        assert_eq!(unpack(&file, &typed).unwrap(), "segredo ção".as_bytes());
        let (_, other) = pack(b"x").unwrap();
        assert!(unpack(&file, &other).is_none() && unpack(&file, "").is_none());
        for at in [0, MARK.len(), file.len() - 1] {
            let mut broken = file.clone();
            broken[at] ^= 1;
            assert!(unpack(&broken, &code).is_none());
        }
        assert!(unpack(b"", &code).is_none());
    }
}
