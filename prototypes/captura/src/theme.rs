//! Visual “Cabine Tática”, da pasta `Identidade visual`: cantos de 10 px, bordas firmes e
//! contraste reforçado. Só o tema escuro, por enquanto.

use iced::widget::{button, container};
use iced::{Background, Border, Color, Theme, border, theme};

const BACKGROUND: Color = Color::from_rgb8(0x0D, 0x0D, 0x12);
const SURFACE: Color = Color::from_rgb8(0x1B, 0x19, 0x22);
const ELEVATED: Color = Color::from_rgb8(0x23, 0x20, 0x2D);
const HOVER: Color = Color::from_rgb8(0x2A, 0x27, 0x36);
const PRESSED: Color = Color::from_rgb8(0x32, 0x2E, 0x40);
const EDGE: Color = Color::from_rgb8(0x2C, 0x29, 0x37);
const STRONG_EDGE: Color = Color::from_rgb8(0x3E, 0x3A, 0x4D);
const ACCENT: Color = Color::from_rgb8(0xFF, 0x38, 0x9D);
const ACCENT_HOVER: Color = Color::from_rgb8(0xFF, 0x57, 0xAD);
const ACCENT_PRESSED: Color = Color::from_rgb8(0xE6, 0x25, 0x87);
const SUCCESS: Color = Color::from_rgb8(0x24, 0xC9, 0x8D);
const WARNING: Color = Color::from_rgb8(0xF5, 0xA5, 0x24);
const DANGER: Color = Color::from_rgb8(0xF0, 0x48, 0x3E);
const DANGER_HOVER: Color = Color::from_rgb8(0xF5, 0x64, 0x5B);

const RADIUS: f32 = 10.0;
const EDGE_WIDTH: f32 = 1.5;
/// Altura dos botões comuns.
pub const CONTROL: f32 = 38.0;
/// Larguras fixas dos botões. O texto muda com o idioma e o estado, o botão não.
pub const SMALL: f32 = 108.0;
pub const MEDIUM: f32 = 142.0;
pub const LARGE: f32 = 198.0;
/// Barra da chamada.
pub const MEDIA: (f32, f32) = (44.0, LARGE);
/// Espaço de cada lado do texto de um botão.
pub const BUTTON_PADDING: u16 = 8;

/// Paleta escura do Gato Ninja.
pub fn dark() -> Theme {
    Theme::custom(
        "Gato Ninja",
        theme::Palette {
            background: BACKGROUND,
            text: Color::WHITE,
            primary: ACCENT,
            success: SUCCESS,
            warning: WARNING,
            danger: DANGER,
        },
    )
}

/// Legendas e textos de apoio.
pub const SECONDARY_TEXT: Color = Color::from_rgb8(0xC9, 0xC3, 0xCF);

/// A ação principal da tela.
pub fn primary(_: &Theme, status: button::Status) -> button::Style {
    solid(status, BACKGROUND, [ACCENT, ACCENT_HOVER, ACCENT_PRESSED])
}

/// Sair ou encerrar. Nunca rosa.
pub fn danger(_: &Theme, status: button::Status) -> button::Style {
    solid(status, BACKGROUND, [DANGER, DANGER_HOVER, DANGER])
}

pub fn secondary(_: &Theme, status: button::Status) -> button::Style {
    let edge = if status == button::Status::Hovered { ACCENT } else { STRONG_EDGE };
    outlined(status, edge, Color::WHITE)
}

/// Controle desligado de propósito, como o microfone mudo.
pub fn muted(_: &Theme, status: button::Status) -> button::Style {
    outlined(status, DANGER, DANGER_HOVER)
}

/// Ação discreta, sem moldura.
pub fn quiet(_: &Theme, status: button::Status) -> button::Style {
    let mut style = outlined(status, Color::TRANSPARENT, SECONDARY_TEXT);
    if status == button::Status::Active {
        style.background = None;
    }
    style
}

fn solid(status: button::Status, text: Color, [rest, hover, pressed]: [Color; 3]) -> button::Style {
    let fill = match status {
        button::Status::Hovered => hover,
        button::Status::Pressed => pressed,
        button::Status::Active | button::Status::Disabled => rest,
    };
    faded(status, fill, fill, text)
}

fn outlined(status: button::Status, edge: Color, text: Color) -> button::Style {
    let fill = match status {
        button::Status::Hovered => HOVER,
        button::Status::Pressed => PRESSED,
        button::Status::Active | button::Status::Disabled => ELEVATED,
    };
    faded(status, fill, edge, text)
}

fn faded(status: button::Status, fill: Color, edge: Color, text: Color) -> button::Style {
    let alpha = if status == button::Status::Disabled { 0.42 } else { 1.0 };
    button::Style {
        background: Some(Background::Color(fill.scale_alpha(alpha))),
        text_color: text.scale_alpha(alpha),
        border: frame(edge.scale_alpha(alpha)),
        ..button::Style::default()
    }
}

fn frame(color: Color) -> Border {
    border::rounded(RADIUS).width(EDGE_WIDTH).color(color)
}

/// Cartões, barra da chamada e palco vazio.
pub fn panel(_: &Theme) -> container::Style {
    container::Style { border: frame(EDGE), ..container::background(SURFACE) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contrast(a: Color, b: Color) -> f32 {
        let (a, b) = (a.relative_luminance(), b.relative_luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_is_readable() {
        for (text, fill) in [
            (BACKGROUND, ACCENT),
            (BACKGROUND, ACCENT_HOVER),
            (Color::WHITE, ELEVATED),
            (Color::WHITE, PRESSED),
            (SECONDARY_TEXT, SURFACE),
            (DANGER_HOVER, ELEVATED),
            (BACKGROUND, DANGER),
            (BACKGROUND, DANGER_HOVER),
        ] {
            assert!(contrast(text, fill) >= 4.5, "{text:?} em {fill:?}: {}", contrast(text, fill));
        }
    }
}
