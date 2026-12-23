//! Fecha o perfil em um arquivo, para levá-lo a outro computador.
//!
//! O código que abre é sorteado aqui: uma senha inventada pela pessoa seria mais fácil de adivinhar,
//! e quem abrisse o arquivo poderia se passar por ela.

use aws_lc_rs::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::digest::{SHA256, digest};
use bandolargo_protocol::group_letters;

use crate::Result;

const MARK: &[u8] = b"BandoLargo perfil 1\0";
/// Dezesseis letras: 80 bits sorteados.
const GROUPS: usize = 4;

/// Sem espaços, traços nem minúsculas, que se perdem ao anotar.
fn plain(code: &str) -> String {
    code.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_uppercase()
}

fn key_of(code: &str) -> Option<LessSafeKey> {
    let key = digest(&SHA256, &[MARK, plain(code).as_bytes()].concat());
    Some(LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, key.as_ref()).ok()?))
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
