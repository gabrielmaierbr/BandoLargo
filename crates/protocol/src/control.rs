//! Avisos entre programas já conectados, pelo canal de dados.

use serde::{Deserialize, Serialize};

/// Nenhuma mensagem legítima chega perto disto.
const MAX_MESSAGE: usize = 64 * 1024;

/// Identifica uma pessoa dentro da sala, sorteado pelo anfitrião.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PeerId(pub u32);

impl PeerId {
    /// # Errors
    /// Quando o sistema não consegue sortear.
    pub fn random() -> Result<Self, getrandom::Error> {
        getrandom::u32().map(Self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub id: PeerId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Control {
    /// Hora de quem pergunta.
    Ping(u64),
    /// Hora da pergunta e hora de quem responde.
    Pong(u64, u64),
    /// Microfone mudo e áudio total desligado de quem envia.
    Muted {
        mic: bool,
        all: bool,
    },
    /// Quem está na sala. Só vale vindo do anfitrião.
    Members(Vec<Member>),
    /// Proposta de conexão direta entre dois convidados, levada pelo anfitrião.
    Offer {
        from: PeerId,
        to: PeerId,
        sdp: String,
    },
    Answer {
        from: PeerId,
        to: PeerId,
        sdp: String,
    },
    /// O anfitrião encerrou a sala para todos.
    Closed,
}

impl Control {
    pub fn encode(&self) -> Vec<u8> {
        // Tipos simples: a conversão não falha.
        serde_json::to_vec(self).unwrap_or_default()
    }

    /// `None` para o que não for uma mensagem conhecida.
    pub fn decode(data: &[u8]) -> Option<Self> {
        if data.len() > MAX_MESSAGE {
            return None;
        }
        serde_json::from_slice(data).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_ignores_garbage() {
        let member = Member { id: PeerId(7), name: "Zé \"1\"".into() };
        for message in [
            Control::Pong(u64::MAX, 9),
            Control::Muted { mic: true, all: false },
            Control::Members(vec![member]),
            Control::Offer { from: PeerId(1), to: PeerId(2), sdp: "v=0\r\n".into() },
            Control::Closed,
        ] {
            assert_eq!(Control::decode(&message.encode()), Some(message));
        }
        let huge = format!("{{\"Ping\":1{}}}", " ".repeat(MAX_MESSAGE));
        for garbage in ["", "{}", "{\"Ping\":-1}", "{\"Apagar\":1}", "\u{0}\u{1}", &huge] {
            assert_eq!(Control::decode(garbage.as_bytes()), None);
        }
    }
}
