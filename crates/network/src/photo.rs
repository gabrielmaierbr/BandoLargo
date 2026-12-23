//! A foto de cada pessoa, em uma mensagem só.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use bandolargo_protocol::Control;

use crate::{MOST_PHOTO, Photo};

/// Começo de todo JPEG.
const JPEG: [u8; 3] = [0xFF, 0xD8, 0xFF];

pub fn message(photo: &Photo) -> Control {
    let photo = photo.as_ref().filter(|photo| photo.len() <= MOST_PHOTO);
    Control::Photo(photo.map(|photo| STANDARD.encode(photo)).unwrap_or_default())
}

/// `None` também para o que não for uma foto pequena.
pub fn read(text: &str) -> Photo {
    if text.len() > MOST_PHOTO * 4 / 3 + 4 {
        return None;
    }
    let photo = STANDARD.decode(text).ok()?;
    photo.starts_with(&JPEG).then(|| photo.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_small_pictures_pass() {
        let sent = |size: usize| {
            let mut photo = vec![7; size];
            photo[..3].copy_from_slice(&JPEG);
            let Control::Photo(text) = message(&Some(photo.into())) else { panic!() };
            read(&text).map(|photo| photo.len())
        };
        assert_eq!(
            (sent(9), sent(MOST_PHOTO), sent(MOST_PHOTO + 1)),
            (Some(9), Some(MOST_PHOTO), None)
        );
        assert!(read("").is_none() && read("AAAA").is_none() && read("não").is_none());
        assert!(read(&"/9j/".repeat(MOST_PHOTO)).is_none());
        assert_eq!(message(&None), Control::Photo(String::new()));
    }
}
