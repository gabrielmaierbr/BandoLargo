//! Convite: endereço do anfitrião e uma senha sorteada para esta sala.
//!
//! É a única validação de convite, para texto colado e, no futuro, para link clicado.

use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::str::FromStr;

/// Sem letras e números que se confundem.
const ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
/// Cinco bits por letra: 80 bits.
const SECRET_LEN: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invite {
    pub address: SocketAddr,
    pub secret: String,
}

impl Invite {
    pub fn new(address: SocketAddr) -> Result<Self, getrandom::Error> {
        let mut bytes = [0; SECRET_LEN];
        getrandom::fill(&mut bytes)?;
        let secret = bytes.iter().map(|byte| char::from(ALPHABET[usize::from(byte % 32)]));
        Ok(Self { address, secret: secret.collect() })
    }

    /// O endereço só existe dentro de uma rede local.
    pub fn is_local(&self) -> bool {
        match self.address.ip() {
            IpAddr::V4(ip) => ip.is_private() || ip.is_loopback() || ip.is_link_local(),
            IpAddr::V6(ip) => {
                ip.is_unique_local() || ip.is_loopback() || ip.is_unicast_link_local()
            }
        }
    }

    /// Compara sem revelar pelo tempo quantas letras acertaram.
    pub fn accepts(&self, secret: &str) -> bool {
        secret.len() == self.secret.len()
            && secret.bytes().zip(self.secret.bytes()).fold(0, |diff, (a, b)| diff | (a ^ b)) == 0
    }
}

impl fmt::Display for Invite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}#{}", self.address, self.secret)
    }
}

impl FromStr for Invite {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let (address, secret) = text.trim().split_once('#').ok_or(())?;
        let secret = secret.to_ascii_uppercase();
        if secret.len() != SECRET_LEN || !secret.bytes().all(|byte| ALPHABET.contains(&byte)) {
            return Err(());
        }
        Ok(Self { address: address.parse().map_err(drop)?, secret })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invite_round_trips_and_checks_secret() {
        let invite = Invite::new("192.168.0.10:47800".parse().unwrap()).unwrap();
        assert!(invite.is_local());
        let read: Invite = format!("  {invite}\n").parse().unwrap();
        assert_eq!(read, invite);
        assert!(invite.accepts(&read.secret));
        assert!(!invite.accepts("AAAAAAAAAAAAAAAA"));
        assert!(!invite.accepts(""));
        assert_ne!(Invite::new(invite.address).unwrap().secret, invite.secret);
    }

    #[test]
    fn rejects_malformed_text() {
        for text in ["", "192.168.0.10:47800", "192.168.0.10#AAAAAAAAAAAAAAAA", "1.2.3.4:5#CURTO"] {
            assert!(text.parse::<Invite>().is_err(), "{text}");
        }
    }
}
