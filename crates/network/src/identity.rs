//! Prova de quem está do outro lado, de uma chamada para outra.
//!
//! Cada computador tem uma chave. Ao se ligar, cada um assina as impressões digitais dos dois
//! lados daquela conexão. Quem estivesse no meio teria outras impressões, e a assinatura não
//! serviria. Ela também não serve para nenhuma outra conexão.

use aws_lc_rs::agreement::{self, X25519};
use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use bandolargo_protocol::{Approach, PublicKey, group_letters};

use crate::friends::{hex, unhex};
use crate::seal::Seal;

const PURPOSE: &[u8] = b"BandoLargo identidade 1\0";
const KNOCK: &[u8] = b"BandoLargo batida 1\0";
const FRIENDSHIP: &[u8] = b"BandoLargo amigo 1\0";

/// A chave deste computador, e o que sai do mesmo segredo.
pub struct Identity {
    signer: Ed25519KeyPair,
    /// Abre o que os amigos lacram para mim.
    mailbox: agreement::PrivateKey,
    /// Prova, para os pontos de encontro, que a minha porta é minha.
    door: String,
}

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

impl Prints {
    /// Esta conexão, para quem está deste lado provar algo nela.
    pub(crate) fn mine_first(&self) -> Option<Vec<u8>> {
        Some(statement(self.mine.as_ref()?, self.theirs.as_ref()?))
    }

    /// E como o outro lado a vê.
    pub(crate) fn theirs_first(&self) -> Option<Vec<u8>> {
        Some(statement(self.theirs.as_ref()?, self.mine.as_ref()?))
    }
}

/// A impressão digital anunciada em uma proposta ou resposta. Duas diferentes não valem: alguém no
/// meio anunciaria a de outra pessoa ao lado da dele.
pub fn print_of(sdp: &str) -> Option<String> {
    let all = sdp.lines().filter_map(|line| {
        let line = line.trim().to_ascii_lowercase();
        Some(line.strip_prefix("a=fingerprint:")?.trim().to_owned())
    });
    let mut all: Vec<_> = all.collect();
    all.dedup();
    if all.len() == 1 { all.pop() } else { None }
}

/// O que assina quem bate na porta de uma sala. Só serve para esta proposta: repetida por outra
/// pessoa, a conexão se formaria com quem a assinou.
fn knock(secret: &str, offer: &str) -> Option<Vec<u8>> {
    Some([KNOCK, secret.as_bytes(), b"\0", print_of(offer)?.as_bytes()].concat())
}

/// Quem bateu com esta proposta tem mesmo esta chave.
pub fn is_knock_of(key: PublicKey, proof: &str, secret: &str, offer: &str) -> bool {
    let (Some(proof), Some(statement)) = (unhex(proof), knock(secret, offer)) else { return false };
    UnparsedPublicKey::new(&ED25519, key.0).verify(&statement, &proof).is_ok()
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
        let derived = |purpose: &[u8]| digest(&SHA256, &[purpose, b"\0", seed].concat());
        Some(Self {
            signer: Ed25519KeyPair::from_seed_unchecked(seed).ok()?,
            mailbox: agreement::PrivateKey::from_private_key(
                &X25519,
                derived(b"BandoLargo caixa 1").as_ref(),
            )
            .ok()?,
            door: hex(derived(b"BandoLargo porta 1").as_ref()),
        })
    }

    pub fn key(&self) -> PublicKey {
        let mut key = [0; 32];
        key.copy_from_slice(self.signer.public_key().as_ref());
        PublicKey(key)
    }

    pub(crate) fn sign(&self, message: &[u8]) -> Vec<u8> {
        self.signer.sign(message).as_ref().to_vec()
    }

    pub(crate) fn prove(&self, prints: &Prints) -> Option<Vec<u8>> {
        let statement = statement(prints.mine.as_ref()?, prints.theirs.as_ref()?);
        Some(self.sign(&statement))
    }

    pub(crate) fn knock(&self, secret: &str, offer: &str) -> Option<String> {
        Some(hex(&self.sign(&knock(secret, offer)?)))
    }

    pub(crate) fn door_pass(&self) -> String {
        self.door.clone()
    }

    /// Apresenta-se a quem tem este ID.
    /// O nome dos meus recados para este ID: sempre o mesmo, e não diz de quem são.
    pub(crate) fn letter(&self, to: &str) -> Option<String> {
        Seal::new(&format!("{}recado{to}", self.door_pass()))?.owner()
    }

    pub(crate) fn approach(&self, to: &str) -> Approach {
        let mut mailbox = [0; 32];
        if let Ok(public) = self.mailbox.compute_public_key() {
            mailbox.copy_from_slice(public.as_ref());
        }
        let mailbox = PublicKey(mailbox);
        let signature = hex(&self.sign(&friendship(mailbox, to)));
        Approach { key: self.key(), mailbox, signature, call: String::new() }
    }

    /// Segredo que só eu e essa pessoa sabemos calcular.
    pub(crate) fn pair(&self, key: PublicKey, mailbox: PublicKey) -> Option<String> {
        let theirs = agreement::UnparsedPublicKey::new(&X25519, mailbox.0);
        let (low, high) = (self.key().min(key), self.key().max(key));
        agreement::agree(&self.mailbox, theirs, (), |shared| {
            Ok(hex(digest(&SHA256, &[FRIENDSHIP, shared, &low.0, &high.0].concat()).as_ref()))
        })
        .ok()
    }
}

/// O outro lado tem mesmo esta chave, e está nesta conexão.
pub fn is_proven(key: PublicKey, proof: &[u8], prints: &Prints) -> bool {
    let (Some(mine), Some(theirs)) = (&prints.mine, &prints.theirs) else { return false };
    UnparsedPublicKey::new(&ED25519, key.0).verify(&statement(theirs, mine), proof).is_ok()
}

fn friendship(mailbox: PublicKey, to: &str) -> Vec<u8> {
    [FRIENDSHIP, &mailbox.0, to.as_bytes()].concat()
}

/// A caixa é mesmo de quem tem esta chave, e a apresentação foi feita para este ID.
pub fn is_mailbox_of(approach: &Approach, to: &str) -> bool {
    let Some(signature) = unhex(&approach.signature) else { return false };
    let signer = UnparsedPublicKey::new(&ED25519, approach.key.0);
    signer.verify(&friendship(approach.mailbox, to), &signature).is_ok()
}

/// Código curto para duas pessoas compararem em voz alta: 60 bits do resumo da chave.
pub fn code(key: PublicKey) -> String {
    group_letters(digest(&SHA256, &key.0).as_ref(), 3)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Com outra palavra aqui, a conta viraria outra, e nenhuma amizade se reconheceria.
    #[test]
    fn words_inside_the_math_never_change() {
        assert_eq!(brand::print(&[PURPOSE, KNOCK, FRIENDSHIP]), 0xf45c_8e2f_5a30_4b90);
        let me = Identity::from_seed(&[7; 32]).unwrap();
        let mailbox = me.approach("alguem").mailbox;
        assert_eq!(brand::print(&[&mailbox.0, me.door_pass().as_bytes()]), 0x8839_a4f1_7ea2_59e1);
    }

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
        let twice = format!("{sdp}m=audio\r\na=fingerprint:sha-256 AB:CD\r\n");
        assert_eq!(print_of(&twice).unwrap(), "sha-256 ab:cd");
        let two = format!("{sdp}m=audio\r\nA=Fingerprint:sha-256 EE:EE\r\n");
        assert_eq!(print_of(&two), None);
    }

    #[test]
    fn a_knock_belongs_to_one_person_one_invite_and_one_offer() {
        let new = || Identity::from_seed(&Identity::new_seed().unwrap()).unwrap();
        let (ana, eve) = (new(), new());
        let (offer, other) = ("a=fingerprint:sha-256 AA\r\n", "a=fingerprint:sha-256 BB\r\n");
        let proof = ana.knock("SENHA", offer).unwrap();
        assert!(is_knock_of(ana.key(), &proof, "SENHA", offer));
        assert!(!is_knock_of(eve.key(), &proof, "SENHA", offer));
        assert!(!is_knock_of(ana.key(), &proof, "OUTRA", offer));
        assert!(!is_knock_of(ana.key(), &proof, "SENHA", other));
        assert!(!is_knock_of(ana.key(), &proof, "SENHA", &format!("{offer}{other}")));
        assert!(!is_knock_of(ana.key(), "zz", "SENHA", offer));
    }
}
