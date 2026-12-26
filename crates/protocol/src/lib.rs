//! Contratos entre dois programas: convite, entrada na sala e avisos durante a chamada.
//!
//! Tudo que chega da rede é validado aqui. Nada neste módulo abre conexão.

mod control;
mod file;
mod greeting;
mod invite;
mod mood;
mod relay;
mod roster;
mod who;

pub use control::{Codec, Control, Keeping, Member, PeerId, Signed, Stream, Ways};
pub use file::{Block, FileNote};
pub use greeting::{
    Approach, MAX_PHRASE, MAX_TEXT_LETTERS, Refusal, Reply, Request, Response, clean_name,
    clean_phrase, clean_text,
};
pub use invite::{Invite, Lent, group_letters, is_local, random_secret, same_secret};
pub use mood::{GAME_ICON, Mood, Presence, Tune};
pub use relay::{
    LentPass, Number, READY_WORD, Relayed, Ticket, address_of, number_of, read_relayed,
    wrap_relayed,
};
pub use roster::{Badge, Linked, Pair, Roster, Verdict, judge};
pub use who::PublicKey;
