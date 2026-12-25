//! Repasse pelo servidor de um grupo, para quando duas redes não se ligam direto.
//!
//! Cada programa tem um número, e fala com o número do outro. O que passa já vai cifrado de ponta
//! a ponta: o servidor só troca o número de quem recebe pelo de quem mandou.

use std::net::{IpAddr, Ipv6Addr, SocketAddr};

/// Diz quem é: o bilhete inteiro vem depois.
const HELLO: u8 = 0xC1;
/// A resposta: pode mandar.
const READY: u8 = 0xC2;
/// Um pacote: o número, e o conteúdo.
const DATA: u8 = 0xC3;
/// Quem não é do servidor, com a senha da sala que o dono dele abriu por ali.
const VISIT: u8 = 0xC4;
const HEAD: usize = 9;

/// Deixa quem tem o convite de uma sala usar o repasse, só para falar com os dela.
pub type LentPass = [u8; 12];

/// Público: os outros o usam para mandar.
pub type Number = [u8; 8];

/// Prova que o número é meu. Só eu e o servidor o conhecemos.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Ticket([u8; 24]);

impl std::fmt::Debug for Ticket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Ticket(…)")
    }
}

impl std::fmt::Display for Ticket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.iter().try_for_each(|byte| write!(f, "{byte:02x}"))
    }
}

impl std::str::FromStr for Ticket {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let mut bytes = [0; 24];
        if text.len() != 48 || !text.is_ascii() {
            return Err(());
        }
        for (at, byte) in bytes.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&text[2 * at..2 * at + 2], 16).map_err(drop)?;
        }
        Ok(Self(bytes))
    }
}

impl Ticket {
    /// # Errors
    /// Quando o sistema não consegue sortear.
    pub fn random() -> Result<Self, getrandom::Error> {
        let mut bytes = [0; 24];
        getrandom::fill(&mut bytes)?;
        Ok(Self(bytes))
    }

    pub fn number(&self) -> Number {
        *self.0.first_chunk().unwrap_or(&[0; 8])
    }

    pub fn hello(&self) -> Vec<u8> {
        [&[HELLO][..], &self.0].concat()
    }

    /// O mesmo, para quem só tem o convite da sala.
    pub fn visit(&self, pass: &LentPass) -> Vec<u8> {
        [&[VISIT][..], pass, &self.0].concat()
    }
}

/// O número escrito como um endereço, para a conexão o tratar como outro caminho qualquer. A
/// faixa é das que não existem na internet.
pub fn address_of(number: Number) -> SocketAddr {
    let mut bytes = [0; 16];
    bytes[..8].copy_from_slice(b"\xfdbando\x01\x00");
    bytes[8..].copy_from_slice(&number);
    SocketAddr::new(Ipv6Addr::from(bytes).into(), 47800)
}

pub fn number_of(address: SocketAddr) -> Option<Number> {
    let IpAddr::V6(ip) = address.ip() else { return None };
    ip.octets().strip_prefix(b"\xfdbando\x01\x00")?.try_into().ok()
}

/// O que chega ao servidor, ou dele.
#[derive(Debug, PartialEq, Eq)]
pub enum Relayed<'a> {
    Hello(Ticket),
    Visit(LentPass, Ticket),
    Ready,
    Data(Number, &'a [u8]),
}

pub fn read_relayed(data: &[u8]) -> Option<Relayed<'_>> {
    let (kind, rest) = data.split_first()?;
    match *kind {
        HELLO => Some(Relayed::Hello(Ticket(rest.try_into().ok()?))),
        VISIT => {
            let (pass, ticket) = rest.split_first_chunk()?;
            Some(Relayed::Visit(*pass, Ticket(ticket.try_into().ok()?)))
        }
        READY if rest.is_empty() => Some(Relayed::Ready),
        DATA => rest.split_first_chunk().map(|(number, data)| Relayed::Data(*number, data)),
        _ => None,
    }
}

pub const READY_WORD: [u8; 1] = [READY];

pub fn wrap_relayed(number: Number, data: &[u8]) -> Vec<u8> {
    let mut packet = Vec::with_capacity(HEAD + data.len());
    packet.push(DATA);
    packet.extend(number);
    packet.extend(data);
    packet
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Com outra palavra aqui, um programa não entenderia o endereço que o outro mandou.
    #[test]
    fn words_inside_the_math_never_change() {
        let IpAddr::V6(ip) = address_of([9; 8]).ip() else { panic!() };
        assert_eq!(brand::print(&[&ip.octets()]), 0x8ab7_eedf_1614_9879);
    }

    #[test]
    fn numbers_look_like_addresses_and_back() {
        let ticket = Ticket::random().unwrap();
        assert_eq!(ticket.to_string().parse(), Ok(ticket));
        assert_eq!(number_of(address_of(ticket.number())), Some(ticket.number()));
        for other in ["[fd00::1]:47800", "10.0.0.1:47800", "[2001:db8::1]:1"] {
            assert_eq!(number_of(other.parse().unwrap()), None);
        }
        assert!(
            "zz".repeat(24).parse::<Ticket>().is_err() && "é".repeat(24).parse::<Ticket>().is_err()
        );
        assert!(!format!("{ticket:?}").contains(&ticket.to_string()));
    }

    #[test]
    fn packets_are_read_back_and_nothing_else_is() {
        let ticket = Ticket::random().unwrap();
        assert_eq!(read_relayed(&ticket.hello()), Some(Relayed::Hello(ticket)));
        assert_eq!(read_relayed(&ticket.visit(&[9; 12])), Some(Relayed::Visit([9; 12], ticket)));
        assert_eq!(read_relayed(&READY_WORD), Some(Relayed::Ready));
        let packet = wrap_relayed([7; 8], b"voz");
        assert_eq!(read_relayed(&packet), Some(Relayed::Data([7; 8], b"voz")));
        for bad in [&[][..], &[HELLO, 1], &[READY, 1], &[DATA, 1, 2], &[0, 1, 0, 0]] {
            assert_eq!(read_relayed(bad), None);
        }
    }
}
