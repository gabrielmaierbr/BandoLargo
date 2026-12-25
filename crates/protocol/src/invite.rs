//! Convite: endereços do anfitrião e uma senha sorteada para esta sala.
//!
//! É a única validação de convite, para texto colado e, no futuro, para link clicado.

use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::str::FromStr;

use crate::relay::LentPass;

/// Sem letras e números que se confundem.
const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
/// Mais que isto não é um convite nosso.
const MAX_ADDRESSES: usize = 8;
/// Cinco bits por letra: 80 bits.
const SECRET_LEN: usize = 16;

/// A sala passa pelo servidor de quem a criou, e ninguém vê o IP de ninguém.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lent {
    /// `endereço:porta`.
    pub server: String,
    pub pass: LentPass,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invite {
    /// Caminhos até o anfitrião. Quem entra tenta todos.
    pub addresses: Vec<SocketAddr>,
    pub secret: String,
    /// Ponto de encontro. Com ele, o convite não leva endereço nenhum.
    pub server: Option<String>,
    /// Só as versões desde a 0.16.0 leem um convite com isto.
    pub lent: Option<Lent>,
}

impl Invite {
    /// # Errors
    /// Quando o sistema não consegue sortear.
    pub fn new(addresses: Vec<SocketAddr>) -> Result<Self, getrandom::Error> {
        Ok(Self { addresses, secret: random_secret()?, server: None, lent: None })
    }

    /// Só alcança quem está na mesma rede.
    pub fn is_local(&self) -> bool {
        self.server.is_none() && self.addresses.iter().all(|address| is_local(address.ip()))
    }

    pub fn accepts(&self, secret: &str) -> bool {
        same_secret(&self.secret, secret)
    }
}

/// # Errors
/// Quando o sistema não consegue sortear.
pub fn random_secret() -> Result<String, getrandom::Error> {
    let mut bytes = [0; SECRET_LEN];
    getrandom::fill(&mut bytes)?;
    Ok(bytes.iter().map(|byte| char::from(ALPHABET[usize::from(byte % 32)])).collect())
}

/// Endereço que não atravessa a internet.
pub fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_loopback() || ip.is_unicast_link_local(),
    }
}

/// Compara sem revelar pelo tempo quantas letras acertaram.
pub fn same_secret(right: &str, given: &str) -> bool {
    given.len() == right.len()
        && given.bytes().zip(right.bytes()).fold(0, |diff, (a, b)| diff | (a ^ b)) == 0
}

/// Cinco bits por letra.
fn letters(bytes: &[u8]) -> String {
    let (mut text, mut buffer, mut bits) = (String::new(), 0_u32, 0);
    for byte in bytes {
        buffer = buffer << 8 | u32::from(*byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            text.push(char::from(ALPHABET[(buffer >> bits & 31) as usize]));
        }
    }
    if bits > 0 {
        text.push(char::from(ALPHABET[(buffer << (5 - bits) & 31) as usize]));
    }
    text
}

/// Os primeiros grupos de quatro letras, separados por traços, para ler em voz alta.
pub fn group_letters(bytes: &[u8], groups: usize) -> String {
    let text = letters(bytes);
    let groups = text.as_bytes().chunks(4).take(groups).map(String::from_utf8_lossy);
    groups.collect::<Vec<_>>().join("-")
}

fn bytes(text: &str) -> Option<Vec<u8>> {
    let (mut bytes, mut buffer, mut bits) = (Vec::new(), 0_u32, 0);
    for letter in text.bytes() {
        let value = ALPHABET.iter().position(|known| *known == letter)?;
        buffer = buffer << 5 | u32::try_from(value).ok()?;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            bytes.push((buffer >> bits & 0xFF) as u8);
        }
    }
    Some(bytes)
}

/// Pega letra trocada ou convite cortado. Não protege contra adulteração: quem decide se a
/// senha vale é o anfitrião.
fn checksum(bytes: &[u8]) -> [u8; 2] {
    let sum = bytes
        .iter()
        .fold(0x811C_9DC5_u32, |sum, byte| (sum ^ u32::from(*byte)).wrapping_mul(0x0100_0193));
    ((sum >> 16 ^ sum & 0xFFFF) as u16).to_be_bytes()
}

/// Um código só, sem endereço à mostra. É para não expor o IP em uma captura de tela ou em um
/// grupo, e não é criptografia: quem tem o convite precisa do endereço para chegar à sala.
impl fmt::Display for Invite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write(brand::INVITE, f)
    }
}

impl Invite {
    /// O mesmo código como as versões até a 0.18.0 o leem. É o que os programas mandam uns aos
    /// outros, e o que fica nas salas salvas.
    pub fn in_old_words(&self) -> String {
        struct Old<'a>(&'a Invite);
        impl fmt::Display for Old<'_> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.write(brand::OLD.invite, f)
            }
        }
        Old(self).to_string()
    }

    fn write(&self, prefix: &str, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut content = Vec::new();
        if let Some(server) = &self.server {
            content.extend([1, u8::try_from(server.len()).map_err(|_| fmt::Error)?]);
            content.extend(server.bytes());
        }
        if let Some(lent) = &self.lent {
            content.extend([2, u8::try_from(lent.server.len()).map_err(|_| fmt::Error)?]);
            content.extend(lent.server.bytes());
            content.extend(lent.pass);
        }
        for address in &self.addresses {
            match address.ip() {
                IpAddr::V4(ip) => {
                    content.push(4);
                    content.extend(ip.octets());
                }
                IpAddr::V6(ip) => {
                    content.push(6);
                    content.extend(ip.octets());
                }
            }
            content.extend(address.port().to_be_bytes());
        }
        content.extend(checksum(&[&content, self.secret.as_bytes()].concat()));
        write!(f, "{prefix}{}{}", self.secret, letters(&content))
    }
}

/// Um nome de servidor, com o tamanho antes.
fn place(content: &[u8]) -> Option<(String, &[u8])> {
    let (len, rest) = content.split_first()?;
    let (name, rest) = rest.split_at_checked(usize::from(*len))?;
    let is_valid = |byte: &u8| {
        byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b':' | b'[' | b']')
    };
    let is_name = !name.is_empty() && name.iter().all(is_valid);
    is_name.then(|| String::from_utf8(name.to_vec()).ok().map(|name| (name, rest))).flatten()
}

/// O que o código guarda, uma coisa atrás da outra.
fn places(mut content: &[u8]) -> Option<(Vec<SocketAddr>, Option<String>, Option<Lent>)> {
    let (mut found, mut server, mut lent) = (Vec::new(), None, None);
    while let Some((kind, rest)) = content.split_first() {
        let (ip, rest): (IpAddr, _) = match kind {
            1 if server.is_none() => {
                let (name, rest) = place(rest)?;
                (server, content) = (Some(name), rest);
                continue;
            }
            2 if lent.is_none() => {
                let (server, rest) = place(rest)?;
                let (pass, rest) = rest.split_first_chunk()?;
                (lent, content) = (Some(Lent { server, pass: *pass }), rest);
                continue;
            }
            4 => rest.split_first_chunk::<4>().map(|(ip, rest)| ((*ip).into(), rest))?,
            6 => rest.split_first_chunk::<16>().map(|(ip, rest)| ((*ip).into(), rest))?,
            _ => return None,
        };
        let (port, rest) = rest.split_first_chunk::<2>()?;
        found.push(SocketAddr::new(ip, u16::from_be_bytes(*port)));
        content = rest;
    }
    let is_enough = server.is_some() || !found.is_empty();
    (is_enough && found.len() <= MAX_ADDRESSES).then_some((found, server, lent))
}

impl FromStr for Invite {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        // Aplicativos de conversa podem quebrar o código em linhas.
        let text: String = text.split_whitespace().collect::<String>().to_ascii_uppercase();
        let code = brand::bare_invite(&text).ok_or(())?;
        let (secret, rest) = code.split_at_checked(SECRET_LEN).ok_or(())?;
        let content = bytes(rest).filter(|_| bytes(secret).is_some()).ok_or(())?;
        let (content, sum) = content.split_last_chunk::<2>().ok_or(())?;
        if checksum(&[content, secret.as_bytes()].concat()) != *sum {
            return Err(());
        }
        let (addresses, server, lent) = places(content).ok_or(())?;
        Ok(Self { addresses, secret: secret.to_owned(), server, lent })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invite_round_trips_and_checks_secret() {
        let invite = Invite::new(vec!["192.168.0.10:47800".parse().unwrap()]).unwrap();
        assert!(invite.is_local());
        let read: Invite = format!("  {invite}\n").parse().unwrap();
        assert_eq!(read, invite);
        assert!(invite.accepts(&read.secret));
        assert!(!invite.accepts("AAAAAAAAAAAAAAAA"));
        assert!(!invite.accepts(""));
        assert_ne!(Invite::new(Vec::new()).unwrap().secret, invite.secret);

        let everywhere = Invite {
            addresses: vec![
                "192.168.0.10:47800".parse().unwrap(),
                "[2804:14c::7]:47800".parse().unwrap(),
                "200.1.2.3:47801".parse().unwrap(),
            ],
            ..invite
        };
        assert!(!everywhere.is_local());
        assert_eq!(everywhere.to_string().parse(), Ok(everywhere));
    }

    #[test]
    fn address_is_not_readable_and_typos_are_caught() {
        let invite = Invite {
            addresses: vec!["200.1.2.3:47801".parse().unwrap()],
            secret: "K7QWMRT4XH2PZN8C".into(),
            server: None,
            lent: None,
        };
        let code = invite.to_string();
        assert!(!code.contains("200") && !code.contains('.') && code.len() < 45, "{code}");
        assert_eq!(code.to_lowercase().parse(), Ok(invite.clone()));
        let (start, end) = code.split_at(20);
        assert_eq!(format!("{start}\n {end}").parse(), Ok(invite.clone()));
        // O começo diz o que é, e os dois nomes valem. O resto é o mesmo.
        let old = invite.in_old_words();
        assert!(code.starts_with("NEKO-") && old.starts_with("BANDO-"));
        assert_eq!(brand::bare_invite(&old), brand::bare_invite(&code));
        assert_eq!(old.parse(), Ok(invite.clone()));
        for index in brand::INVITE.len()..code.len() - 1 {
            let mut wrong = code.clone().into_bytes();
            wrong[index] = if wrong[index] == b'A' { b'B' } else { b'A' };
            assert!(String::from_utf8(wrong).unwrap().parse::<Invite>().is_err(), "{index}");
            assert!(code[..index].parse::<Invite>().is_err(), "{index}");
        }
    }

    #[test]
    fn meeting_point_replaces_the_address() {
        let server = Some("bando.exemplo.workers.dev".to_owned());
        let invite = Invite { server, ..Invite::new(Vec::new()).unwrap() };
        assert!(!invite.is_local());
        assert_eq!(invite.to_string().parse(), Ok(invite.clone()));
        let through = Lent { server: "[2804::7]:47800".into(), pass: [7; 12] };
        let through = Invite { lent: Some(through), ..invite.clone() };
        assert_eq!(through.to_string().parse(), Ok(through));
        let strange = Invite { server: Some("a/b?c".into()), ..invite };
        assert!(strange.to_string().parse::<Invite>().is_err());
    }

    #[test]
    fn rejects_malformed_text() {
        for text in
            ["", "BANDO-", "NEKO-", "192.168.0.10:47800#AAAAAAAAAAAAAAAA", "BANDO-ÇÇÇÇÇÇÇÇÇÇÇ"]
        {
            assert!(text.parse::<Invite>().is_err(), "{text}");
        }
    }
}
