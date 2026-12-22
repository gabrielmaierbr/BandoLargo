//! Leitura e gravação dos arquivos trocados na sala. Não conhece a rede.
//!
//! O nome vem de outra pessoa e nunca escolhe a pasta. Nada recebido é aberto.

mod incoming;
mod names;
mod outgoing;
mod space;

use std::fmt;

pub use incoming::{Progress, Writer};
pub use names::{clean_file_name, is_program};
pub use outgoing::{BLOCK, Reader, digest, size_of};

/// Resumo do arquivo inteiro.
pub type Digest = [u8; 32];

/// Por que um arquivo não chegou.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileTrouble {
    /// Não cabe no disco.
    NoSpace,
    /// Mudou no computador de quem manda, ou se estragou no caminho.
    Changed,
    /// O arquivo de origem não pôde ser lido.
    Unreadable(String),
    /// Não deu para gravar.
    Unwritable(String),
}

impl fmt::Display for FileTrouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSpace => f.write_str("sem espaço"),
            Self::Changed => f.write_str("o conteúdo mudou"),
            Self::Unreadable(reason) | Self::Unwritable(reason) => f.write_str(reason),
        }
    }
}
