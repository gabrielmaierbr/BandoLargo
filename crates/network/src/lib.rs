//! Entrada na sala e conexão direta entre todas as pessoas dela.
//!
//! O anfitrião recebe quem chega e apresenta cada um aos demais. A voz vai direto entre os
//! computadores, sem passar por ele. Se ele sair ou cair, outra pessoa assume. Uma única
//! thread cuida de todas as conexões.

mod entrance;
mod mapper;
mod node;
mod offset;
mod peer;
mod room;
mod snapshot;
mod sockets;
mod traversal;

pub use bandolargo_domain::{Action, Role};
pub use bandolargo_protocol::{Invite, PeerId, Refusal, clean_name};
pub use room::{Room, VoiceSender};
pub use snapshot::{Arrival, Blocked, End, Event, Path, Person, Phase, Reach, Snapshot};
pub use traversal::{Outcome, check_stun};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Toca a voz de uma pessoa.
pub trait VoiceSink: Send {
    /// `captured_at` está no relógio deste computador. Devolve quantos pacotes faltaram antes.
    fn play(&mut self, sequence: u64, packet: &[u8], captured_at: u64) -> u32;
}

/// Cria a saída de voz de cada pessoa que chega.
pub type Sinks = Box<dyn Fn(PeerId) -> Box<dyn VoiceSink> + Send>;

/// Retransmissor do próprio usuário, para redes que não deixam ligar direto.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    /// `servidor:porta`
    pub server: String,
    pub user: String,
    pub password: String,
}

/// Como esta pessoa se liga aos outros.
#[derive(Debug, Clone, Default)]
pub struct Network {
    /// Permissão para abrir uma porta no roteador e receber gente de fora da rede local.
    pub internet: bool,
    /// `servidor:porta` que conta qual é o nosso endereço público. Só é usado em chamadas que
    /// passam pela internet.
    pub stun: Option<String>,
    pub turn: Option<Turn>,
    /// Usa só o retransmissor, para testá-lo.
    pub only_turn: bool,
}
