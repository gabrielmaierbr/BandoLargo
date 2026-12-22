//! Regras da sala, sem rede, tela nem arquivos.

mod permission;
mod quorum;

pub use permission::{Action, Role};
pub use quorum::has_majority;

/// Contando com o anfitrião.
pub const MAX_PEOPLE: usize = 15;
