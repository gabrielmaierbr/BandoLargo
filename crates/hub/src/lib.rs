//! O que o programa e o servidor de um grupo dizem um ao outro.
//!
//! A ligação é TLS 1.3 com a chave de cada lado no lugar de um certificado. Assim ela funciona só
//! com um IP, a pessoa entra com o ID que já tem, e um servidor trocado por outro é percebido.

mod address;
mod client;
mod doors;
mod extra;
mod guard;
mod key;
mod line;
mod message;
mod more;
mod setup;
mod switch;

pub use address::{Address, PORT};
pub use client::{
    Client, Event, Pages, Phase, State, TYPING, download, fetch, upload, upload_bytes,
};
pub use doors::{Apart, Circles, Proposal, is_pin};
pub use extra::{Category, Poll, Reaction, Reply, Report, Sound, Tally};
pub use guard::Guard;
pub use key::{Key, sha256};
pub use line::{Bell, Line, Packet, accept, connect};
pub use message::{
    Access, Ask, Attached, Channel, Deed, Doing, Edit, Face, Grade, Hello, Likeness, Limits,
    LinkPreview, MOST_COUNTED, Member, Mode, Named, Post, Power, Purpose, Record, Refusal, Role,
    Rules, Said, Sign, Tell, Trouble, VERSION, VoiceChannel, clean_title,
};

pub use more::{BotKey, Invitation, Music, Piece, Rest, Stream};
pub use nekoyobu_protocol::Mood;
pub use setup::Setup;
pub use switch::Switch;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
