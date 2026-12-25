//! Convites, o canal de quem está ausente, os bots e a música deles. Desde a 0.20.0.

use bandolargo_protocol::PublicKey;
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

    /// Separa o endereço do convite que vem depois dele: `bando.exemplo.com#K7QW-2MRT-XH4P`.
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
    fn an_address_may_carry_an_invitation() {
        let split = Invitation::split;
        assert_eq!(split(" bando.exemplo.com "), ("bando.exemplo.com", None));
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
