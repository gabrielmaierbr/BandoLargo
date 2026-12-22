//! Perguntas ao servidor X sobre uma tecla.
//!
//! No Wayland valem enquanto a janela da frente passa pelo XWayland, como os jogos do Wine e do
//! Proton. O Wayland não deixa um programa ver as teclas dos outros.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};

use x11rb::connection::Connection as _;
use x11rb::protocol::xinput::ConnectionExt as _;
use x11rb::protocol::xproto::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

/// Uma volta de consultas usa a mesma resposta para todas as teclas.
const FRESH: Duration = Duration::from_millis(4);

struct Display {
    connection: RustConnection,
    root: u32,
    /// Onde está cada símbolo neste teclado.
    codes: HashMap<u32, u8>,
    keys: [u8; 32],
    buttons: Vec<u32>,
    pointer: u16,
    read: Option<Instant>,
}

thread_local! {
    static DISPLAY: RefCell<Option<Display>> = const { RefCell::new(None) };
}

fn with<T>(run: impl FnOnce(&mut Display) -> Option<T>) -> Option<T> {
    DISPLAY.with_borrow_mut(|display| {
        if display.is_none() {
            *display = Display::open();
        }
        run(display.as_mut()?)
    })
}

impl Display {
    fn open() -> Option<Self> {
        let (connection, screen) = x11rb::connect(None).ok()?;
        let setup = connection.setup();
        let root = setup.roots.get(screen)?.root;
        let (first, last) = (setup.min_keycode, setup.max_keycode);
        let map = connection.get_keyboard_mapping(first, last - first + 1).ok()?.reply().ok()?;
        let mut codes = HashMap::new();
        let each = usize::from(map.keysyms_per_keycode).max(1);
        for (code, symbols) in (first..=last).zip(map.keysyms.chunks(each)) {
            // Só o que a tecla dá sozinha. O primeiro lugar em que aparece vale.
            if let Some(symbol) = symbols.first().filter(|symbol| **symbol != 0) {
                codes.entry(*symbol).or_insert(code);
            }
        }
        connection.xinput_xi_query_version(2, 0).ok()?.reply().ok()?;
        let pointer = connection.xinput_xi_get_client_pointer(0_u32).ok()?.reply().ok()?.deviceid;
        let (keys, buttons, read) = ([0; 32], Vec::new(), None);
        Some(Self { connection, root, codes, keys, buttons, pointer, read })
    }

    fn refresh(&mut self) -> Option<()> {
        if self.read.is_some_and(|at| at.elapsed() < FRESH) {
            return Some(());
        }
        let keys = self.connection.query_keymap().ok()?;
        let pointer = self.connection.xinput_xi_query_pointer(self.root, self.pointer).ok()?;
        self.keys = keys.reply().ok()?.keys;
        self.buttons = pointer.reply().ok()?.buttons;
        self.read = Some(Instant::now());
        Some(())
    }

    fn code(&self, key: u16) -> Option<u8> {
        self.codes.get(&symbol(key)?).copied()
    }
}

/// O botão do mouse com este código do Windows.
const fn button(key: u16) -> Option<u32> {
    match key {
        // O do meio, e os dois do lado.
        0x04 => Some(2),
        0x05 => Some(8),
        0x06 => Some(9),
        _ => None,
    }
}

/// O símbolo do X para um código de tecla do Windows, que é o que fica gravado.
const fn symbol(key: u16) -> Option<u32> {
    Some(match key {
        0x08 => 0xFF08,
        0x09 => 0xFF09,
        0x0D => 0xFF0D,
        0x13 => 0xFF13,
        0x14 => 0xFFE5,
        0x1B => 0xFF1B,
        0x20 => 0x20,
        // PageUp, PageDown, End, Home, setas, PrintScreen, Insert e Delete.
        0x21 => 0xFF55,
        0x22 => 0xFF56,
        0x23 => 0xFF57,
        0x24 => 0xFF50,
        0x25 => 0xFF51,
        0x26 => 0xFF52,
        0x27 => 0xFF53,
        0x28 => 0xFF54,
        0x2C => 0xFF61,
        0x2D => 0xFF63,
        0x2E => 0xFFFF,
        // Números, e letras em minúscula.
        0x30..=0x39 => key as u32,
        0x41..=0x5A => key as u32 + 0x20,
        0x5B => 0xFFEB,
        0x5C => 0xFFEC,
        0x5D => 0xFF67,
        0x60..=0x69 => return numpad(key),
        0x6A => 0xFFAA,
        0x6B => 0xFFAB,
        0x6D => 0xFFAD,
        0x6E => 0xFF9F,
        0x6F => 0xFFAF,
        0x70..=0x87 => 0xFFBE + (key - 0x70) as u32,
        0x90 => 0xFF7F,
        0x91 => 0xFF14,
        0xA0 => 0xFFE1,
        0xA1 => 0xFFE2,
        0xA2 => 0xFFE3,
        0xA3 => 0xFFE4,
        0xA4 => 0xFFE9,
        0xA5 => 0xFE03,
        // Pontuação, pelo lugar no teclado americano.
        0xBA => 0x3B,
        0xBB => 0x3D,
        0xBC => 0x2C,
        0xBD => 0x2D,
        0xBE => 0x2E,
        0xBF => 0x2F,
        0xC0 => 0x60,
        0xDB => 0x5B,
        0xDC => 0x5C,
        0xDD => 0x5D,
        0xDE => 0x27,
        _ => return None,
    })
}

/// O teclado numérico, sem NumLock, dá Insert, End, setas e assim por diante.
const fn numpad(key: u16) -> Option<u32> {
    Some(match key {
        0x60 => 0xFF9E,
        0x61 => 0xFF9C,
        0x62 => 0xFF99,
        0x63 => 0xFF9B,
        0x64 => 0xFF96,
        0x65 => 0xFF9D,
        0x66 => 0xFF98,
        0x67 => 0xFF95,
        0x68 => 0xFF97,
        0x69 => 0xFF9A,
        _ => return None,
    })
}

const fn has(bits: &[u8; 32], code: u8) -> bool {
    bits[code as usize / 8] & 1 << (code % 8) != 0
}

pub fn is_down(key: u16) -> bool {
    with(|display| {
        display.refresh()?;
        if let Some(button) = button(key) {
            let word = display.buttons.get(button as usize / 32)?;
            return Some(word & 1 << (button % 32) != 0);
        }
        // Em muitos teclados o Alt da direita não é o AltGr.
        let right_alt = (key == 0xA5).then(|| display.codes.get(&0xFFEA)).flatten();
        let code = display.code(key).or(right_alt.copied())?;
        Some(has(&display.keys, code))
    })
    .unwrap_or(false)
}

/// Nome da tecla neste teclado.
pub fn name(key: u16) -> Option<String> {
    let fixed = match key {
        0x08 => "Backspace",
        0x09 => "Tab",
        0x0D => "Enter",
        0x13 => "Pause",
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
        0x2C => "Print Screen",
        0x2D => "Insert",
        0x2E => "Delete",
        0x5B | 0x5C => "Super",
        0x5D => "Menu",
        0x6A => "Num *",
        0x6B => "Num +",
        0x6D => "Num -",
        0x6E => "Num .",
        0x6F => "Num /",
        0x90 => "Num Lock",
        0x91 => "Scroll Lock",
        0xA0 => "Shift",
        0xA1 => "Shift ⇒",
        0xA2 => "Ctrl",
        0xA3 => "Ctrl ⇒",
        0xA4 => "Alt",
        0xA5 => "Alt Gr",
        0x60..=0x69 => return Some(format!("Num {}", key - 0x60)),
        0x70..=0x7B => return Some(format!("F{}", key - 0x6F)),
        _ => {
            let letter = char::from_u32(symbol(key)?)?;
            return Some(letter.to_uppercase().to_string());
        }
    };
    Some(fixed.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_keep_the_same_meaning_as_on_windows() {
        for (key, wanted) in
            [(0x4D, "M"), (0x35, "5"), (0x70, "F1"), (0x62, "Num 2"), (0x20, "Space")]
        {
            assert_eq!(name(key).as_deref(), Some(wanted));
        }
        assert_eq!((symbol(0x7C), symbol(0x4D)), (Some(0xFFCA), Some(0x6D)));
        assert!(symbol(0xE7).is_none() && button(0x05) == Some(8));
        let mut bits = [0; 32];
        bits[7] = 0b100;
        assert!(has(&bits, 58) && !has(&bits, 57));
    }

    /// Sob o Xvfb, com o `xdotool` apertando.
    #[test]
    #[ignore = "precisa do xdotool"]
    fn sees_keys_and_buttons_pressed_elsewhere() {
        let press = |words: &[&str]| {
            assert!(std::process::Command::new("xdotool").args(words).status().unwrap().success());
            std::thread::sleep(Duration::from_millis(60));
        };
        for (key, down, up) in [
            (0x4D, ["keydown", "m"], ["keyup", "m"]),
            (0xA2, ["keydown", "Control_L"], ["keyup", "Control_L"]),
            (0x70, ["keydown", "F1"], ["keyup", "F1"]),
            (0x05, ["mousedown", "8"], ["mouseup", "8"]),
            (0x04, ["mousedown", "2"], ["mouseup", "2"]),
        ] {
            assert!(!is_down(key));
            press(&down);
            assert!(is_down(key), "{key:X}");
            assert!(!is_down(0x51));
            press(&up);
            assert!(!is_down(key), "{key:X}");
        }
    }
}
