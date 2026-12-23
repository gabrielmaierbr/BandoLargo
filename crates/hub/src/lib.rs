//! O que o programa e o servidor de um grupo dizem um ao outro.
//!
//! A ligação é TLS 1.3 com a chave de cada lado no lugar de um certificado. Assim ela funciona só
//! com um IP, a pessoa entra com o ID que já tem, e um servidor trocado por outro é percebido.

mod address;
mod client;
mod key;
mod line;
mod message;
mod setup;

pub use address::{Address, PORT};
pub use client::{Client, Event, Pages, Phase, State, download, upload};
pub use key::{Key, sha256};
pub use line::{Bell, Line, Packet, accept, connect};
pub use message::{
    Ask, Attached, Channel, Hello, Limits, Member, Post, Purpose, Refusal, Role, Said, Tell,
    Trouble, VERSION, clean_title,
};

pub use setup::Setup;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
