//! Entrada na sala e conexão direta entre todas as pessoas dela.
//!
//! O anfitrião recebe quem chega e apresenta cada um aos demais. A voz vai direto entre os
//! computadores, sem passar por ele. Uma única thread cuida de todas as conexões.

mod entrance;
mod node;
mod offset;
mod peer;
mod room;
mod snapshot;
mod sockets;

pub use bandolargo_protocol::{Invite, PeerId, Refusal, clean_name};
pub use room::{Room, VoiceSender};
pub use snapshot::{End, Event, Person, Phase, Snapshot};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Toca a voz de uma pessoa.
pub trait VoiceSink: Send {
    /// `captured_at` está no relógio deste computador. Devolve quantos pacotes faltaram antes.
    fn play(&mut self, sequence: u64, packet: &[u8], captured_at: u64) -> u32;
}

/// Cria a saída de voz de cada pessoa que chega.
pub type Sinks = Box<dyn Fn(PeerId) -> Box<dyn VoiceSink> + Send>;
