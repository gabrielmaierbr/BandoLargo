//! Figtree incorporada ao programa, um arquivo estático por peso.

use iced::Font;
use iced::font::Weight;

pub const FILES: [&[u8]; 4] = [
    include_bytes!("../../../../assets/fonts/figtree/Figtree-Regular.ttf"),
    include_bytes!("../../../../assets/fonts/figtree/Figtree-Medium.ttf"),
    include_bytes!("../../../../assets/fonts/figtree/Figtree-SemiBold.ttf"),
    include_bytes!("../../../../assets/fonts/figtree/Figtree-Bold.ttf"),
];

pub const REGULAR: Font = Font::with_name("Figtree");
pub const MEDIUM: Font = Font { weight: Weight::Medium, ..REGULAR };
pub const SEMIBOLD: Font = Font { weight: Weight::Semibold, ..REGULAR };
pub const BOLD: Font = Font { weight: Weight::Bold, ..REGULAR };
