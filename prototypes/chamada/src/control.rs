//! Mensagens curtas entre os dois programas, pelo canal de dados.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    /// Hora de quem pergunta.
    Ping(u64),
    /// Hora da pergunta e hora de quem responde.
    Pong(u64, u64),
    /// Se a tela está sendo compartilhada.
    Sharing(bool),
}

impl Control {
    pub fn encode(self) -> Vec<u8> {
        let mut data = Vec::with_capacity(17);
        match self {
            Self::Ping(sent) => {
                data.push(1);
                data.extend(sent.to_be_bytes());
            }
            Self::Pong(sent, remote) => {
                data.push(2);
                data.extend(sent.to_be_bytes());
                data.extend(remote.to_be_bytes());
            }
            Self::Sharing(on) => data.extend([3, u8::from(on)]),
        }
        data
    }

    /// `None` para o que não for uma mensagem conhecida e exata.
    pub fn decode(data: &[u8]) -> Option<Self> {
        let number = |data: &[u8]| data.try_into().ok().map(u64::from_be_bytes);
        match data {
            [1, rest @ ..] => number(rest).map(Self::Ping),
            [2, rest @ ..] if rest.len() == 16 => {
                Some(Self::Pong(number(&rest[..8])?, number(&rest[8..])?))
            }
            [3, on @ (0 | 1)] => Some(Self::Sharing(*on == 1)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_ignores_garbage() {
        for message in [Control::Ping(5), Control::Pong(u64::MAX, 9), Control::Sharing(true)] {
            assert_eq!(Control::decode(&message.encode()), Some(message));
        }
        for garbage in [&[][..], &[9], &[1, 2], &[2, 0, 0], &[3, 7], &[3, 1, 1]] {
            assert_eq!(Control::decode(garbage), None);
        }
    }
}
