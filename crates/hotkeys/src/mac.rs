//! Perguntas ao Mac sobre uma tecla. Como nos outros sistemas, só pergunta: não escuta o teclado.
#![allow(unsafe_code)]

/// O que está apertado de verdade, e não o que outro programa simula.
const HARDWARE: i32 = 1;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceKeyState(source: i32, key: u16) -> bool;
    fn CGEventSourceButtonState(source: i32, button: u32) -> bool;
}

/// O lugar, em um teclado da Apple, de um código de tecla do Windows, que é o que fica gravado.
const fn place(key: u16) -> Option<u16> {
    Some(match key {
        0x08 => 0x33,
        0x09 => 0x30,
        0x0D => 0x24,
        0x14 => 0x39,
        0x1B => 0x35,
        0x20 => 0x31,
        0x21 => 0x74,
        0x22 => 0x79,
        0x23 => 0x77,
        0x24 => 0x73,
        0x25 => 0x7B,
        0x26 => 0x7E,
        0x27 => 0x7C,
        0x28 => 0x7D,
        // Insert é a tecla Help.
        0x2D => 0x72,
        0x2E => 0x75,
        // De 0 a 9.
        0x30 => 0x1D,
        0x31 => 0x12,
        0x32 => 0x13,
        0x33 => 0x14,
        0x34 => 0x15,
        0x35 => 0x17,
        0x36 => 0x16,
        0x37 => 0x1A,
        0x38 => 0x1C,
        0x39 => 0x19,
        // De A a Z.
        0x41 => 0x00,
        0x42 => 0x0B,
        0x43 => 0x08,
        0x44 => 0x02,
        0x45 => 0x0E,
        0x46 => 0x03,
        0x47 => 0x05,
        0x48 => 0x04,
        0x49 => 0x22,
        0x4A => 0x26,
        0x4B => 0x28,
        0x4C => 0x25,
        0x4D => 0x2E,
        0x4E => 0x2D,
        0x4F => 0x1F,
        0x50 => 0x23,
        0x51 => 0x0C,
        0x52 => 0x0F,
        0x53 => 0x01,
        0x54 => 0x11,
        0x55 => 0x20,
        0x56 => 0x09,
        0x57 => 0x0D,
        0x58 => 0x07,
        0x59 => 0x10,
        0x5A => 0x06,
        // Command, no lugar da tecla do Windows.
        0x5B => 0x37,
        0x5C => 0x36,
        // O teclado numérico.
        0x60 => 0x52,
        0x61 => 0x53,
        0x62 => 0x54,
        0x63 => 0x55,
        0x64 => 0x56,
        0x65 => 0x57,
        0x66 => 0x58,
        0x67 => 0x59,
        0x68 => 0x5B,
        0x69 => 0x5C,
        0x6A => 0x43,
        0x6B => 0x45,
        0x6D => 0x4E,
        0x6E => 0x41,
        0x6F => 0x4B,
        // De F1 a F20.
        0x70 => 0x7A,
        0x71 => 0x78,
        0x72 => 0x63,
        0x73 => 0x76,
        0x74 => 0x60,
        0x75 => 0x61,
        0x76 => 0x62,
        0x77 => 0x64,
        0x78 => 0x65,
        0x79 => 0x6D,
        0x7A => 0x67,
        0x7B => 0x6F,
        0x7C => 0x69,
        0x7D => 0x6B,
        0x7E => 0x71,
        0x7F => 0x6A,
        0x80 => 0x40,
        0x81 => 0x4F,
        0x82 => 0x50,
        0x83 => 0x5A,
        0xA0 => 0x38,
        0xA1 => 0x3C,
        0xA2 => 0x3B,
        0xA3 => 0x3E,
        0xA4 => 0x3A,
        0xA5 => 0x3D,
        // Pontuação, pelo lugar no teclado americano.
        0xBA => 0x29,
        0xBB => 0x18,
        0xBC => 0x2B,
        0xBD => 0x1B,
        0xBE => 0x2F,
        0xBF => 0x2C,
        0xC0 => 0x32,
        0xDB => 0x21,
        0xDC => 0x2A,
        0xDD => 0x1E,
        0xDE => 0x27,
        0xE2 => 0x0A,
        _ => return None,
    })
}

/// O botão do mouse: o do meio, e os dois do lado.
const fn button(key: u16) -> Option<u32> {
    match key {
        0x04 => Some(2),
        0x05 => Some(3),
        0x06 => Some(4),
        _ => None,
    }
}

pub fn is_down(key: u16) -> bool {
    // SAFETY: consultas sem ponteiros.
    unsafe {
        match button(key) {
            Some(button) => CGEventSourceButtonState(HARDWARE, button),
            None => place(key).is_some_and(|key| CGEventSourceKeyState(HARDWARE, key)),
        }
    }
}

pub fn name(key: u16) -> Option<String> {
    place(key)?;
    let fixed = match key {
        0x08 => "Delete",
        0x09 => "Tab",
        0x0D => "Return",
        0x14 => "Caps Lock",
        0x20 => "Space",
        0x21 => "Page Up",
        0x22 => "Page Down",
        0x23 => "End",
        0x24 => "Home",
        0x25 => "←",
        0x26 => "↑",
        0x27 => "→",
        0x28 => "↓",
        0x2D => "Help",
        0x2E => "Forward Delete",
        0x5B => "Command",
        0x5C => "Command ⇒",
        0x6A => "Num *",
        0x6B => "Num +",
        0x6D => "Num -",
        0x6E => "Num .",
        0x6F => "Num /",
        0xA0 => "Shift",
        0xA1 => "Shift ⇒",
        0xA2 => "Control",
        0xA3 => "Control ⇒",
        0xA4 => "Option",
        0xA5 => "Option ⇒",
        0xBA => ";",
        0xBB => "=",
        0xBC => ",",
        0xBD => "-",
        0xBE => ".",
        0xBF => "/",
        0xC0 => "`",
        0xDB => "[",
        0xDC => "\\",
        0xDD => "]",
        0xDE => "'",
        0xE2 => "§",
        0x60..=0x69 => return Some(format!("Num {}", key - 0x60)),
        0x70..=0x87 => return Some(format!("F{}", key - 0x6F)),
        _ => return char::from_u32(key.into()).map(String::from),
    };
    Some(fixed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_keep_the_same_meaning_as_on_windows() {
        for (key, wanted) in [(0x4D, "M"), (0x35, "5"), (0x70, "F1"), (0x62, "Num 2")] {
            assert_eq!(name(key).as_deref(), Some(wanted));
        }
        assert!(name(0xE7).is_none() && button(0x05) == Some(3));
        // Ninguém aperta nada em um computador de testes.
        assert!(!is_down(0x4D) && !is_down(0x05));
    }
}
