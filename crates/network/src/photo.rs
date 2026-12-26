//! Imagens pequenas que cabem em uma mensagem: a foto de cada pessoa e a de um link.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use nekoyobu_protocol::Control;

use crate::{Look, MOST_MOTION, MOST_PHOTO, Photo};

/// O que cabe em cada parte de uma foto animada.
const PART: usize = 32 * 1024;

/// Começo de todo JPEG.
const JPEG: [u8; 3] = [0xFF, 0xD8, 0xFF];

pub fn message(photo: &Photo) -> Control {
    Control::Photo(write(photo, MOST_PHOTO))
}

/// Uma foto animada em partes, na ordem.
pub fn parts(motion: &Photo) -> Vec<Control> {
    split(motion, |part, of, data| Control::Motion { part, of, data })
}

/// A imagem larga do perfil. Até a parada espera a vez: só aparece quando alguém abre o perfil.
pub fn banner(banner: &Look) -> Vec<Control> {
    let still = Control::Banner(write(&banner.still, MOST_PHOTO));
    let motion = split(&banner.motion, |part, of, data| Control::MovingBanner { part, of, data });
    std::iter::once(still).chain(motion).collect()
}

/// O efeito em volta da foto.
pub fn effect(effect: &Look) -> Vec<Control> {
    let still = Control::Effect(write(&effect.still, MOST_PHOTO));
    let motion = split(&effect.motion, |part, of, data| Control::MovingEffect { part, of, data });
    std::iter::once(still).chain(motion).collect()
}

/// De qual das imagens é uma parte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Photo,
    Banner,
    Effect,
}

pub const fn kind(part: &Control) -> Kind {
    match part {
        Control::Banner(_) | Control::MovingBanner { .. } => Kind::Banner,
        Control::Effect(_) | Control::MovingEffect { .. } => Kind::Effect,
        _ => Kind::Photo,
    }
}

fn split(motion: &Photo, make: impl Fn(u8, u8, String) -> Control) -> Vec<Control> {
    let Some(motion) = motion.as_ref().filter(|motion| motion.len() <= MOST_MOTION) else {
        return Vec::new();
    };
    let parts = motion.chunks(PART);
    let Ok(of) = u8::try_from(parts.len()) else { return Vec::new() };
    (0..of).zip(parts).map(|(part, data)| make(part, of, STANDARD.encode(data))).collect()
}

/// O que já chegou de uma foto animada.
#[derive(Default)]
pub struct Arriving {
    data: Vec<u8>,
    next: u8,
}

impl Arriving {
    /// Junta uma parte. Devolve a foto quando ela está inteira. Fora de ordem ou grande demais,
    /// recomeça.
    pub fn take(&mut self, part: u8, of: u8, data: &str) -> Photo {
        let data = STANDARD.decode(data).unwrap_or_default();
        if part == 0 {
            *self = Self::default();
        }
        if part != self.next || data.is_empty() || self.data.len() + data.len() > MOST_MOTION {
            *self = Self::default();
            return None;
        }
        self.data.extend(data);
        self.next += 1;
        (self.next == of).then(|| std::mem::take(self).data.into())
    }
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
    fn moving_pictures_travel_in_parts() {
        let motion: Photo = Some((0..=250).cycle().take(MOST_MOTION).collect::<Vec<u8>>().into());
        let parts = parts(&motion);
        assert_eq!(parts.len(), 8);
        let take = |order: &[usize]| {
            let mut arriving = Arriving::default();
            let mut last = None;
            for index in order {
                assert!(parts[*index].encode().len() < 64 * 1024);
                let Control::Motion { part, of, data } = &parts[*index] else { panic!() };
                last = arriving.take(*part, *of, data);
            }
            last
        };
        assert_eq!(take(&[0, 1, 2, 3, 4, 5, 6, 7]), motion);
        // Interrompida no meio e mandada de novo.
        assert_eq!(take(&[0, 1, 2, 0, 1, 2, 3, 4, 5, 6, 7]), motion);
        assert_eq!(take(&[0, 1, 3, 2, 4, 5, 6, 7]), None);
        assert!(super::parts(&Some(vec![0; MOST_MOTION + 1].into())).is_empty());
        let mut arriving = Arriving::default();
        assert_eq!(arriving.take(0, 0, "AAAA"), None);
        assert_eq!(arriving.take(0, 1, "não"), None);
    }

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
