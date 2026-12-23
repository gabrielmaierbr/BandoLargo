//! Quem chega à porta da sala, pelo ponto de encontro. O programa não abre nenhuma porta própria:
//! o Windows não pergunta nada, e ninguém de fora tem onde bater.

use std::io;
use std::time::Duration;

use bandolargo_protocol::{Refusal, Reply, Request, Response};

use crate::meeting::Line;

/// Quanto o anfitrião tem para decidir sobre quem chega.
pub const DECISION: Duration = Duration::from_secs(120);

/// Alguém na porta, à espera de resposta. Só chega aqui quem lacrou o pedido com a senha.
pub struct Knock {
    pub request: Request,
    line: Line,
}

impl Knock {
    pub const fn new(request: Request, line: Line) -> Self {
        Self { request, line }
    }

    /// Avisa que o anfitrião está decidindo.
    pub fn ask_to_wait(&self) -> io::Result<()> {
        self.line.write(&Response::Wait)
    }

    /// O mesmo pedido, já aberto.
    pub fn with(self, request: Request) -> Self {
        Self { request, ..self }
    }

    /// O recado chegou.
    pub fn note(self) -> io::Result<()> {
        self.line.write(&Response::Noted)
    }

    pub fn answer(self, answer: Result<Reply, Refusal>) -> io::Result<()> {
        self.line.write(&match answer {
            Ok(reply) => Response::Accepted(Box::new(reply)),
            Err(refusal) => Response::Refused(refusal),
        })
    }

    /// A pessoa desistiu e fechou o programa.
    pub fn is_gone(&self) -> bool {
        self.line.is_gone()
    }
}
