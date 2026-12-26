//! Uma tecla, ou botão do mouse, com ou sem Ctrl, Alt, Shift e Windows.

use std::fmt;
use std::str::FromStr;

use crate::keys;

pub const ESCAPE: u16 = 0x1B;
/// Cada modificador: nome no arquivo e os códigos da esquerda e da direita.
const MODIFIERS: [(&str, [u16; 2]); 4] =
    [("ctrl", [0xA2, 0xA3]), ("alt", [0xA4, 0xA5]), ("shift", [0xA0, 0xA1]), ("win", [0x5B, 0x5C])];

/// Atalho escolhido. No arquivo, `ctrl+shift+4D`, com o código da tecla em hexadecimal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Combo {
    pub(crate) key: u16,
    /// Na ordem de [`MODIFIERS`].
    with: [bool; 4],
}

pub fn is_modifier(key: u16) -> bool {
    MODIFIERS.iter().any(|(_, sides)| sides.contains(&key))
}

/// Teclas que podem virar atalho. Os botões principais do mouse ficam de fora, e também os
/// códigos genéricos de Shift, Ctrl e Alt, que repetem os da esquerda e da direita, e os que o
/// Windows usa para escrita por métodos de entrada.
pub fn choosable() -> impl Iterator<Item = u16> {
    (0x04..=0xFE)
        .filter(|key| !matches!(key, 0x10..=0x12 | 0x1B | 0x07 | 0x0A | 0x0B | 0xE5 | 0xE7))
}

impl Combo {
    pub(crate) const fn alone(key: u16) -> Self {
        Self { key, with: [false; 4] }
    }

    pub(crate) fn pressed_with(key: u16, is_down: impl Fn(u16) -> bool) -> Self {
        Self { key, with: MODIFIERS.map(|(_, sides)| sides.iter().any(|side| is_down(*side))) }
    }

    pub(crate) fn modifiers(&self) -> usize {
        self.with.iter().filter(|with| **with).count()
    }

    pub(crate) fn is_held(&self, is_down: impl Fn(u16) -> bool) -> bool {
        let held = |sides: [u16; 2]| sides.iter().any(|side| is_down(*side));
        is_down(self.key)
            && MODIFIERS.iter().zip(self.with).all(|((_, sides), with)| !with || held(*sides))
    }

    /// O botão lateral do mouse, de avançar ou de voltar.
    pub const fn is_side(&self, forward: bool) -> bool {
        self.key == if forward { 0x06 } else { 0x05 }
    }

    /// Ctrl com esta letra.
    pub fn is_ctrl_with(&self, letter: char) -> bool {
        self.with == [true, false, false, false] && u32::from(self.key) == u32::from(letter)
    }

    /// Se escrever um texto aperta esta tecla: letra, número, espaço ou sinal, sem Ctrl nem Alt.
    pub const fn is_typing(&self) -> bool {
        let is_text = matches!(
            self.key,
            0x08 | 0x0D | 0x20 | 0x30..=0x39 | 0x41..=0x5A | 0x60..=0x6F | 0xBA..=0xC0 | 0xDB..=0xDF | 0xE2
        );
        is_text && !self.with[0] && !self.with[1] && !self.with[3]
    }

    /// Como a pessoa conhece as teclas, no idioma do teclado dela. `mouse` nomeia um botão.
    pub fn name(&self, mouse: impl Fn(u16) -> String) -> String {
        let key = match self.key {
            0x04 => mouse(3),
            0x05 => mouse(4),
            0x06 => mouse(5),
            // O Windows não tem nome para estas, que muitos mouses e teclados de jogo enviam.
            key @ 0x7C..=0x87 => format!("F{}", key - 0x6F),
            key => keys::name(key).unwrap_or_else(|| format!("{key:02X}")),
        };
        const NAMES: [&str; 4] = if cfg!(target_os = "macos") {
            ["Control", "Option", "Shift", "Command"]
        } else {
            ["Ctrl", "Alt", "Shift", "Win"]
        };
        let with = NAMES.into_iter().zip(self.with);
        let mut parts: Vec<_> =
            with.filter(|(_, with)| *with).map(|(name, _)| name.to_owned()).collect();
        parts.push(key);
        parts.join(" + ")
    }
}

impl fmt::Display for Combo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for ((name, _), _) in MODIFIERS.iter().zip(self.with).filter(|(_, with)| *with) {
            write!(f, "{name}+")?;
        }
        write!(f, "{:02X}", self.key)
    }
}

impl FromStr for Combo {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let mut parts: Vec<_> = text.split('+').collect();
        let key = u16::from_str_radix(parts.pop().ok_or(())?, 16).map_err(|_| ())?;
        if !choosable().any(|known| known == key) {
            return Err(());
        }
        let mut combo = Self::alone(key);
        for part in parts {
            let index = MODIFIERS.iter().position(|(name, _)| *name == part).ok_or(())?;
            combo.with[index] = true;
        }
        Ok(combo)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_round_trips_and_rejects_nonsense() {
        for text in ["56", "ctrl+4D", "ctrl+alt+shift+win+70", "05", "A3"] {
            assert_eq!(text.parse::<Combo>().unwrap().to_string(), text);
        }
        for text in ["", "ctrl", "ctrl+", "01", "1B", "10", "FFFF", "super+4D", "zz"] {
            assert!(text.parse::<Combo>().is_err(), "{text}");
        }
    }

    #[test]
    fn game_keys_have_names() {
        let name = |text: &str| text.parse::<Combo>().unwrap().name(|_| String::new());
        assert_eq!(
            (name("7C"), name("ctrl+87")),
            (
                "F13".into(),
                format!("{} + F24", if cfg!(target_os = "macos") { "Control" } else { "Ctrl" })
            )
        );
    }

    #[test]
    fn typing_keys_are_told_apart() {
        let combo = |text: &str| text.parse::<Combo>().unwrap();
        assert!(combo("56").is_typing() && combo("shift+56").is_typing());
        assert!(
            !combo("ctrl+56").is_typing() && !combo("70").is_typing() && !combo("05").is_typing()
        );
        assert!(combo("ctrl+4D").is_ctrl_with('M') && !combo("4D").is_ctrl_with('M'));
        assert!(!combo("ctrl+shift+4D").is_ctrl_with('M'));
    }

    #[cfg(windows)]
    #[test]
    fn names_are_readable() {
        let name =
            |text: &str| text.parse::<Combo>().unwrap().name(|index| format!("Mouse {index}"));
        assert_eq!(name("ctrl+4D"), "Ctrl + M");
        assert_eq!(name("70"), "F1");
        assert_eq!(name("05"), "Mouse 4");
        assert!(name("20").len() > 2 && name("25") != name("64"));
    }
}
