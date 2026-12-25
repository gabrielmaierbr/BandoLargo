//! Pedido de entrada e resposta do anfitrião, em textos com tamanho na frente.

use std::io::{self, ErrorKind, Read, Write};
use std::net::SocketAddr;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::control::{Keeping, Member, PeerId};
use crate::who::PublicKey;

/// Muda quando dois programas deixam de se entender.
const VERSION: &str = "BandoLargo/4";
/// O mesmo, dito por um programa com o outro nome.
const OTHER_VERSION: &str = "Nekoyobu/4";
/// Nenhum texto legítimo chega perto disto.
const MAX_TEXT: u32 = 64 * 1024;
/// Letras de um apelido ou nome de sala.
const MAX_NAME: usize = 32;

/// O que o convidado manda ao chegar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// Do convite, ou a senha da sala para quem está voltando.
    pub secret: String,
    /// Lugar de quem caiu e quer voltar.
    pub returning: Option<PeerId>,
    pub name: String,
    pub addresses: Vec<SocketAddr>,
    /// Proposta de conexão direta.
    pub offer: String,
    /// Quem diz ser, para um bloqueado nem entrar. A prova vem depois, na conexão. Falta nas
    /// versões até a 0.8.0.
    #[serde(default)]
    pub key: Option<PublicKey>,
    /// De `key`, em hexadecimal, sobre este convite e esta proposta: quem bate é mesmo essa pessoa.
    /// Falta nas versões até a 0.14.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proof: Option<String>,
    /// Só na porta de uma pessoa, e não na de uma sala.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approach: Option<Approach>,
}

/// O que se deixa na porta de alguém, que se acha pelo ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approach {
    pub key: PublicKey,
    /// Chave X25519 para lacrar o que é só para esta pessoa.
    pub mailbox: PublicKey,
    /// De `key`, em hexadecimal: esta caixa é dela, e isto foi feito para este ID.
    pub signature: String,
    /// Outro [`Request`], lacrado, em hexadecimal. Sem `offer`, só conta que a pessoa está aqui.
    /// Vazio é um pedido de amizade.
    pub call: String,
}

/// Por que o anfitrião não deixou entrar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refusal {
    WrongInvite,
    Full,
    /// O anfitrião viu o pedido e recusou, ou não respondeu a tempo.
    Denied,
    /// Os dois programas são de versões diferentes.
    Version,
}

/// Resposta de quem aceitou.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    pub room: String,
    /// Quem criou a sala. As versões antigas não mandam.
    #[serde(default)]
    pub owner: Option<PublicKey>,
    #[serde(default)]
    pub keeping: Keeping,
    pub host: Member,
    /// Quem o convidado passa a ser na sala.
    pub you: PeerId,
    /// Geração do anfitrião.
    pub epoch: u64,
    /// Senha para voltar depois de uma queda.
    pub pass: String,
    pub answer: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Response {
    /// O anfitrião está decidindo. Outra resposta virá.
    Wait,
    Refused(Refusal),
    Accepted(Box<Reply>),
    /// Na porta de uma pessoa: o recado chegou.
    Noted,
}

/// Letras de uma mensagem escrita.
pub const MAX_TEXT_LETTERS: usize = 2000;

/// Mensagem escrita, sem o que não se vê. Quebras de linha ficam.
pub fn clean_text(text: &str) -> String {
    // Estes invertem a ordem das letras seguintes, e servem para disfarçar endereços.
    let turns = |letter| matches!(letter, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let visible = |letter: &char| !turns(*letter) && (*letter == '\n' || !letter.is_control());
    let text: String = text.trim().chars().filter(visible).take(MAX_TEXT_LETTERS).collect();
    text.trim().to_owned()
}

/// Letras da frase do perfil.
pub const MAX_PHRASE: usize = 60;

/// A frase do perfil, em uma linha só.
pub fn clean_phrase(text: &str) -> String {
    let words = clean_text(text).split_whitespace().collect::<Vec<_>>().join(" ");
    words.chars().take(MAX_PHRASE).collect::<String>().trim_end().to_owned()
}

/// Tira espaços sobrando e caracteres invisíveis, e limita o tamanho.
pub fn clean_name(name: &str) -> String {
    let visible: String = name.chars().filter(|letter| !letter.is_control()).collect();
    visible.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(MAX_NAME).collect()
}

impl Request {
    pub fn write(&self, stream: &mut impl Write) -> io::Result<()> {
        write_text(stream, VERSION)?;
        write_json(stream, self)
    }

    /// `None` quando o outro programa é de outra versão.
    pub fn read(stream: &mut impl Read) -> io::Result<Option<Self>> {
        if ![VERSION, OTHER_VERSION].contains(&&*read_text(stream)?) {
            return Ok(None);
        }
        let mut request: Self = read_json(stream)?;
        request.name = clean_name(&request.name);
        request.addresses.truncate(8);
        Ok(Some(request))
    }
}

impl Response {
    pub fn write(&self, stream: &mut impl Write) -> io::Result<()> {
        write_json(stream, self)
    }

    pub fn read(stream: &mut impl Read) -> io::Result<Self> {
        let mut response = read_json(stream)?;
        if let Self::Accepted(reply) = &mut response {
            reply.room = clean_name(&reply.room);
            reply.host.name = clean_name(&reply.host.name);
        }
        Ok(response)
    }
}

fn write_json(stream: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    write_text(stream, &serde_json::to_string(value)?)?;
    stream.flush()
}

fn read_json<T: DeserializeOwned>(stream: &mut impl Read) -> io::Result<T> {
    serde_json::from_str(&read_text(stream)?).map_err(|_| ErrorKind::InvalidData.into())
}

fn write_text(stream: &mut impl Write, text: &str) -> io::Result<()> {
    let len = u32::try_from(text.len()).map_err(|_| ErrorKind::InvalidInput)?;
    stream.write_all(&len.to_be_bytes())?;
    stream.write_all(text.as_bytes())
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
    fn text_loses_what_nobody_sees() {
        assert_eq!(clean_text("  oi\u{7}\n🐱 tudo\u{202e}bem?\n "), "oi\n🐱 tudobem?");
        assert_eq!(clean_text(" \u{0} \n"), "");
        assert_eq!(clean_text(&"é".repeat(5000)).chars().count(), MAX_TEXT_LETTERS);
    }

    #[test]
    fn greeting_round_trips() {
        let request = Request {
            secret: "S".into(),
            returning: Some(PeerId(4)),
            name: "Zé  da\u{7} Bia ".into(),
            addresses: vec!["10.0.0.1:5".parse().unwrap()],
            offer: "o".into(),
            key: Some(PublicKey([7; 32])),
            proof: Some("ab".into()),
            approach: Some(Approach {
                key: PublicKey([7; 32]),
                mailbox: PublicKey([8; 32]),
                signature: "ab".into(),
                call: String::new(),
            }),
        };
        let mut data = Vec::new();
        request.write(&mut data).unwrap();
        let read = Request::read(&mut data.as_slice()).unwrap().unwrap();
        assert_eq!(read, Request { name: "Zé da Bia".into(), ..request });

        let host = Member { id: PeerId(1), name: "Ana".into(), addresses: Vec::new() };
        let reply = Reply {
            room: "Sala".into(),
            owner: None,
            keeping: Keeping::Nobody,
            host,
            you: PeerId(9),
            epoch: 2,
            pass: "P".into(),
            answer: "r".into(),
        };
        for response in [
            Response::Wait,
            Response::Noted,
            Response::Refused(Refusal::Full),
            Response::Accepted(Box::new(reply)),
        ] {
            let mut data = Vec::new();
            response.write(&mut data).unwrap();
            assert_eq!(Response::read(&mut data.as_slice()).unwrap(), response);
        }
    }

    #[test]
    fn hostile_input_is_refused() {
        assert!(Request::read(&mut &[0xFF, 0xFF, 0xFF, 0xFF, 1][..]).is_err());
        let mut data = Vec::new();
        write_text(&mut data, "OutroPrograma/9").unwrap();
        assert_eq!(Request::read(&mut data.as_slice()).unwrap(), None);
        // Com o outro nome é o mesmo programa.
        let mut data = Vec::new();
        write_text(&mut data, OTHER_VERSION).unwrap();
        assert!(Request::read(&mut data.as_slice()).is_err());
        let mut data = Vec::new();
        write_text(&mut data, VERSION).unwrap();
        write_text(&mut data, "{\"secret\":1}").unwrap();
        assert!(Request::read(&mut data.as_slice()).is_err());
        assert_eq!(clean_name(&"a".repeat(500)).len(), MAX_NAME);
        assert_eq!(clean_name(" \n\t "), "");
    }
}
