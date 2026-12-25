//! Carimbo de horário: o servidor assina que este resumo já existia nesta hora.
//!
//! Só o resumo sai daqui, e ele não revela nada do conteúdo. O servidor não guarda nada.

use aws_lc_rs::digest::{SHA256, digest};
use aws_lc_rs::signature::{ED25519, UnparsedPublicKey};
use serde::{Deserialize, Serialize};

use crate::friends::{hex, unhex};
use crate::meeting;

/// A parte pública da chave dos servidores. A outra só existe nos segredos deles.
pub const STAMP_KEY: &str = "9cdd095f7dd271abc0adbaf0f2ff56794f2232dfc225d33d7d2838e7d24e67ce";
const PURPOSE: &str = "BandoLargo carimbo 1";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    /// Milésimos desde 1970, no relógio do servidor.
    pub at: u64,
    /// SHA-256 do que foi carimbado, em hexadecimal.
    pub hash: String,
    pub signature: String,
}

impl Stamp {
    pub fn is_valid(&self) -> bool {
        let signed = format!("{PURPOSE}\0{}\0{}", self.at, self.hash);
        let (Some(key), Some(signature)) = (unhex(STAMP_KEY), unhex(&self.signature)) else {
            return false;
        };
        UnparsedPublicKey::new(&ED25519, key).verify(signed.as_bytes(), &signature).is_ok()
    }
}

/// Pede o carimbo ao primeiro servidor que responder. Demora até alguns segundos.
pub fn stamp(servers: &[String], hash: &[u8; 32]) -> Option<Stamp> {
    let hash = hex(hash);
    servers.iter().find_map(|server| {
        let (at, signature) = meeting::stamp(server, &hash)?;
        Some(Stamp { at, hash: hash.clone(), signature }).filter(Stamp::is_valid)
    })
}

/// Junta mais uma linha ao resumo das anteriores: SHA-256 do resumo de antes e do da linha.
pub fn link(before: &[u8; 32], line: &[u8; 32]) -> [u8; 32] {
    hash(&[*before, *line].concat())
}

pub fn hash(data: &[u8]) -> [u8; 32] {
    let mut hash = [0; 32];
    hash.copy_from_slice(digest(&SHA256, data).as_ref());
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Com outra palavra aqui, os carimbos já feitos deixariam de valer.
    #[test]
    fn words_inside_the_math_never_change() {
        assert_eq!(brand::print(&[PURPOSE.as_bytes()]), 0x4b79_3236_8054_e190);
    }

    /// Assinado fora do programa, com a chave de verdade.
    #[test]
    fn a_stamp_proves_only_its_own_hash_and_time() {
        let stamp = Stamp {
            at: 1_790_000_000_123,
            hash: "ab".repeat(32),
            signature: "831ede3ff8dec1998a548bf5330288558993158333300623592004af6368eff9\
                ca7f27b205e9a4938897edfadece1f55d9760d8ffe4252541172c4280261620f"
                .into(),
        };
        assert!(stamp.is_valid());
        assert!(!Stamp { at: stamp.at + 1, ..stamp.clone() }.is_valid());
        assert!(!Stamp { hash: "ac".repeat(32), ..stamp.clone() }.is_valid());
        assert!(!Stamp { signature: String::new(), ..stamp }.is_valid());
    }

    #[test]
    #[ignore = "usa os servidores de verdade"]
    fn the_real_servers_stamp() {
        for server in crate::MEETING_POINTS {
            let stamp = stamp(&[server.to_owned()], &hash(b"teste")).expect(server);
            println!("{server}: {stamp:?}");
        }
    }
}
