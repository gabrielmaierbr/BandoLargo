use iced::{Color, Theme, theme};

/// Paleta escura do Gato Ninja.
pub fn dark() -> Theme {
    Theme::custom(
        "Gato Ninja",
        theme::Palette {
            background: Color::from_rgb8(0x0D, 0x0D, 0x12),
            text: Color::WHITE,
            primary: Color::from_rgb8(0xFF, 0x38, 0x9D),
            ..theme::Palette::DARK
        },
    )
}
