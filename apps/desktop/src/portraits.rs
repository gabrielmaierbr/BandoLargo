//! Fotos de perfil: a minha, já pequena para mandar, e as de quem está na sala.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use bandolargo_network::{MOST_PHOTO, PeerId, Person, Photo};
use iced::widget::image::Handle;
use image::imageops::{self, FilterType};

use crate::pictures;

/// Lado, em pontos. Basta para o maior cartão em uma tela com escala.
const SIDE: u32 = 224;
/// O que se aceita de outra pessoa.
const LARGEST: u32 = 512;

/// O arquivo, e a imagem que há nele.
type Portrait = (Arc<[u8]>, Option<Handle>);

/// Prontas para mostrar. Sem `PeerId`, a minha.
#[derive(Debug, Default)]
pub struct Portraits(HashMap<Option<PeerId>, Portrait>);

impl Portraits {
    pub fn of(&self, id: Option<PeerId>) -> Option<&Handle> {
        self.0.get(&id)?.1.as_ref()
    }

    pub fn mine(&self) -> Photo {
        self.0.get(&None).map(|(photo, _)| photo.clone())
    }

    pub fn set(&mut self, id: Option<PeerId>, photo: Photo) {
        let Some(photo) = photo else {
            self.0.remove(&id);
            return;
        };
        if self.0.get(&id).is_none_or(|(known, _)| *known != photo) {
            let shown = pictures::open_small(&photo, LARGEST).map(|(handle, _)| handle);
            self.0.insert(id, (photo, shown));
        }
    }

    /// As de quem está na sala agora. A minha fica.
    pub fn follow(&mut self, people: &[Person]) {
        self.0.retain(|id, _| id.is_none_or(|id| people.iter().any(|person| person.id == id)));
        for person in people {
            self.set(Some(person.id), person.photo.clone());
        }
    }
}

/// O meio da imagem, quadrado e pequeno, em JPEG. Demora um pouco: chame fora da janela.
pub fn make(path: &Path) -> Option<Vec<u8>> {
    let whole = pictures::pixels(path)?;
    let (width, height) = whole.size;
    let side = width.min(height);
    let whole = image::RgbaImage::from_raw(width, height, whole.rgba)?;
    let middle = imageops::crop_imm(&whole, (width - side) / 2, (height - side) / 2, side, side);
    let small = imageops::resize(&*middle, SIDE, SIDE, FilterType::Lanczos3);
    pictures::jpeg(&small, MOST_PHOTO)
}

#[cfg(test)]
mod tests {
    use image::{Rgba, RgbaImage};

    use super::*;

    #[test]
    fn photos_are_cut_square_and_always_fit() {
        let path = std::env::temp_dir().join(format!("bando-foto-{}.png", std::process::id()));
        // Chiado, o pior caso para comprimir, com as pontas de outra cor.
        let mut seed = 7_u32;
        RgbaImage::from_fn(900, 300, |x, _| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [a, b, c, _] = seed.to_le_bytes();
            if (300..600).contains(&x) { Rgba([a, b, c, 255]) } else { Rgba([255, 0, 0, 255]) }
        })
        .save(&path)
        .unwrap();
        let photo = make(&path).unwrap();
        assert!(photo.len() <= MOST_PHOTO, "{}", photo.len());
        let mut portraits = Portraits::default();
        portraits.set(None, Some(photo.into()));
        assert!(portraits.of(None).is_some());
        // Nem toda imagem é uma imagem.
        portraits.set(Some(PeerId(1)), Some(vec![0xFF, 0xD8, 0xFF, 0].into()));
        assert!(portraits.of(Some(PeerId(1))).is_none());
        portraits.follow(&[]);
        assert!(portraits.mine().is_some() && portraits.0.len() == 1);
        portraits.set(None, None);
        assert!(portraits.mine().is_none());
        std::fs::write(&path, b"nada").unwrap();
        assert!(make(&path).is_none());
        std::fs::remove_file(path).unwrap();
    }
}
