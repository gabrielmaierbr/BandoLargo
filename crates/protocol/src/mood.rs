//! Como a pessoa quer aparecer para os outros.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Mood {
    #[default]
    Online,
    Away,
    /// Nada toca, e ninguém consegue chamar.
    Busy,
    /// Aparece como se estivesse fora.
    Invisible,
}

impl Mood {
    pub const ALL: [Self; 4] = [Self::Online, Self::Away, Self::Busy, Self::Invisible];

    /// O nome nos arquivos.
    pub const fn code(self) -> &'static str {
        match self {
            Self::Online => "online",
            Self::Away => "ausente",
            Self::Busy => "ocupado",
            Self::Invisible => "invisivel",
        }
    }

    /// Um nome desconhecido, de uma versão mais nova, conta como online.
    pub fn from_code(code: &str) -> Self {
        Self::ALL.into_iter().find(|mood| mood.code() == code).unwrap_or_default()
    }

    pub const fn is_visible(self) -> bool {
        !matches!(self, Self::Invisible)
    }
}

/// O que se conta aos amigos.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presence {
    pub mood: Mood,
    /// O jogo aberto, e há quantos segundos.
    #[serde(default)]
    pub playing: Option<(String, u32)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mood_comes_back_from_its_name() {
        for mood in Mood::ALL {
            assert_eq!(Mood::from_code(mood.code()), mood);
        }
        assert_eq!(Mood::from_code("de férias"), Mood::Online);
    }
}
