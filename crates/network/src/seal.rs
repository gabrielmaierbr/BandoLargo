//! Lacre das mensagens que passam pelo ponto de encontro.
//!
//! Tudo sai da senha do convite, que o servidor nunca recebe. Ele não lê os pedidos, e também
//! não consegue trocar um por outro.

use aws_lc_rs::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::hkdf::{HKDF_SHA256, Prk, Salt};
use aws_lc_rs::rand;

const SALT: &[u8] = b"BandoLargo/encontro/1";

/// Marca de um pedido, que a resposta precisa repetir.
pub type Mark = [u8; NONCE_LEN];

pub struct Seal {
    key: LessSafeKey,
    root: Prk,
}

struct Len(usize);

impl aws_lc_rs::hkdf::KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

fn derive(root: &Prk, purpose: &[u8]) -> Option<[u8; 32]> {
    let mut out = [0; 32];
    root.expand(&[purpose], Len(32)).ok()?.fill(&mut out).ok()?;
    Some(out)
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// Sessenta e quatro letras sorteadas.
pub fn random_owner() -> Option<String> {
    let mut bytes = [0; 32];
    rand::fill(&mut bytes).ok()?;
    Some(hex(&bytes))
}

impl Seal {
    pub fn new(secret: &str) -> Option<Self> {
        let root = Salt::new(HKDF_SHA256, SALT).extract(secret.as_bytes());
        let key = UnboundKey::new(&CHACHA20_POLY1305, &derive(&root, b"chave")?).ok()?;
        Some(Self { key: LessSafeKey::new(key), root })
    }

    /// Número da sala no servidor. Não revela a senha.
    pub fn room(&self) -> Option<String> {
        derive(&self.root, b"sala").map(|id| hex(&id))
    }

    /// Prova de dono que todos os que têm a senha sabem calcular.
    pub fn owner(&self) -> Option<String> {
        derive(&self.root, b"dono").map(|owner| hex(&owner))
    }

    /// `reply_to` amarra a resposta ao pedido.
    pub fn close(&self, content: &[u8], reply_to: Option<Mark>) -> Option<(Vec<u8>, Mark)> {
        let mut mark = [0; NONCE_LEN];
        rand::fill(&mut mark).ok()?;
        let mut sealed = content.to_vec();
        let nonce = Nonce::assume_unique_for_key(mark);
        self.key.seal_in_place_append_tag(nonce, Aad::from(context(reply_to)), &mut sealed).ok()?;
        sealed.splice(0..0, mark);
        Some((sealed, mark))
    }

    /// `None` para o que não foi lacrado com a mesma senha, ou não responde a este pedido.
    pub fn open(&self, sealed: &[u8], reply_to: Option<Mark>) -> Option<(Vec<u8>, Mark)> {
        let (mark, content) = sealed.split_first_chunk::<NONCE_LEN>()?;
        let mut content = content.to_vec();
        let nonce = Nonce::assume_unique_for_key(*mark);
        let len = self.key.open_in_place(nonce, Aad::from(context(reply_to)), &mut content).ok()?;
        let len = len.len();
        content.truncate(len);
        Some((content, *mark))
    }
}

/// Um pedido nunca passa por resposta.
fn context(reply_to: Option<Mark>) -> Vec<u8> {
    match reply_to {
        None => b"pedido".to_vec(),
        Some(mark) => [&b"resposta"[..], &mark].concat(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Com outra palavra aqui, um convite levaria a outra sala.
    #[test]
    fn words_inside_the_math_never_change() {
        assert_eq!(
            brand::print(&[Seal::new("K7QW").unwrap().room().unwrap().as_bytes()]),
            0x1022_aaa7_d22a_a7a1
        );
    }

    #[test]
    fn only_the_same_secret_opens_and_answers_match_their_request() {
        let (ana, leo) = (Seal::new("K7QWMRT4").unwrap(), Seal::new("K7QWMRT4").unwrap());
        let stranger = Seal::new("K7QWMRT5").unwrap();
        assert_eq!(ana.room(), leo.room());
        assert_ne!(ana.room(), stranger.room());
        assert_ne!(ana.room(), ana.owner());
        assert_eq!(ana.room().unwrap().len(), 64);

        let (request, mark) = leo.close(b"posso entrar?", None).unwrap();
        assert!(!request.windows(5).any(|part| part == b"posso"));
        assert_eq!(ana.open(&request, None), Some((b"posso entrar?".to_vec(), mark)));
        assert_eq!(stranger.open(&request, None), None);
        let (answer, _) = ana.close(b"sim", Some(mark)).unwrap();
        assert_eq!(leo.open(&answer, Some(mark)).unwrap().0, b"sim");
        assert_eq!(leo.open(&answer, Some([7; NONCE_LEN])), None);
        assert_eq!(leo.open(&answer, None), None);
        let mut changed = request;
        *changed.last_mut().unwrap() ^= 1;
        assert_eq!(ana.open(&changed, None), None);
        assert_eq!(ana.open(&[1, 2], None), None);
    }
}
