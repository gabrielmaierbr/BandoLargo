//! Convites, o canal de quem está ausente, os bots e a música deles. Desde a 0.20.0. Ao vivo, desde a
//! 0.22.0.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use nekoyobu_protocol::PublicKey;
use serde::{Deserialize, Serialize};

use crate::{Key, Named};

/// Deixa entrar sem ninguém aceitar, até o prazo ou até acabarem os usos.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invitation {
    pub code: String,
    pub by: Named,
    /// Milésimos desde 1970. `None`: não vence.
    #[serde(default)]
    pub until: Option<u64>,
    /// Quantos ainda podem usá-lo. `None`: quantos quiserem.
    #[serde(default)]
    pub left: Option<u32>,
    /// O cargo de quem entra por ele.
    #[serde(default)]
    pub grade: Option<i64>,
}

impl Invitation {
    /// Valendo ao mesmo tempo.
    pub const MOST: usize = 50;
    pub const MOST_USES: u32 = 1000;
    /// Um ano, em horas.
    pub const LONGEST: u32 = 365 * 24;

    /// Separa o endereço do convite que vem depois dele: `turma.exemplo.com#K7QW-2MRT-XH4P`.
    pub fn split(text: &str) -> (&str, Option<&str>) {
        match text.trim().split_once('#') {
            Some((address, code)) => {
                (address.trim(), Some(code.trim()).filter(|it| !it.is_empty()))
            }
            None => (text.trim(), None),
        }
    }
}

/// Para onde vai quem fica parado em um canal de voz.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rest {
    pub voice: i64,
    pub minutes: u32,
}

impl Rest {
    pub const TIMES: [u32; 5] = [5, 10, 15, 30, 60];
}

/// Uma música que um bot põe em um canal de voz. Cada programa baixa o arquivo e o toca sozinho, a
/// partir do mesmo ponto.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Music {
    pub voice: i64,
    pub by: PublicKey,
    pub title: String,
    pub sha256: String,
    pub size: u64,
    /// Quanto ela dura, em milésimos.
    pub lasts: u64,
    /// Em que ponto está agora, em milésimos.
    #[serde(default)]
    pub at: u64,
    /// Não é um arquivo: chega aos poucos, em [`Piece`]. Um programa de antes vê uma música que já
    /// acabou, porque `lasts` vem zerado.
    #[serde(default)]
    pub live: bool,
}

/// Os pacotes de som que chegaram e ainda não tocaram.
pub type Stream = Arc<Mutex<VecDeque<Vec<u8>>>>;

/// Um pedaço de som ao vivo: pacotes de Opus, com dois lados e 10 ms cada um.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece(pub Vec<Vec<u8>>);

impl Piece {
    /// Pacotes em um pedaço: meio segundo.
    pub const PACKETS: usize = 50;
    /// Escrito, com folga. O servidor não abre um pedaço: só confere o tamanho.
    pub const BIGGEST: usize = 48 * 1024;
    /// O maior pacote que o Opus faz.
    const BIGGEST_PACKET: usize = 1275;

    /// Cada pacote depois do tamanho dele, em dois bytes.
    pub fn write(&self) -> String {
        let mut all = Vec::new();
        for packet in self.0.iter().filter(|it| (1..=Self::BIGGEST_PACKET).contains(&it.len())) {
            all.extend(u16::try_from(packet.len()).unwrap_or(0).to_be_bytes());
            all.extend(packet);
        }
        STANDARD.encode(all)
    }

    pub fn read(text: &str) -> Option<Self> {
        let all = STANDARD.decode(text).ok().filter(|_| text.len() <= Self::BIGGEST)?;
        let (mut packets, mut rest) = (Vec::new(), &all[..]);
        while let Some((size, after)) = rest.split_first_chunk::<2>() {
            let size = usize::from(u16::from_be_bytes(*size));
            if !(1..=Self::BIGGEST_PACKET).contains(&size) || packets.len() == 2 * Self::PACKETS {
                return None;
            }
            let (packet, after) = after.split_at_checked(size)?;
            packets.push(packet.to_vec());
            rest = after;
        }
        (rest.is_empty() && !packets.is_empty()).then_some(Self(packets))
    }
}

impl Music {
    pub const BIGGEST: u64 = 64 << 20;
    pub const LONGEST_TITLE: usize = 100;
}

/// O que liga um bot: onde fica o servidor, a chave dele e o segredo do bot. O segredo é sorteado no
/// programa de quem o cria, e o servidor nunca o vê.
#[derive(Clone, PartialEq, Eq)]
pub struct BotKey {
    pub address: String,
    pub server: PublicKey,
    pub seed: [u8; 32],
}

impl BotKey {
    const MARK: &'static str = "bot_";

    pub fn key(&self) -> Option<Key> {
        Key::from_seed(self.seed)
    }
}

impl std::fmt::Display for BotKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}#{}{}{}", self.address, Self::MARK, self.server, PublicKey(self.seed))
    }
}

/// Um registro de falha não pode levar o segredo.
impl std::fmt::Debug for BotKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("BotKey").field(&self.server).finish()
    }
}

impl std::str::FromStr for BotKey {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let (address, rest) = text.trim().rsplit_once('#').ok_or(())?;
        let rest = rest.strip_prefix(Self::MARK).filter(|it| it.is_ascii()).ok_or(())?;
        let (server, seed) = rest.split_at_checked(64).ok_or(())?;
        let read = |it: &str| it.parse::<PublicKey>().map_err(|_| ());
        Ok(Self { address: address.to_owned(), server: read(server)?, seed: read(seed)?.0 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_of_sound_comes_back_whole() {
        let piece = Piece(vec![vec![1; 160], vec![2], vec![3; 1275]]);
        let text = piece.write();
        assert_eq!(Piece::read(&text), Some(piece));
        // Cheio e no maior tamanho que se usa, cabe.
        let full = Piece(vec![vec![7; 640]; Piece::PACKETS]);
        assert!(full.write().len() < Piece::BIGGEST);
        for wrong in ["", "*", "AAA=", "AAU=", "AAUB", &STANDARD.encode([0, 0, 0, 1, 9])] {
            assert_eq!(Piece::read(wrong), None, "{wrong}");
        }
        assert_eq!(Piece::read(&Piece(vec![vec![1]; 101]).write()), None);
    }

    #[test]
    fn an_address_may_carry_an_invitation() {
        let split = Invitation::split;
        assert_eq!(split(" turma.exemplo.com "), ("turma.exemplo.com", None));
        assert_eq!(split("a.com:1#K7-QW "), ("a.com:1", Some("K7-QW")));
        assert_eq!(split("a.com#"), ("a.com", None));
    }

    #[test]
    fn a_bot_key_comes_back_whole_and_does_not_leak() {
        let bot = BotKey { address: "a.com:9".into(), server: PublicKey([1; 32]), seed: [7; 32] };
        let text = bot.to_string();
        assert_eq!(text.parse(), Ok(bot.clone()));
        assert!(!format!("{bot:?}").contains("0707"));
        for wrong in
            ["", "a.com", "a.com#bot_12", &text[..text.len() - 1], &text.replace("bot_", "")]
        {
            assert!(wrong.parse::<BotKey>().is_err(), "{wrong}");
        }
    }
}
