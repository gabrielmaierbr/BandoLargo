//! A segunda verificação: um código de seis números que muda a cada 30 segundos, o mesmo dos
//! aplicativos autenticadores (RFC 6238). Não há conta: o servidor conhece a chave de cada pessoa, e
//! pede o código quando ela chega de um computador que ele ainda não conhece.

use aws_lc_rs::hmac;

const STEP: u64 = 30;
const LETTERS: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
const SECRET: usize = 20;

/// O segredo que o aplicativo autenticador e o servidor dividem.
#[derive(Clone, PartialEq, Eq)]
pub struct Guard([u8; SECRET]);

impl std::fmt::Debug for Guard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Guard(…)")
    }
}

impl std::fmt::Display for Guard {
    /// Em base 32, como os autenticadores leem.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Vinte bytes são exatamente 32 letras.
        for part in self.0.as_chunks::<5>().0 {
            let bits = part.iter().fold(0_u64, |all, byte| all << 8 | u64::from(*byte));
            for at in (0..8).rev() {
                let letter = LETTERS[(bits >> (5 * at) & 31) as usize];
                write!(f, "{}", char::from(letter))?;
            }
        }
        Ok(())
    }
}

impl std::str::FromStr for Guard {
    type Err = ();

    fn from_str(text: &str) -> Result<Self, ()> {
        let mut secret = [0; SECRET];
        let letters: Vec<u8> = text.bytes().filter(|byte| !byte.is_ascii_whitespace()).collect();
        if letters.len() != 32 {
            return Err(());
        }
        for (part, out) in letters.as_chunks::<8>().0.iter().zip(secret.as_chunks_mut::<5>().0) {
            let mut bits = 0_u64;
            for letter in part {
                let letter = letter.to_ascii_uppercase();
                let value = LETTERS.iter().position(|known| *known == letter).ok_or(())?;
                bits = bits << 5 | value as u64;
            }
            out.copy_from_slice(&bits.to_be_bytes()[3..]);
        }
        Ok(Self(secret))
    }
}

impl Guard {
    /// # Errors
    /// Quando o sistema não consegue sortear.
    pub fn random() -> crate::Result<Self> {
        let mut secret = [0; SECRET];
        aws_lc_rs::rand::fill(&mut secret).map_err(|_| "sem números aleatórios")?;
        Ok(Self(secret))
    }

    /// O endereço que o autenticador lê no desenho.
    pub fn link(&self, server: &str) -> String {
        let name: String = server
            .bytes()
            .map(|byte| match byte {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => char::from(byte).to_string(),
                _ => format!("%{byte:02X}"),
            })
            .collect();
        format!("otpauth://totp/BandoLargo:{name}?secret={self}&issuer=BandoLargo")
    }

    fn code_of(&self, step: u64) -> u32 {
        let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, &self.0);
        let tag = hmac::sign(&key, &step.to_be_bytes());
        let tag = tag.as_ref();
        let at = usize::from(tag[19] & 15);
        let part = [tag[at] & 0x7F, tag[at + 1], tag[at + 2], tag[at + 3]];
        u32::from_be_bytes(part) % 1_000_000
    }

    /// O código neste instante, em segundos desde 1970.
    pub fn code(&self, seconds: u64) -> String {
        format!("{:06}", self.code_of(seconds / STEP))
    }

    /// Confere, com meio minuto de folga entre os relógios. Devolve de quando era, para o mesmo código
    /// não valer de novo: só um mais novo que `last` serve.
    pub fn check(&self, code: &str, seconds: u64, last: u64) -> Option<u64> {
        let digits: String = code.chars().filter(|letter| !letter.is_whitespace()).collect();
        let is_code = digits.len() == 6 && digits.bytes().all(|byte| byte.is_ascii_digit());
        let code: u32 = digits.parse().ok().filter(|_| is_code)?;
        let now = seconds / STEP;
        (now.saturating_sub(1)..=now + 1).find(|step| *step > last && self.code_of(*step) == code)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Os exemplos da própria RFC 6238.
    #[test]
    fn agrees_with_every_authenticator() {
        let guard = Guard(*b"12345678901234567890");
        assert_eq!(guard.to_string(), "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        assert_eq!("gezdgnbvgy3tqojq gezdgnbvgy3tqojq".parse(), Ok(guard.clone()));
        for (at, code) in [(59, "287082"), (1_111_111_109, "081804"), (20_000_000_000, "353130")] {
            assert_eq!(guard.code(at), code);
        }
        assert!("curto".parse::<Guard>().is_err() && "1".repeat(32).parse::<Guard>().is_err());
        assert!(guard.link("Toca do João").contains("BandoLargo:Toca%20do%20Jo%C3%A3o?secret=GEZ"));
    }

    #[test]
    fn a_code_works_once_and_for_a_short_time() {
        let guard = Guard::random().unwrap();
        let now = 1_800_000_010;
        let code = guard.code(now);
        let step = guard.check(&code, now + 20, 0).unwrap();
        assert_eq!(guard.check(&code, now + 20, step), None, "usado");
        assert_eq!(guard.check(&code, now + 90, 0), None, "velho");
        for wrong in ["", "12345", "1234567", "abcdef", "+12345"] {
            assert_eq!(guard.check(wrong, now, 0), None);
        }
    }
}
