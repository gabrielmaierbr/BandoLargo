//! Os computadores que podem usar uma conta.
//!
//! A conta é uma chave, e todos os computadores dela a têm. Por isso ela sozinha não basta para tirar
//! um deles: cada computador tem também a dele, e a lista das que valem é assinada pela conta e por
//! uma terceira, a guardiã, que só o computador principal tem. Quem vê a lista uma vez passa a exigir
//! que as próximas venham da mesma guardiã. Quem ficou de fora continua com a chave da conta, mas não
//! consegue fazer uma lista em que esteja.

use aws_lc_rs::rand::fill;
use aws_lc_rs::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use serde::{Deserialize, Serialize};

use crate::who::PublicKey;

const LIST: &[u8] = b"BandoLargo computadores 1\0";
const PROOF: &[u8] = b"BandoLargo este computador 1\0";

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.is_ascii() || text.len() != 128 {
        return None;
    }
    (0..64).map(|at| u8::from_str_radix(&text[2 * at..2 * at + 2], 16).ok()).collect()
}

fn is_signed(key: PublicKey, message: &[u8], signature: &str) -> bool {
    let verify = |it: Vec<u8>| UnparsedPublicKey::new(&ED25519, key.0).verify(message, &it).is_ok();
    unhex(signature).is_some_and(verify)
}

/// Um segredo e a chave que sai dele.
pub struct Pair {
    seed: [u8; 32],
    keys: Ed25519KeyPair,
}

impl std::fmt::Debug for Pair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pair({})", self.public())
    }
}

impl Pair {
    pub fn random() -> Option<Self> {
        let mut seed = [0; 32];
        fill(&mut seed).ok()?;
        Self::from_seed(seed)
    }

    pub fn from_seed(seed: [u8; 32]) -> Option<Self> {
        Some(Self { seed, keys: Ed25519KeyPair::from_seed_unchecked(&seed).ok()? })
    }

    pub const fn seed(&self) -> [u8; 32] {
        self.seed
    }

    pub fn public(&self) -> PublicKey {
        let mut key = [0; 32];
        key.copy_from_slice(self.keys.public_key().as_ref());
        PublicKey(key)
    }

    fn sign(&self, message: &[u8]) -> String {
        hex(self.keys.sign(message).as_ref())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Roster {
    /// Cresce a cada mudança. Vale a maior.
    pub version: u32,
    pub keeper: PublicKey,
    pub devices: Vec<PublicKey>,
    by_account: String,
    by_keeper: String,
}

impl Roster {
    pub const MOST: usize = 10;

    fn statement(version: u32, keeper: PublicKey, devices: &[PublicKey]) -> Vec<u8> {
        let mut all = [LIST, &version.to_be_bytes(), &keeper.0].concat();
        devices.iter().for_each(|device| all.extend(device.0));
        all
    }

    pub fn new(account: &Pair, keeper: &Pair, version: u32, devices: Vec<PublicKey>) -> Self {
        let statement = Self::statement(version, keeper.public(), &devices);
        Self {
            version,
            keeper: keeper.public(),
            devices,
            by_account: account.sign(&statement),
            by_keeper: keeper.sign(&statement),
        }
    }

    /// Foi mesmo esta conta que a fez, com a guardiã que está nela.
    pub fn is_from(&self, account: PublicKey) -> bool {
        let statement = Self::statement(self.version, self.keeper, &self.devices);
        (1..=Self::MOST).contains(&self.devices.len())
            && is_signed(account, &statement, &self.by_account)
            && is_signed(self.keeper, &statement, &self.by_keeper)
    }

    /// Vale no lugar da que já se conhecia. As duas já foram conferidas.
    pub fn replaces(&self, old: &Self) -> bool {
        self.keeper == old.keeper && self.version > old.version
    }
}

/// O que um computador vinculado mostra: a lista, e a prova de que é um dos que estão nela.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Badge {
    pub roster: Roster,
    pub device: PublicKey,
    /// Assina onde ela vale: esta conexão, ou este servidor.
    proof: String,
}

/// Este computador, vinculado a uma conta.
#[derive(Debug)]
pub struct Linked {
    pub device: Pair,
    pub roster: Roster,
}

impl Linked {
    /// `place` precisa ser só daquela conversa, para a prova não servir em outra.
    pub fn badge(&self, place: &[u8]) -> Badge {
        let proof = self.device.sign(&[PROOF, place].concat());
        Badge { roster: self.roster.clone(), device: self.device.public(), proof }
    }
}

/// O que se conclui de alguém que provou ter a chave de uma conta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// Pode ser quem diz: a conta não tem lista, ou este computador está nela.
    pub is_welcome: bool,
    /// A lista que vale agora, se houver.
    pub roster: Option<Roster>,
}

/// `known` é a lista que já se conhecia desta conta.
pub fn judge(
    account: PublicKey,
    known: Option<&Roster>,
    badge: Option<&Badge>,
    place: &[u8],
) -> Verdict {
    let badge = badge.filter(|badge| badge.roster.is_from(account));
    let shown = badge.map(|badge| &badge.roster);
    let newest = match (known, shown) {
        (Some(known), Some(shown)) if shown.replaces(known) => Some(shown),
        (Some(known), _) => Some(known),
        (None, shown) => shown,
    };
    let is_welcome = newest.is_none_or(|roster| {
        badge.is_some_and(|badge| {
            roster.devices.contains(&badge.device)
                && is_signed(badge.device, &[PROOF, place].concat(), &badge.proof)
        })
    });
    Verdict { is_welcome, roster: newest.cloned() }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Com outra palavra aqui, os computadores vinculados deixariam de valer.
    #[test]
    fn words_inside_the_math_never_change() {
        assert_eq!(brand::print(&[LIST, PROOF]), 0xa493_806f_d5a9_30a2);
    }

    fn pairs<const N: usize>() -> [Pair; N] {
        [(); N].map(|()| Pair::random().unwrap())
    }

    #[test]
    fn who_was_unlinked_stays_out() {
        let [account, keeper, main, laptop] = pairs();
        let me = account.public();
        let all = |version, devices: &[&Pair]| {
            Roster::new(&account, &keeper, version, devices.iter().map(|it| it.public()).collect())
        };
        let (both, one) = (all(1, &[&main, &laptop]), all(2, &[&main]));
        let on_main = Linked { device: main, roster: one.clone() };
        let on_laptop = Linked { device: laptop, roster: both.clone() };
        let sees = |known: Option<&Roster>, linked: Option<&Linked>| {
            judge(me, known, linked.map(|it| it.badge(b"aqui")).as_ref(), b"aqui")
        };
        // Sem lista nenhuma, tudo continua como sempre.
        assert_eq!(sees(None, None), Verdict { is_welcome: true, roster: None });
        // Quem ainda não soube da mudança aceita os dois.
        assert!(
            sees(None, Some(&on_laptop)).is_welcome
                && sees(Some(&both), Some(&on_laptop)).is_welcome
        );
        // O principal traz a lista nova, e daí em diante o outro não passa, nem calando.
        assert_eq!(
            sees(Some(&both), Some(&on_main)),
            Verdict { is_welcome: true, roster: Some(one.clone()) }
        );
        for linked in [None, Some(&on_laptop)] {
            assert_eq!(
                sees(Some(&one), linked),
                Verdict { is_welcome: false, roster: Some(one.clone()) }
            );
        }
        // A prova só vale onde foi feita.
        let stolen = on_main.badge(b"outro lugar");
        assert!(!judge(me, Some(&one), Some(&stolen), b"aqui").is_welcome);
    }

    #[test]
    fn the_account_key_alone_does_not_make_a_list() {
        let [account, keeper, main, thief, theirs] = pairs();
        let me = account.public();
        let mine = Roster::new(&account, &keeper, 1, vec![main.public()]);
        // Tem a chave da conta, e inventa uma guardiã.
        let forged = Roster::new(&account, &theirs, 99, vec![thief.public()]);
        assert!(forged.is_from(me) && !forged.replaces(&mine));
        let thief = Linked { device: thief, roster: forged };
        let verdict = judge(me, Some(&mine), Some(&thief.badge(b"x")), b"x");
        assert_eq!(verdict, Verdict { is_welcome: false, roster: Some(mine.clone()) });
        // Mexida, ou de outra conta, ela não vale nada.
        let mut changed = mine.clone();
        changed.devices.push(thief.device.public());
        assert!(!changed.is_from(me) && !mine.is_from(theirs.public()));
        let mut newer = mine.clone();
        newer.version += 1;
        assert!(!newer.is_from(me));
        // Vai e volta em JSON.
        let text = serde_json::to_string(&mine).unwrap();
        assert_eq!(serde_json::from_str::<Roster>(&text).unwrap(), mine);
    }
}
