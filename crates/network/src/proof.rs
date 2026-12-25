//! Assinatura do que cada pessoa escreve, para valer também fora da chamada.
//!
//! A conexão já prova quem fala, mas só para quem está nela. A assinatura vai com a mensagem: quem
//! a guardou consegue mostrar depois que foi aquela chave que escreveu aquilo, naquela hora.

use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use bandolargo_protocol::{PublicKey, Signed};
use serde::{Deserialize, Serialize};

use crate::Identity;

const PURPOSE: &[u8] = b"BandoLargo mensagem 1\0";

/// O que foi assinado, por inteiro.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Statement {
    /// Milésimos desde 1970, no relógio de quem escreveu.
    pub at: u64,
    /// Nome da sala, como quem escreveu a via.
    pub room: String,
    /// Número da mensagem nesta chamada.
    pub number: u32,
    /// Em particular, para quem tem esta chave.
    pub to: Option<PublicKey>,
    pub content: Content,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Content {
    Text(String),
    /// Nome, tamanho e SHA-256, em hexadecimal. Nunca o arquivo.
    File {
        name: String,
        size: u64,
        sha256: String,
    },
}

/// Uma frase, de quem é e a prova.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proof {
    pub statement: Statement,
    pub key: PublicKey,
    /// Em hexadecimal.
    pub signature: String,
}

/// Sempre os mesmos bytes para a mesma frase.
fn bytes(statement: &Statement) -> Vec<u8> {
    // Tipos simples: a conversão não falha.
    [PURPOSE, &serde_json::to_vec(statement).unwrap_or_default()].concat()
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.is_ascii() || !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok()).collect()
}

impl Content {
    pub fn file(name: &str, size: u64, digest: &[u8; 32]) -> Self {
        Self::File { name: name.to_owned(), size, sha256: hex(digest) }
    }
}

impl Proof {
    pub(crate) fn sign(identity: &Identity, statement: Statement) -> Self {
        let signature = hex(&identity.sign(&bytes(&statement)));
        Self { statement, key: identity.key(), signature }
    }

    /// O que vai junto da mensagem. O resto quem recebe já tem.
    pub(crate) fn signed(&self) -> Signed {
        Signed {
            at: self.statement.at,
            room: self.statement.room.clone(),
            to: self.statement.to,
            signature: self.signature.clone(),
        }
    }

    /// Refaz a frase com o que chegou. `None` se a assinatura não for dela, ou se a mensagem foi
    /// escrita para outra pessoa.
    pub(crate) fn check(
        signed: Signed,
        key: PublicKey,
        me: Option<PublicKey>,
        number: u32,
        private: bool,
        content: Content,
    ) -> Option<Self> {
        let Signed { at, room, to, signature } = signed;
        if private != to.is_some() || (private && to != me) {
            return None;
        }
        let statement = Statement { at, room, number, to, content };
        Some(Self { statement, key, signature }).filter(Self::is_valid)
    }

    /// Confere de novo, para quem abre um registro guardado.
    pub fn is_valid(&self) -> bool {
        let Some(signature) = unhex(&self.signature) else { return false };
        let key = UnparsedPublicKey::new(&ED25519, self.key.0);
        key.verify(&bytes(&self.statement), &signature).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Com outra palavra aqui, o que já foi assinado deixaria de valer.
    #[test]
    fn words_inside_the_math_never_change() {
        assert_eq!(brand::print(&[PURPOSE]), 0xb0a0_19ae_aea4_44ec);
    }

    #[test]
    fn only_the_author_and_the_exact_words_pass() {
        let new = || Identity::from_seed(&Identity::new_seed().unwrap()).unwrap();
        let (ana, bia, eve) = (new(), new(), new());
        let text = |text: &str| Content::Text(text.into());
        let say = |to: Option<PublicKey>| {
            let statement = Statement {
                at: 1_790_000_000_123,
                room: "Sala".into(),
                number: 7,
                to,
                content: text("oi"),
            };
            Proof::sign(&ana, statement)
        };
        let (all, private) = (say(None), say(Some(bia.key())));
        let check = |proof: &Proof, key, me, number, is_private, content| {
            Proof::check(proof.signed(), key, me, number, is_private, content)
        };
        let me = Some(bia.key());
        assert_eq!(check(&all, ana.key(), me, 7, false, text("oi")), Some(all.clone()));
        assert_eq!(check(&private, ana.key(), me, 7, true, text("oi")), Some(private.clone()));
        // Outro texto, outro número, outra pessoa, ou uma privada mostrada como se fosse para todos.
        assert!(check(&all, ana.key(), me, 7, false, text("oi!")).is_none());
        assert!(check(&all, ana.key(), me, 8, false, text("oi")).is_none());
        assert!(check(&all, eve.key(), me, 7, false, text("oi")).is_none());
        assert!(check(&private, ana.key(), me, 7, false, text("oi")).is_none());
        assert!(check(&private, ana.key(), Some(eve.key()), 7, true, text("oi")).is_none());
        // Guardada e lida de volta, continua valendo. Mexida, não.
        let kept = serde_json::to_string(&all).unwrap();
        let mut read: Proof = serde_json::from_str(&kept).unwrap();
        assert!(read.is_valid());
        read.statement.at += 1;
        assert!(!read.is_valid());
        read.signature = "zz".into();
        assert!(!read.is_valid());
    }
}
