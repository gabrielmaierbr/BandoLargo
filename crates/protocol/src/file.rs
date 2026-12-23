//! Combinado sobre um arquivo. O conteúdo vai por outro canal, em [`Block`].

use serde::{Deserialize, Serialize};

use crate::control::Signed;

/// O número é de quem oferece o arquivo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileNote {
    // De quem oferece.
    Offer {
        number: u32,
        name: String,
        size: u64,
        /// Só para quem recebe, e não para a sala toda.
        private: bool,
        /// Número da mensagem de que faz parte. Zero, vai sozinho. As versões até a 0.8.0 não
        /// mandam, e mostram cada arquivo em separado.
        #[serde(default)]
        group: u32,
    },
    /// SHA-256 do arquivo inteiro.
    Digest {
        number: u32,
        digest: [u8; 32],
        /// Falta nas versões até a 0.8.0.
        #[serde(default)]
        signed: Option<Signed>,
    },
    /// Desistiu de mandar, ou não consegue mais ler.
    Withdraw { number: u32 },
    /// Pausa ou retoma de quem oferece.
    Hold { number: u32, on: bool },
    // De quem recebe.
    /// Aceita, ou retoma depois de uma queda, a partir deste byte.
    Take { number: u32, from: u64 },
    /// Já gravou até aqui.
    Got { number: u32, upto: u64 },
    /// Não quer, ou não quer mais.
    Refuse { number: u32 },
    /// Pausa ou retoma de quem recebe.
    Wait { number: u32, on: bool },
    /// Conferido e guardado.
    Kept { number: u32 },
    /// Não conseguiu gravar, ou o conteúdo não confere.
    Broken { number: u32 },
}

/// Pedaço de um arquivo, em binário: número, posição e conteúdo.
#[derive(Debug, PartialEq, Eq)]
pub struct Block {
    pub number: u32,
    pub offset: u64,
    pub data: Vec<u8>,
}

const HEADER: usize = 12;

impl Block {
    pub fn encode(number: u32, offset: u64, data: &[u8]) -> Vec<u8> {
        [&number.to_be_bytes()[..], &offset.to_be_bytes(), data].concat()
    }

    pub fn decode(mut message: Vec<u8>) -> Option<Self> {
        let number = u32::from_be_bytes(*message.first_chunk()?);
        let offset = u64::from_be_bytes(message.get(4..HEADER)?.try_into().ok()?);
        let data = message.split_off(HEADER);
        Some(Self { number, offset, data })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_versions_still_understand_offers() {
        let old = r#"{"Offer":{"number":3,"name":"a.png","size":9,"private":false}}"#;
        let offer = |group| FileNote::Offer {
            number: 3,
            name: "a.png".into(),
            size: 9,
            private: false,
            group,
        };
        assert_eq!(serde_json::from_str::<FileNote>(old).unwrap(), offer(0));
        let new = serde_json::to_string(&offer(2)).unwrap();
        assert_eq!(serde_json::from_str::<FileNote>(&new).unwrap(), offer(2));
    }

    #[test]
    fn blocks_round_trip() {
        let encoded = Block::encode(7, u64::MAX, b"abc");
        let block = Block { number: 7, offset: u64::MAX, data: b"abc".to_vec() };
        assert_eq!(Block::decode(encoded), Some(block));
        assert_eq!(Block::decode(vec![0; 11]), None);
        assert!(Block::decode(vec![0; 12]).unwrap().data.is_empty());
    }
}
