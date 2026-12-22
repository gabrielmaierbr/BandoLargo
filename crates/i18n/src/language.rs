use std::fmt;

use crate::{Texts, en, es, ptbr};

/// Idiomas disponíveis, na ordem em que aparecem no seletor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Language {
    English,
    Spanish,
    PortugueseBrazil,
}

impl Language {
    pub const ALL: [Self; 3] = [Self::English, Self::Spanish, Self::PortugueseBrazil];

    /// Idioma do sistema, ou inglês quando não houver tradução para ele.
    #[must_use]
    pub fn detect() -> Self {
        sys_locale::get_locales()
            .find_map(|locale| Self::from_locale(&locale))
            .unwrap_or(Self::English)
    }

    /// Reconhece códigos como `pt-BR`, `es_MX.UTF-8` ou `en`.
    #[must_use]
    pub fn from_locale(locale: &str) -> Option<Self> {
        let language = locale.split(['-', '_', '.', '@']).next()?;
        match language.to_ascii_lowercase().as_str() {
            "en" => Some(Self::English),
            "es" => Some(Self::Spanish),
            "pt" => Some(Self::PortugueseBrazil),
            _ => None,
        }
    }

    /// Código estável, para gravar a escolha nas configurações.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Spanish => "es",
            Self::PortugueseBrazil => "pt-BR",
        }
    }

    /// Nome do idioma escrito nele mesmo.
    #[must_use]
    pub const fn native_name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Spanish => "Español",
            Self::PortugueseBrazil => "Português (Brasil)",
        }
    }

    #[must_use]
    pub const fn texts(self) -> &'static Texts {
        match self {
            Self::English => &en::TEXTS,
            Self::Spanish => &es::TEXTS,
            Self::PortugueseBrazil => &ptbr::TEXTS,
        }
    }

    /// Número com o separador decimal do idioma.
    #[must_use]
    pub fn decimal(self, value: f64, places: usize) -> String {
        let number = format!("{value:.places$}");
        match self {
            Self::English => number,
            Self::Spanish | Self::PortugueseBrazil => number.replace('.', ","),
        }
    }
}

impl fmt::Display for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.native_name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_regional_variants() {
        let cases = [
            ("pt-BR", Some(Language::PortugueseBrazil)),
            ("pt_PT.UTF-8", Some(Language::PortugueseBrazil)),
            ("es-419", Some(Language::Spanish)),
            ("EN_us", Some(Language::English)),
            ("fr-FR", None),
            ("C", None),
            ("", None),
        ];
        for (locale, expected) in cases {
            assert_eq!(Language::from_locale(locale), expected, "{locale}");
        }
    }

    #[test]
    fn code_round_trips() {
        for language in Language::ALL {
            assert_eq!(Language::from_locale(language.code()), Some(language));
        }
    }

    #[test]
    fn decimal_separator_follows_language() {
        assert_eq!(Language::English.decimal(59.94, 1), "59.9");
        assert_eq!(Language::Spanish.decimal(59.94, 1), "59,9");
        assert_eq!(Language::PortugueseBrazil.decimal(59.94, 1), "59,9");
    }
}
