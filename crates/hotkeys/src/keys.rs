//! Perguntas ao Windows sobre uma tecla.
#![allow(unsafe_code)]

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyNameTextW, MAPVK_VK_TO_VSC_EX, MapVirtualKeyW,
};

pub fn is_down(key: u16) -> bool {
    // SAFETY: consulta sem ponteiros. O bit mais alto diz se está apertada agora.
    unsafe { GetAsyncKeyState(key.into()) < 0 }
}

/// Nome da tecla no idioma do teclado.
pub fn name(key: u16) -> Option<String> {
    let mut text = [0; 64];
    // SAFETY: o texto cabe no espaço informado, e o tamanho devolvido é conferido.
    let len = unsafe {
        let code = MapVirtualKeyW(key.into(), MAPVK_VK_TO_VSC_EX);
        // Setas e outras do bloco do meio dividem o código com o teclado numérico. Este bit as
        // separa.
        let is_extended =
            code & 0xFF00 != 0 || matches!(key, 0x21..=0x2E | 0x5B..=0x5D | 0x6F | 0x90);
        let position = ((code & 0xFF) << 16) | (u32::from(is_extended) << 24);
        GetKeyNameTextW(position.cast_signed(), &mut text)
    };
    let len = usize::try_from(len).ok().filter(|len| *len > 0)?;
    let name = String::from_utf16_lossy(&text[..len]);
    // O Windows grita: “ESPAÇO”, “SETA ACIMA”.
    let mut letters = name.chars();
    let first = letters.next()?;
    let is_shouting = name.chars().count() > 3 && !name.chars().any(char::is_lowercase);
    let rest = letters.as_str();
    Some(if is_shouting { format!("{first}{}", rest.to_lowercase()) } else { name })
}
