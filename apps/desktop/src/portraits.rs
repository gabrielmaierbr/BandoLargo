//! Fotos de perfil: a minha, já pequena para mandar, e as de quem está na sala.
//!
//! Uma foto animada vai em duas versões: a parada, que todas as versões do programa mostram, e
//! os quadros, cada um em JPEG, em um formato só nosso.

use std::collections::HashMap;
use std::hash::Hash;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bandolargo_network::{MOST_MOTION, MOST_PHOTO, PeerId, Person, Photo, PublicKey};
use iced::Rectangle;
use iced::widget::image::Handle;
use image::RgbaImage;
use image::imageops::{self, FilterType};

use crate::pictures::{self, Film};

/// Lado, em pontos. Basta para o maior cartão em uma tela com escala.
const SIDE: u32 = 224;
/// O que se aceita de outra pessoa.
const LARGEST: u32 = 512;

/// Lados de uma foto animada, do preferido ao último recurso.
const MOTION_SIDES: [u32; 3] = [160, 128, 96];
/// Quadros que vão. De uma animação mais longa, alguns são pulados.
const MOST_FRAMES: usize = 48;
/// Quadros que chegam a ser lidos do arquivo escolhido.
const MOST_READ: usize = 400;
/// Começo dos quadros, para não confundir com outra coisa.
const MARK: &[u8; 8] = b"BANDOGIF";

/// O arquivo, e a imagem que há nele. O mesmo com os quadros, se ela for animada.
#[derive(Debug)]
struct Portrait {
    photo: Arc<[u8]>,
    shown: Option<Handle>,
    motion: Photo,
    film: Option<Film>,
}

/// Prontas para mostrar. Sem `PeerId`, a minha.
#[derive(Debug, Default)]
pub struct Portraits {
    all: HashMap<Option<PeerId>, Portrait>,
    /// As dos membros dos servidores.
    members: HashMap<PublicKey, Portrait>,
    /// Com outro programa na frente, as animadas param, para não gastar a placa de vídeo.
    pub is_still: bool,
}

impl Portraits {
    pub fn of(&self, id: Option<PeerId>) -> Option<&Handle> {
        self.show(self.all.get(&id)?)
    }

    pub fn of_member(&self, key: PublicKey) -> Option<&Handle> {
        self.show(self.members.get(&key)?)
    }

    fn show<'a>(&self, portrait: &'a Portrait) -> Option<&'a Handle> {
        let film = portrait.film.as_ref().filter(|_| !self.is_still);
        film.map(Film::now).or(portrait.shown.as_ref())
    }

    /// Alguma se move agora. As dos membros só contam com um servidor à vista.
    pub fn is_moving(&self, has_members: bool) -> bool {
        let members = self.members.values().filter(|_| has_members);
        !self.is_still && self.all.values().chain(members).any(|it| it.film.is_some())
    }

    /// A minha, e a versão animada dela.
    pub fn mine(&self) -> (Photo, Photo) {
        let mine = self.all.get(&None);
        mine.map_or((None, None), |mine| (Some(mine.photo.clone()), mine.motion.clone()))
    }

    pub fn set(&mut self, id: Option<PeerId>, photo: Photo, motion: Photo) {
        put(&mut self.all, id, photo, motion);
    }

    pub fn set_member(&mut self, key: PublicKey, photo: Photo, motion: Photo) {
        put(&mut self.members, key, photo, motion);
    }

    pub fn keep_members(&mut self, wants: impl Fn(&PublicKey) -> bool) {
        self.members.retain(|key, _| wants(key));
    }

    /// As de quem está na sala agora. A minha fica.
    pub fn follow(&mut self, people: &[Person]) {
        self.all.retain(|id, _| id.is_none_or(|id| people.iter().any(|person| person.id == id)));
        for person in people {
            self.set(Some(person.id), person.photo.clone(), person.motion.clone());
        }
    }
}

fn put<K: Copy + Eq + Hash>(all: &mut HashMap<K, Portrait>, id: K, photo: Photo, motion: Photo) {
    let Some(photo) = photo else {
        all.remove(&id);
        return;
    };
    if all.get(&id).is_none_or(|known| known.photo != photo) {
        let shown = pictures::open_small(&photo, LARGEST).map(|(handle, _)| handle);
        all.insert(id, Portrait { photo, shown, motion: None, film: None });
    }
    if let Some(known) = all.get_mut(&id).filter(|known| known.motion != motion) {
        known.film = motion.as_deref().and_then(read_frames);
        known.motion = motion;
    }
}

/// Os quadros em um arquivo só: quantos são e, de cada um, a duração, o tamanho e o JPEG.
fn write_frames(frames: &[(Vec<u8>, Duration)]) -> Option<Vec<u8>> {
    let mut file = MARK.to_vec();
    file.push(u8::try_from(frames.len()).ok()?);
    for (picture, pace) in frames {
        let pace = u16::try_from(pace.as_millis()).unwrap_or(u16::MAX);
        file.extend(pace.to_be_bytes());
        file.extend(u16::try_from(picture.len()).ok()?.to_be_bytes());
        file.extend(picture);
    }
    (file.len() <= MOST_MOTION).then_some(file)
}

/// O contrário. Vem de outra pessoa, e pode ser qualquer coisa.
fn read_frames(file: &[u8]) -> Option<Film> {
    let (count, mut rest) = file.strip_prefix(MARK)?.split_first()?;
    if usize::from(*count) > MOST_FRAMES || *count < 2 {
        return None;
    }
    let (mut frames, mut end, mut size) = (Vec::new(), Duration::ZERO, (0, 0));
    for _ in 0..*count {
        let (head, content) = rest.split_first_chunk::<4>()?;
        let pace = u64::from(u16::from_be_bytes([head[0], head[1]]));
        let len = usize::from(u16::from_be_bytes([head[2], head[3]]));
        let (picture, left) = content.split_at_checked(len)?;
        let (handle, dimensions) = pictures::open_small(picture, MOTION_SIDES[0])?;
        end += Duration::from_millis(pace.max(20));
        frames.push((handle, end));
        (rest, size) = (left, dimensions);
    }
    Film::new(frames, size)
}

/// Imagem escolhida, à espera do recorte.
pub struct Draft {
    path: PathBuf,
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
    Some(Draft { path: path.to_owned(), whole, handle, size })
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

/// O recorte, pequeno, em JPEG, e os quadros dele, se a imagem for animada. Demora um pouco: chame
/// fora da janela.
pub fn make(draft: &Draft, cut: Cut) -> Option<Made> {
    let photo = pictures::jpeg(&square(&draft.whole, cut, SIDE), MOST_PHOTO)?;
    Some(Made { photo, motion: animate(draft, cut) })
}

/// Pronta para guardar e mandar.
#[derive(Debug, Clone)]
pub struct Made {
    pub photo: Vec<u8>,
    pub motion: Option<Vec<u8>>,
}

/// `None` se a imagem for parada.
fn animate(draft: &Draft, cut: Cut) -> Option<Vec<u8>> {
    let frames = pictures::each_frame(&draft.path).take(MOST_READ);
    let frames: Vec<_> =
        frames.map(|(frame, pace)| (square(&frame, cut, MOTION_SIDES[0]), pace)).collect();
    if frames.len() < 2 {
        return None;
    }
    // Pulando alguns, os que ficam duram mais, e o ritmo é o mesmo.
    let step = frames.len().div_ceil(MOST_FRAMES);
    let kept: Vec<_> = frames
        .chunks(step)
        .map(|some| (&some[0].0, some.iter().map(|(_, pace)| *pace).sum::<Duration>()))
        .collect();
    let most = (MOST_MOTION - MARK.len() - 1) / kept.len() - 4;
    MOTION_SIDES.into_iter().find_map(|side| {
        let small = |(frame, pace): &(&RgbaImage, Duration)| {
            let frame = at_most((*frame).clone(), side);
            Some((pictures::jpeg(&frame, most)?, *pace))
        };
        write_frames(&kept.iter().map(small).collect::<Option<Vec<_>>>()?)
    })
}

/// O quadrado escolhido, com `shown` pontos de lado.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn square(whole: &RgbaImage, cut: Cut, shown: u32) -> RgbaImage {
    let (width, height) = whole.dimensions();
    let cut = cut.inside((width, height));
    let side = (cut.side((width, height)).round() as u32).clamp(1, width.min(height));
    let start = |center: f32, whole: u32| {
        let start = center.mul_add(whole as f32, -(side as f32 / 2.0));
        (start.round().max(0.0) as u32).min(whole - side)
    };
    let part = imageops::crop_imm(whole, start(cut.x, width), start(cut.y, height), side, side);
    imageops::resize(&*part, shown, shown, FilterType::Lanczos3)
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
        let draft = Draft { path: PathBuf::new(), whole, handle, size: (400, 200) };
        let color = |cut: Cut| {
            let photo = make(&draft, cut).unwrap().photo;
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
    fn a_gif_keeps_moving_and_always_fits() {
        use image::codecs::gif::GifEncoder;
        use image::{Delay, Frame};

        let path = std::env::temp_dir().join(format!("bando-perfil-{}.gif", std::process::id()));
        // Cem quadros de chiado, o pior caso, de 40 ms.
        let mut seed = 7_u32;
        let frames = (0..100).map(|_| {
            let picture = RgbaImage::from_fn(200, 150, |_, _| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let [a, b, c, _] = seed.to_le_bytes();
                Rgba([a, b, c, 255])
            });
            Frame::from_parts(picture, 0, 0, Delay::from_numer_denom_ms(40, 1))
        });
        GifEncoder::new(std::fs::File::create(&path).unwrap()).encode_frames(frames).unwrap();
        let made = make(&open(&path).unwrap(), Cut::default()).unwrap();
        let motion = made.motion.unwrap();
        assert!(motion.len() <= MOST_MOTION && made.photo.len() <= MOST_PHOTO);
        assert_eq!(usize::from(motion[MARK.len()]), 100_usize.div_ceil(3));
        let mut portraits = Portraits::default();
        portraits.set(None, Some(made.photo.clone().into()), Some(motion.clone().into()));
        assert!(portraits.is_moving(false) && portraits.mine().1.is_some());
        let still = |portraits: &Portraits| portraits.all[&None].shown.as_ref().unwrap().id();
        assert_ne!(portraits.of(None).unwrap().id(), still(&portraits));
        // Com outro programa na frente, fica parada.
        portraits.is_still = true;
        assert!(
            !portraits.is_moving(false) && portraits.of(None).unwrap().id() == still(&portraits)
        );
        // Cortada, ou com quadros demais, não derruba nada: fica a parada.
        let mut many = motion.clone();
        many[MARK.len()] = 255;
        for wrong in [&motion[..motion.len() - 1], &motion[..20], &many, b"nada"] {
            assert!(read_frames(wrong).is_none());
        }
        std::fs::remove_file(path).unwrap();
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
        let Made { photo, motion } = make(&draft, Cut::default()).unwrap();
        assert!(motion.is_none());
        assert!(photo.len() <= MOST_PHOTO, "{}", photo.len());
        let mut portraits = Portraits::default();
        portraits.set(None, Some(photo.into()), None);
        assert!(portraits.of(None).is_some());
        // Nem toda imagem é uma imagem.
        portraits.set(Some(PeerId(1)), Some(vec![0xFF, 0xD8, 0xFF, 0].into()), None);
        assert!(portraits.of(Some(PeerId(1))).is_none());
        portraits.follow(&[]);
        assert!(portraits.mine().0.is_some() && portraits.all.len() == 1);
        portraits.set(None, None, None);
        assert!(portraits.mine().0.is_none());
        std::fs::write(&path, b"nada").unwrap();
        assert!(open(&path).is_none());
        std::fs::remove_file(path).unwrap();
    }
}
