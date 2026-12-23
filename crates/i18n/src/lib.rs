//! Textos da interface nos três idiomas do BandoLargo.
//!
//! Cada idioma fica no próprio arquivo e preenche a mesma estrutura [`Texts`].
//! Se faltar uma tradução, o programa não compila.

mod en;
mod es;
mod language;
mod ptbr;
mod texts;

pub use language::Language;
pub use texts::{
    AboutTexts, ActionTexts, CallTexts, CameraTexts, CaptureTexts, ChatTexts, CommonTexts,
    CueTexts, EndTexts, FileTexts, FriendTexts, HomeTexts, KeyTexts, LobbyTexts, RoomTexts,
    SafetyTexts, SettingsTexts, ShareTexts, Texts, TrayTexts, UpdateTexts,
};
