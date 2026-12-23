//! Estado da chamada e suas transições. Não toca som, não desenha e não abre conexão.

mod mute;

pub use mute::{CUTS, Change, MuteState};
