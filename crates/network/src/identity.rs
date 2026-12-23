//! Prova de quem está do outro lado, de uma chamada para outra.
//!
//! Cada computador tem uma chave. Ao se ligar, cada um assina as impressões digitais dos dois
//! lados daquela conexão. Quem estivesse no meio teria outras impressões, e a assinatura não
//! serviria. Ela também não serve para nenhuma outra conexão.

use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use bandolargo_protocol::{PublicKey, group_letters};

const PURPOSE: &[u8] = b"BandoLargo identidade 1\0";

/// A chave deste computador.
pub struct Identity(Ed25519KeyPair);

impl std::fmt::Debug for Identity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Identity({})", self.key())
    }
}

/// As impressões digitais de uma conexão, vistas de um lado.
#[derive(Debug, Clone, Default)]
pub struct Prints {
    pub mine: Option<String>,
    pub theirs: Option<String>,
}

/// O que uma pessoa assina: a impressão dela e a do outro lado, nesta ordem.
fn statement(signer: &str, other: &str) -> Vec<u8> {
    [PURPOSE, signer.as_bytes(), b"\0", other.as_bytes()].concat()
}

/// A impressão digital anunciada em uma proposta ou resposta.
pub fn print_of(sdp: &str) -> Option<String> {
    let line = sdp.lines().find_map(|line| line.trim().strip_prefix("a=fingerprint:"))?;
    Some(line.trim().to_ascii_lowercase())
}

impl Identity {
    /// Uma chave nova. O segredo precisa ficar guardado para a pessoa ser reconhecida depois.
    ///
    /// # Errors
    /// Quando o sistema não consegue sortear.
    pub fn new_seed() -> crate::Result<[u8; 32]> {
        let mut seed = [0; 32];
        aws_lc_rs::rand::fill(&mut seed).map_err(|_| "sem números aleatórios")?;
        Ok(seed)
    }

    pub fn from_seed(seed: &[u8]) -> Option<Self> {
        Ed25519KeyPair::from_seed_unchecked(seed).ok().map(Self)
    }

    pub fn key(&self) -> PublicKey {
        let mut key = [0; 32];
        key.copy_from_slice(self.0.public_key().as_ref());
        PublicKey(key)
    }

    pub(crate) fn sign(&self, message: &[u8]) -> Vec<u8> {
        self.0.sign(message).as_ref().to_vec()
    }

    pub(crate) fn prove(&self, prints: &Prints) -> Option<Vec<u8>> {
        let statement = statement(prints.mine.as_ref()?, prints.theirs.as_ref()?);
        Some(self.0.sign(&statement).as_ref().to_vec())
    }
}

/// O outro lado tem mesmo esta chave, e está nesta conexão.
pub fn is_proven(key: PublicKey, proof: &[u8], prints: &Prints) -> bool {
    let (Some(mine), Some(theirs)) = (&prints.mine, &prints.theirs) else { return false };
    UnparsedPublicKey::new(&ED25519, key.0).verify(&statement(theirs, mine), proof).is_ok()
}

/// Código curto para duas pessoas compararem em voz alta: 60 bits do resumo da chave.
pub fn code(key: PublicKey) -> String {
    group_letters(digest(&SHA256, &key.0).as_ref(), 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_right_connection_proves_who_it_is() {
        let ana = Identity::from_seed(&Identity::new_seed().unwrap()).unwrap();
        let prints = |mine: &str, theirs: &str| Prints {
            mine: Some(mine.into()),
            theirs: Some(theirs.into()),
        };
        let proof = ana.prove(&prints("aa", "bb")).unwrap();
        assert!(is_proven(ana.key(), &proof, &prints("bb", "aa")));
        // Repetida em outra conexão, ou devolvida a ela mesma.
        assert!(!is_proven(ana.key(), &proof, &prints("cc", "aa")));
        assert!(!is_proven(ana.key(), &proof, &prints("aa", "bb")));
        assert!(!is_proven(ana.key(), &proof, &Prints::default()));
        let eve = Identity::from_seed(&Identity::new_seed().unwrap()).unwrap();
        assert!(!is_proven(eve.key(), &proof, &prints("bb", "aa")));
        assert_eq!(code(ana.key()).len(), 14);
        assert_ne!(code(ana.key()), code(eve.key()));
    }

    #[test]
    fn finds_the_print_in_the_offer() {
        let sdp = "v=0\r\na=fingerprint:sha-256 AB:CD\r\na=x\r\n";
        assert_eq!(print_of(sdp).unwrap(), "sha-256 ab:cd");
        assert_eq!(print_of("v=0"), None);
    }
}
