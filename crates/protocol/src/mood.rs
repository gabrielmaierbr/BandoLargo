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
    /// O que toca no Spotify. Desde a 0.21.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listening: Option<Tune>,
    /// O ícone do jogo, em base64: [`GAME_ICON`] pontos de lado, em RGBA, sem formato de arquivo. Quem
    /// recebe não abre nada: só confere o tamanho. Desde a 0.22.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

/// Lado do ícone de um jogo, em pontos.
pub const GAME_ICON: u32 = 40;

/// Uma faixa, como vai aos amigos.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tune {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Em que ponto está e quanto dura, em milésimos. Sem duração, não se sabe.
    pub at: u32,
    pub length: u32,
    /// A capa, pequena, em base64.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
}

impl Tune {
    /// Letras de cada um dos textos.
    pub const LONGEST: usize = 80;
    /// A capa, em bytes.
    pub const MOST_COVER: usize = 12 * 1024;
    /// Mais longa que isto não é uma faixa.
    pub const LASTS: u32 = 24 * 60 * 60 * 1000;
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
