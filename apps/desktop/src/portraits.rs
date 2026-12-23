//! Fotos de perfil: a minha, já pequena para mandar, e as de quem está na sala.

use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::path::Path;
use std::sync::Arc;

use bandolargo_network::{MOST_PHOTO, PeerId, Person, Photo};
use iced::Rectangle;
use iced::widget::image::Handle;
use image::RgbaImage;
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

/// Imagem escolhida, à espera do recorte.
pub struct Draft {
    whole: RgbaImage,
    pub handle: Handle,
    pub size: (u32, u32),
}

impl std::fmt::Debug for Draft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Draft").field("size", &self.size).finish_non_exhaustive()
    }
}

/// Basta para o recorte mais aproximado, sem pesar na memória.
const DRAFT: u32 = 1600;
/// A que aparece na janela. As maiores que 2 MB só são desenhadas um instante depois.
const SHOWN: u32 = 700;

/// Demora um pouco: chame fora da janela.
pub fn open(path: &Path) -> Option<Draft> {
    let whole = pictures::pixels(path)?;
    let whole = RgbaImage::from_raw(whole.size.0, whole.size.1, whole.rgba)?;
    let whole = at_most(whole, DRAFT);
    let shown = at_most(whole.clone(), SHOWN);
    let handle = Handle::from_rgba(shown.width(), shown.height(), shown.into_raw());
    let size = whole.dimensions();
    Some(Draft { whole, handle, size })
}

fn at_most(picture: RgbaImage, most: u32) -> RgbaImage {
    let (width, height) = picture.dimensions();
    let longest = width.max(height);
    if longest <= most {
        return picture;
    }
    let part = |side: u32| {
        u32::try_from(u64::from(side) * u64::from(most) / u64::from(longest)).unwrap_or(most).max(1)
    };
    imageops::resize(&picture, part(width), part(height), FilterType::Triangle)
}

/// O quadrado escolhido: o centro, em parte da imagem, e quanto ela foi aproximada, em porcentagem.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cut {
    pub x: f32,
    pub y: f32,
    pub zoom: u16,
}

impl Default for Cut {
    fn default() -> Self {
        Self { x: 0.5, y: 0.5, zoom: 100 }
    }
}

#[allow(clippy::cast_precision_loss)]
impl Cut {
    pub const ZOOM: RangeInclusive<u16> = 100..=400;

    /// Lado do quadrado, em pontos da imagem.
    fn side(self, (width, height): (u32, u32)) -> f32 {
        width.min(height) as f32 * 100.0 / f32::from(self.zoom.max(1))
    }

    /// Sem passar das bordas da imagem.
    pub fn inside(self, size: (u32, u32)) -> Self {
        let zoom = self.zoom.clamp(*Self::ZOOM.start(), *Self::ZOOM.end());
        let half = Self { zoom, ..self }.side(size) / 2.0;
        let hold = |center: f32, whole: u32| {
            let margin = (half / whole as f32).min(0.5);
            center.clamp(margin, 1.0 - margin)
        };
        Self { x: hold(self.x, size.0), y: hold(self.y, size.1), zoom }
    }

    /// Arrastada por esta distância, com o quadrado mostrado em `shown` pontos.
    pub fn moved(self, size: (u32, u32), by: (f32, f32), shown: f32) -> Self {
        let scale = self.side(size) / shown;
        let (x, y) = (by.0 * scale / size.0 as f32, by.1 * scale / size.1 as f32);
        Self { x: self.x - x, y: self.y - y, ..self }
    }

    /// Onde desenhar a imagem inteira para o quadrado ocupar `shown` pontos.
    pub fn place(self, size: (u32, u32), shown: f32) -> Rectangle {
        let scale = shown / self.side(size);
        let (width, height) = (size.0 as f32 * scale, size.1 as f32 * scale);
        let (x, y) = (shown / 2.0 - self.x * width, shown / 2.0 - self.y * height);
        Rectangle { x, y, width, height }
    }
}

/// O recorte, pequeno, em JPEG. Demora um pouco: chame fora da janela.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn make(draft: &Draft, cut: Cut) -> Option<Vec<u8>> {
    let (width, height) = draft.size;
    let cut = cut.inside(draft.size);
    let side = (cut.side(draft.size).round() as u32).clamp(1, width.min(height));
    let start = |center: f32, whole: u32| {
        let start = center.mul_add(whole as f32, -(side as f32 / 2.0));
        (start.round().max(0.0) as u32).min(whole - side)
    };
    let part =
        imageops::crop_imm(&draft.whole, start(cut.x, width), start(cut.y, height), side, side);
    let small = imageops::resize(&*part, SIDE, SIDE, FilterType::Lanczos3);
    pictures::jpeg(&small, MOST_PHOTO)
}

#[cfg(test)]
mod tests {
    use image::Rgba;

    use super::*;

    /// A imagem tem quatro cores, uma em cada canto.
    #[test]
    fn the_chosen_part_is_what_goes() {
        let whole = RgbaImage::from_fn(400, 200, |x, y| {
            Rgba([if x < 200 { 250 } else { 10 }, if y < 100 { 250 } else { 10 }, 60, 255])
        });
        let handle = Handle::from_rgba(1, 1, vec![0; 4]);
        let draft = Draft { whole, handle, size: (400, 200) };
        let color = |cut: Cut| {
            let photo = make(&draft, cut).unwrap();
            let [r, g, ..] = image::load_from_memory(&photo).unwrap().to_rgb8()[(112, 112)].0;
            (r > 128, g > 128)
        };
        let at = |x, y| Cut { x, y, zoom: 200 };
        assert_eq!(color(at(0.2, 0.2)), (true, true));
        assert_eq!(color(at(0.9, 0.9)), (false, false));
        // Arrastar a imagem para a direita mostra o que está à esquerda, e nunca passa da borda.
        let cut = Cut::default().moved((400, 200), (150.0, 0.0), 300.0);
        assert!((cut.x - 0.25).abs() < 0.001, "{cut:?}");
        let far = cut.moved((400, 200), (9_000.0, 9_000.0), 300.0).inside((400, 200));
        assert_eq!((far.x, far.y), (0.25, 0.5));
        assert_eq!(Cut { zoom: 9_000, ..cut }.inside((400, 200)).zoom, 400);
        // O quadrado escolhido ocupa a área inteira.
        let place = Cut::default().place((400, 200), 300.0);
        assert_eq!((place.x, place.y, place.width, place.height), (-150.0, 0.0, 600.0, 300.0));
    }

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
        let draft = open(&path).unwrap();
        let photo = make(&draft, Cut::default()).unwrap();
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
        assert!(open(&path).is_none());
        std::fs::remove_file(path).unwrap();
    }
}
