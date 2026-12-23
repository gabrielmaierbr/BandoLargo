//! Imagens pequenas que cabem em uma mensagem: a foto de cada pessoa e a de um link.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use bandolargo_protocol::Control;

use crate::{MOST_PHOTO, Photo};

/// Começo de todo JPEG.
const JPEG: [u8; 3] = [0xFF, 0xD8, 0xFF];

pub fn message(photo: &Photo) -> Control {
    Control::Photo(write(photo, MOST_PHOTO))
}

/// Vazio quando não há, ou passa do tamanho.
pub fn write(photo: &Photo, most: usize) -> String {
    let photo = photo.as_ref().filter(|photo| photo.len() <= most);
    photo.map(|photo| STANDARD.encode(photo)).unwrap_or_default()
}

/// `None` também para o que não for uma foto pequena.
pub fn read(text: &str, most: usize) -> Photo {
    if text.len() > most * 4 / 3 + 4 {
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
            read(&text, MOST_PHOTO).map(|photo| photo.len())
        };
        assert_eq!(
            (sent(9), sent(MOST_PHOTO), sent(MOST_PHOTO + 1)),
            (Some(9), Some(MOST_PHOTO), None)
        );
        for wrong in ["", "AAAA", "não", &"/9j/".repeat(MOST_PHOTO)] {
            assert!(read(wrong, MOST_PHOTO).is_none());
        }
        assert_eq!(message(&None), Control::Photo(String::new()));
    }
}
