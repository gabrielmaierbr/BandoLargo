//! Convite: endereços do anfitrião e uma senha sorteada para esta sala.
//!
//! É a única validação de convite, para texto colado e, no futuro, para link clicado.

use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::str::FromStr;

/// Sem letras e números que se confundem.
const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
/// Mais que isto não é um convite nosso.
const MAX_ADDRESSES: usize = 8;
/// Cinco bits por letra: 80 bits.
const SECRET_LEN: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invite {
    /// Caminhos até o anfitrião. Quem entra tenta todos.
    pub addresses: Vec<SocketAddr>,
    pub secret: String,
}

impl Invite {
    /// # Errors
    /// Quando o sistema não consegue sortear.
    pub fn new(addresses: Vec<SocketAddr>) -> Result<Self, getrandom::Error> {
        Ok(Self { addresses, secret: random_secret()? })
    }

    /// Só alcança quem está na mesma rede.
    pub fn is_local(&self) -> bool {
        self.addresses.iter().all(|address| is_local(address.ip()))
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

impl fmt::Display for Invite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, address) in self.addresses.iter().enumerate() {
            write!(f, "{}{address}", if index == 0 { "" } else { "," })?;
        }
        write!(f, "#{}", self.secret)
    }
}

impl FromStr for Invite {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let (addresses, secret) = text.trim().split_once('#').ok_or(())?;
        let secret = secret.to_ascii_uppercase();
        if secret.len() != SECRET_LEN || !secret.bytes().all(|byte| ALPHABET.contains(&byte)) {
            return Err(());
        }
        let addresses: Vec<SocketAddr> =
            addresses.split(',').map(str::parse).collect::<Result<_, _>>().map_err(drop)?;
        if addresses.is_empty() || addresses.len() > MAX_ADDRESSES {
            return Err(());
        }
        Ok(Self { addresses, secret })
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
    fn rejects_malformed_text() {
        for text in ["", "192.168.0.10:47800", "192.168.0.10#AAAAAAAAAAAAAAAA", "1.2.3.4:5#CURTO"] {
            assert!(text.parse::<Invite>().is_err(), "{text}");
        }
    }
}
