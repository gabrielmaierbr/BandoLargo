//! O endereço de um servidor, como a pessoa o digita.

use std::fmt;
use std::str::FromStr;

/// Usada quando o endereço não diz outra.
pub const PORT: u16 = 47_800;

/// `bando.exemplo.com`, `203.0.113.5:25000` ou `[2001:db8::1]:25000`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Address {
    pub host: String,
    pub port: u16,
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self { host, port } = self;
        match (host.contains(':'), *port) {
            (true, PORT) => write!(f, "[{host}]"),
            (true, port) => write!(f, "[{host}]:{port}"),
            (false, PORT) => write!(f, "{host}"),
            (false, port) => write!(f, "{host}:{port}"),
        }
    }
}

impl FromStr for Address {
    type Err = ();

    /// Recusa o que não parece um endereço, para um convite pela metade não virar um.
    fn from_str(text: &str) -> Result<Self, ()> {
        // Copiado do navegador, vem com o começo de um link.
        let text = text.trim();
        let text =
            ["https://", "http://"].iter().find_map(|it| text.strip_prefix(it)).unwrap_or(text);
        let text = text.trim_end_matches('/');
        if let Some(rest) = text.strip_prefix('[') {
            let (host, port) = rest.split_once(']').ok_or(())?;
            host.parse::<std::net::Ipv6Addr>().map_err(|_| ())?;
            let port = match port.strip_prefix(':') {
                Some(port) => port.parse().map_err(|_| ())?,
                None if port.is_empty() => PORT,
                None => return Err(()),
            };
            return Ok(Self { host: host.to_ascii_lowercase(), port });
        }
        if text.parse::<std::net::Ipv6Addr>().is_ok() {
            return Ok(Self { host: text.to_ascii_lowercase(), port: PORT });
        }
        let (host, port) = match text.split_once(':') {
            Some((host, port)) => (host, port.parse().map_err(|_| ())?),
            None => (text, PORT),
        };
        let is_name = |part: &str| {
            let is_letter = |letter: char| letter.is_ascii_alphanumeric() || "-_".contains(letter);
            !part.is_empty() && part.len() < 64 && part.chars().all(is_letter)
        };
        let has_dot = host.contains('.') || host.eq_ignore_ascii_case("localhost");
        let is_right = port > 0 && host.len() < 254 && has_dot && host.split('.').all(is_name);
        is_right.then(|| Self { host: host.to_ascii_lowercase(), port }).ok_or(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_people_type() {
        for (typed, host, port, shown) in [
            (" Bando.Exemplo.com ", "bando.exemplo.com", PORT, "bando.exemplo.com"),
            ("203.0.113.5", "203.0.113.5", PORT, "203.0.113.5"),
            ("203.0.113.5:25000", "203.0.113.5", 25_000, "203.0.113.5:25000"),
            ("localhost:5", "localhost", 5, "localhost:5"),
            ("https://bando.exemplo.com/", "bando.exemplo.com", PORT, "bando.exemplo.com"),
            ("2001:DB8::1", "2001:db8::1", PORT, "[2001:db8::1]"),
            ("[2001:db8::1]:7", "2001:db8::1", 7, "[2001:db8::1]:7"),
        ] {
            let address: Address = typed.parse().unwrap();
            assert_eq!((address.host.as_str(), address.port), (host, port), "{typed}");
            assert_eq!(address.to_string(), shown);
            assert_eq!(shown.parse(), Ok(address));
        }
        for wrong in [
            "",
            "bando",
            "BANDO-K7QW",
            "NEKO-K7QW",
            "a..b",
            "a.b:porta",
            "a.b:0",
            "ftp://a.b",
            "a b.c",
            "[a.b]",
            "[::1]x",
            "a.b/c",
        ] {
            assert!(wrong.parse::<Address>().is_err(), "{wrong}");
        }
    }
}
