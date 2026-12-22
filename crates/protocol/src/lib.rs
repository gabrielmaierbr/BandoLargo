//! Contratos entre dois programas: convite, entrada na sala e avisos durante a chamada.
//!
//! Tudo que chega da rede é validado aqui. Nada neste módulo abre conexão.

mod control;
mod greeting;
mod invite;

pub use control::{Control, Member, PeerId};
pub use greeting::{Refusal, Reply, Request, clean_name};
pub use invite::Invite;
