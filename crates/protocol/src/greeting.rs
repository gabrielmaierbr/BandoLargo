//! Pedido de entrada e resposta do anfitrião, em textos com tamanho na frente.

use std::io::{self, ErrorKind, Read, Write};

use crate::control::{Member, PeerId};

/// Muda quando dois programas deixam de se entender.
const VERSION: &str = "BandoLargo/1";
/// Nenhum texto legítimo chega perto disto.
const MAX_TEXT: u32 = 64 * 1024;
/// Letras de um apelido ou nome de sala.
const MAX_NAME: usize = 32;

/// O que o convidado manda ao chegar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub secret: String,
    pub name: String,
    /// Proposta de conexão direta.
    pub offer: String,
}

/// Por que o anfitrião não deixou entrar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    WrongInvite,
    Full,
    /// Os dois programas são de versões diferentes.
    Version,
}

/// Resposta de quem aceitou.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub room: String,
    pub host: Member,
    /// Quem o convidado passa a ser na sala.
    pub you: PeerId,
    pub answer: String,
}

/// Tira espaços sobrando e caracteres invisíveis, e limita o tamanho.
pub fn clean_name(name: &str) -> String {
    let visible: String = name.chars().filter(|letter| !letter.is_control()).collect();
    visible.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_NAME).collect()
}

impl Request {
    pub fn write(&self, stream: &mut impl Write) -> io::Result<()> {
        for text in [VERSION, &self.secret, &self.name, &self.offer] {
            write_text(stream, text)?;
        }
        stream.flush()
    }

    pub fn read(stream: &mut impl Read) -> io::Result<Result<Self, Refusal>> {
        if read_text(stream)? != VERSION {
            return Ok(Err(Refusal::Version));
        }
        let (secret, name, offer) = (read_text(stream)?, read_text(stream)?, read_text(stream)?);
        Ok(Ok(Self { secret, name: clean_name(&name), offer }))
    }
}

impl Refusal {
    const ALL: [Self; 3] = [Self::WrongInvite, Self::Full, Self::Version];

    const fn code(self) -> &'static str {
        match self {
            Self::WrongInvite => "convite",
            Self::Full => "cheia",
            Self::Version => "versao",
        }
    }
}

const ACCEPTED: &str = "ok";

impl Reply {
    pub fn write(answer: Result<&Self, Refusal>, stream: &mut impl Write) -> io::Result<()> {
        match answer {
            Ok(reply) => {
                let (host, you) = (reply.host.id.0.to_string(), reply.you.0.to_string());
                for text in [ACCEPTED, &reply.room, &reply.host.name, &host, &you, &reply.answer] {
                    write_text(stream, text)?;
                }
            }
            Err(refusal) => write_text(stream, refusal.code())?,
        }
        stream.flush()
    }

    pub fn read(stream: &mut impl Read) -> io::Result<Result<Self, Refusal>> {
        let code = read_text(stream)?;
        if let Some(refusal) = Refusal::ALL.into_iter().find(|refusal| refusal.code() == code) {
            return Ok(Err(refusal));
        }
        if code != ACCEPTED {
            return Err(ErrorKind::InvalidData.into());
        }
        let (room, name) = (read_text(stream)?, read_text(stream)?);
        let (id, you) = (read_id(stream)?, read_id(stream)?);
        let host = Member { id, name: clean_name(&name) };
        Ok(Ok(Self { room: clean_name(&room), host, you, answer: read_text(stream)? }))
    }
}

fn write_text(stream: &mut impl Write, text: &str) -> io::Result<()> {
    let len = u32::try_from(text.len()).map_err(|_| ErrorKind::InvalidInput)?;
    stream.write_all(&len.to_be_bytes())?;
    stream.write_all(text.as_bytes())
}

fn read_id(stream: &mut impl Read) -> io::Result<PeerId> {
    read_text(stream)?.parse().map(PeerId).map_err(|_| ErrorKind::InvalidData.into())
}

fn read_text(stream: &mut impl Read) -> io::Result<String> {
    let mut len = [0; 4];
    stream.read_exact(&mut len)?;
    let len = u32::from_be_bytes(len);
    if len > MAX_TEXT {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut data = vec![0; len as usize];
    stream.read_exact(&mut data)?;
    String::from_utf8(data).map_err(|_| ErrorKind::InvalidData.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn greeting_round_trips() {
        let request =
            Request { secret: "S".into(), name: "Zé  da\u{7} Bia ".into(), offer: "o".into() };
        let mut data = Vec::new();
        request.write(&mut data).unwrap();
        let read = Request::read(&mut data.as_slice()).unwrap().unwrap();
        assert_eq!(read.name, "Zé da Bia");
        assert_eq!((read.secret, read.offer), (request.secret, request.offer));

        let host = Member { id: PeerId(1), name: "Ana".into() };
        let reply = Reply { room: "Sala".into(), host, you: PeerId(9), answer: "r".into() };
        for answer in [Ok(&reply), Err(Refusal::Full), Err(Refusal::WrongInvite)] {
            let mut data = Vec::new();
            Reply::write(answer, &mut data).unwrap();
            assert_eq!(Reply::read(&mut data.as_slice()).unwrap(), answer.cloned());
        }
    }

    #[test]
    fn hostile_input_is_refused() {
        assert!(Request::read(&mut &[0xFF, 0xFF, 0xFF, 0xFF, 1][..]).is_err());
        let mut data = Vec::new();
        write_text(&mut data, "OutroPrograma/9").unwrap();
        assert_eq!(Request::read(&mut data.as_slice()).unwrap(), Err(Refusal::Version));
        assert_eq!(clean_name(&"a".repeat(500)).len(), MAX_NAME);
        assert_eq!(clean_name(" \n\t "), "");
    }
}
