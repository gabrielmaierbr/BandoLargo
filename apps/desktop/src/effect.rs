//! O efeito em volta da foto: alguns prontos, desenhados aqui mesmo, e os que as pessoas criam.
//!
//! Um pronto viaja só pelo nome, e cada programa o desenha. Um criado viaja com os quadros: para cada
//! um, as cores e a transparência, em dois JPEG.

use std::f32::consts::{PI, TAU};
use std::io::Cursor;
use std::path::Path;
use std::time::Duration;

use iced::widget::image::Handle;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::{self, FilterType};
use image::{DynamicImage, GrayImage, Luma, Rgb, RgbImage, Rgba, RgbaImage};
use nekoyobu_i18n::Texts;
use nekoyobu_network::MOST_MOTION;

use crate::pictures::{self, Film};
use crate::portraits::Made;

/// Quantas vezes a área do efeito é maior que a foto, que fica no meio.
pub const RATIO: f32 = 2.5;
/// Lado da área, em pontos, ao desenhar e ao guardar.
const SIDE: u32 = 240;
/// Os tamanhos de um criado, do preferido ao último recurso, e as qualidades.
const SIDES: [u32; 3] = [240, 200, 160];
const QUALITIES: [u8; 3] = [75, 55, 35];
/// O modelo para criar um.
const TEMPLATE: u32 = 1000;

const READY: &[u8; 8] = b"NEKOFX00";
const MADE: &[u8; 8] = b"NEKOFX01";
const MOST_FRAMES: usize = 40;
const MOST_READ: usize = 400;
/// Quadros de um pronto, e quanto cada um dura. O último emenda no primeiro.
const FRAMES: u16 = 28;
const PACE: Duration = Duration::from_millis(60);

/// Os que já vêm no programa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ready {
    Fire,
    Snow,
    Petals,
    Stars,
    Rainbow,
}

impl Ready {
    pub const ALL: [Self; 5] = [Self::Fire, Self::Snow, Self::Petals, Self::Stars, Self::Rainbow];

    pub const fn name(self, t: &Texts) -> &'static str {
        let t = &t.settings;
        match self {
            Self::Fire => t.effect_fire,
            Self::Snow => t.effect_snow,
            Self::Petals => t.effect_petals,
            Self::Stars => t.effect_stars,
            Self::Rainbow => t.effect_rainbow,
        }
    }

    fn file(self) -> Vec<u8> {
        let at = Self::ALL.iter().position(|it| *it == self).unwrap_or(0);
        [&READY[..], &[u8::try_from(at).unwrap_or(0)]].concat()
    }

    /// Qual deles está neste arquivo.
    pub fn of(file: &[u8]) -> Option<Self> {
        match file.strip_prefix(READY)? {
            [at] => Self::ALL.get(usize::from(*at)).copied(),
            _ => None,
        }
    }

    pub fn made(self) -> Option<Made> {
        Some(Made { photo: sample(&self.frame(0))?, motion: Some(self.file()) })
    }

    /// Todos, divididos entre os núcleos: quem chama é a janela, e ela não pode esperar.
    fn frames(self) -> Vec<RgbaImage> {
        let cores = std::thread::available_parallelism().map_or(1, usize::from).min(8);
        let all: Vec<_> = (0..FRAMES).collect();
        std::thread::scope(|scope| {
            let parts = all.chunks(all.len().div_ceil(cores));
            let parts = parts.map(|part| {
                let draw = move || part.iter().map(|index| self.frame(*index)).collect::<Vec<_>>();
                scope.spawn(draw)
            });
            let parts: Vec<_> = parts.collect();
            parts.into_iter().flat_map(|part| part.join().unwrap_or_default()).collect()
        })
    }

    fn frame(self, index: u16) -> RgbaImage {
        let now = f32::from(index) / f32::from(FRAMES);
        let mut air = Air::new();
        match self {
            Self::Fire => fire(&mut air, now),
            Self::Snow => snow(&mut air, now),
            Self::Petals => petals(&mut air, now),
            Self::Stars => stars(&mut air, now),
            Self::Rainbow => rainbow(&mut air, now),
        }
        air.finish()
    }
}

/// Os quadros deste arquivo. Vem de outra pessoa, e pode ser qualquer coisa.
pub fn open(file: &[u8]) -> Option<Film> {
    let mut end = Duration::ZERO;
    if let Some(ready) = Ready::of(file) {
        let frames = ready.frames().into_iter().map(|frame| {
            end += PACE;
            (Handle::from_rgba(SIDE, SIDE, frame.into_raw()), end)
        });
        return Film::new(frames.collect::<Vec<_>>().into(), (SIDE, SIDE));
    }
    let (count, mut rest) = file.strip_prefix(MADE)?.split_first()?;
    if usize::from(*count) > MOST_FRAMES {
        return None;
    }
    let (mut frames, mut size) = (Vec::new(), None);
    for _ in 0..*count {
        let (head, content) = rest.split_first_chunk::<10>()?;
        let pace = u64::from(u16::from_be_bytes([head[0], head[1]]));
        let len =
            |at: usize| u32::from_be_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        let (colors, content) = content.split_at_checked(len(2) as usize)?;
        let (veil, left) = content.split_at_checked(len(6) as usize)?;
        let (colors, veil) = (jpeg_in(colors)?.into_rgb8(), jpeg_in(veil)?.into_luma8());
        let now = colors.dimensions();
        if now != veil.dimensions() || now.0 != now.1 || size.is_some_and(|size| size != now) {
            return None;
        }
        size = Some(now);
        let pixels = colors.pixels().zip(veil.pixels());
        let pixels = pixels.flat_map(|(Rgb([r, g, b]), Luma([a]))| [*r, *g, *b, *a]);
        end += Duration::from_millis(pace.max(20));
        frames.push((Handle::from_rgba(now.0, now.1, pixels.collect::<Vec<_>>()), end));
        rest = left;
    }
    Film::new(frames.into(), size?)
}

/// Só um JPEG pequeno.
fn jpeg_in(data: &[u8]) -> Option<DynamicImage> {
    let mut reader = image::ImageReader::with_format(Cursor::new(data), image::ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(SIDE), Some(SIDE));
    reader.limits(limits);
    reader.decode().ok()
}

fn jpeg(picture: &DynamicImage, quality: u8) -> Option<Vec<u8>> {
    let mut file = Vec::new();
    picture.write_with_encoder(JpegEncoder::new_with_quality(&mut file, quality)).ok()?;
    Some(file)
}

/// Uma amostra parada, para quem só guarda imagens.
fn sample(frame: &RgbaImage) -> Option<Vec<u8>> {
    let small = imageops::resize(frame, 64, 64, FilterType::Triangle);
    pictures::jpeg(&small, 8 * 1024)
}

/// Um criado, a partir de um GIF, WebP ou PNG desenhado sobre o modelo. Demora um pouco: chame fora da
/// janela.
pub fn make(path: &Path) -> Option<Made> {
    let mut frames: Vec<_> = pictures::each_frame(path)
        .take(MOST_READ)
        .map(|(frame, pace)| (squared(&frame), pace))
        .collect();
    if frames.is_empty() {
        let whole = pictures::pixels(path)?;
        let whole = RgbaImage::from_raw(whole.size.0, whole.size.1, whole.rgba)?;
        frames.push((squared(&whole), PACE));
    }
    // Pulando alguns, os que ficam duram mais, e o ritmo é o mesmo.
    let step = frames.len().div_ceil(MOST_FRAMES);
    let kept: Vec<_> = frames
        .chunks(step)
        .map(|some| (&some[0].0, some.iter().map(|(_, pace)| *pace).sum::<Duration>()))
        .collect();
    let motion = SIDES
        .into_iter()
        .find_map(|side| QUALITIES.into_iter().find_map(|quality| write(&kept, side, quality)))?;
    Some(Made { photo: sample(kept[0].0)?, motion: Some(motion) })
}

/// A imagem inteira no meio de um quadrado.
fn squared(frame: &RgbaImage) -> RgbaImage {
    let (width, height) = frame.dimensions();
    let longest = width.max(height).max(1);
    let part = |side: u32| (side * SIDE / longest).max(1);
    let (wide, tall) = (part(width), part(height));
    let small = imageops::resize(frame, wide, tall, FilterType::Triangle);
    let mut all = RgbaImage::new(SIDE, SIDE);
    let middle = |side: u32| i64::from((SIDE - side) / 2);
    imageops::overlay(&mut all, &small, middle(wide), middle(tall));
    all
}

fn write(frames: &[(&RgbaImage, Duration)], side: u32, quality: u8) -> Option<Vec<u8>> {
    let mut file = MADE.to_vec();
    file.push(u8::try_from(frames.len()).ok()?);
    for (frame, pace) in frames {
        let small = imageops::resize(*frame, side, side, FilterType::Triangle);
        let veil = GrayImage::from_fn(side, side, |x, y| Luma([small.get_pixel(x, y).0[3]]));
        // Onde nada aparece, a cor média do resto: um corte brusco sujaria a beira.
        let seen = || small.pixels().filter(|it| it.0[3] > 0);
        let count = u64::try_from(seen().count()).unwrap_or(1).max(1);
        let mean = [0, 1, 2].map(|part| {
            let sum: u64 = seen().map(|it| u64::from(it.0[part])).sum();
            u8::try_from(sum / count).unwrap_or(0)
        });
        let colors = RgbImage::from_fn(side, side, |x, y| match small.get_pixel(x, y).0 {
            [_, _, _, 0] => Rgb(mean),
            [r, g, b, _] => Rgb([r, g, b]),
        });
        let colors = jpeg(&colors.into(), quality)?;
        let veil = jpeg(&veil.into(), quality)?;
        file.extend(u16::try_from(pace.as_millis()).unwrap_or(u16::MAX).to_be_bytes());
        file.extend(u32::try_from(colors.len()).ok()?.to_be_bytes());
        file.extend(u32::try_from(veil.len()).ok()?.to_be_bytes());
        file.extend(colors);
        file.extend(veil);
        if file.len() > MOST_MOTION {
            return None;
        }
    }
    Some(file)
}

/// O modelo, em PNG: a área inteira, e no meio dela o lugar exato da foto.
pub fn template() -> Option<Vec<u8>> {
    let ink = Rgba([255, 45, 141, 255]);
    let mut page = RgbaImage::new(TEMPLATE, TEMPLATE);
    #[allow(clippy::cast_precision_loss)]
    for (x, y, pixel) in page.enumerate_pixels_mut() {
        let (across, down) = (x as f32 + 0.5, y as f32 + 0.5);
        let out = beyond(across, down, TEMPLATE as f32);
        let edge = x.min(y).min(TEMPLATE - 1 - x).min(TEMPLATE - 1 - y);
        let is_dash = (x + y) / 14 % 2 == 0;
        if out.abs() < 2.0 || (edge < 3 && is_dash) {
            *pixel = ink;
        } else if out < 0.0 {
            *pixel = Rgba([128, 128, 140, 90]);
        } else if (x == TEMPLATE / 2 || y == TEMPLATE / 2) && is_dash {
            *pixel = Rgba([255, 45, 141, 90]);
        }
    }
    let mut file = Cursor::new(Vec::new());
    page.write_to(&mut file, image::ImageFormat::Png).ok()?;
    Some(file.into_inner())
}

/// A que distância este ponto está da beira da foto, em uma área com este lado. Dentro dela é
/// negativa.
fn beyond(x: f32, y: f32, side: f32) -> f32 {
    let half = side / RATIO / 2.0;
    let round = half * 0.24;
    let away = |at: f32| (at - side / 2.0).abs() - half + round;
    let (x, y) = (away(x), away(y));
    x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) - round
}

/// Um número entre 0 e 1 que parece sorteado, e é sempre o mesmo.
#[allow(clippy::cast_precision_loss)]
fn chance(index: u32, of: u32) -> f32 {
    let mut it = index.wrapping_mul(0x9E37_79B9) ^ of.wrapping_mul(0x85EB_CA6B);
    it ^= it >> 15;
    it = it.wrapping_mul(0x2C1B_3C6D);
    it ^= it >> 12;
    it = it.wrapping_mul(0x297A_2D39);
    it ^= it >> 15;
    (it >> 8) as f32 / (1 << 24) as f32
}

#[allow(clippy::cast_precision_loss)]
const WIDE: f32 = SIDE as f32;
const MIDDLE: f32 = WIDE / 2.0;
const HALF: f32 = WIDE / RATIO / 2.0;

/// Onde o efeito é desenhado: as cores já multiplicadas pela transparência.
struct Air(Vec<[f32; 4]>);

impl Air {
    fn new() -> Self {
        Self(vec![[0.0; 4]; (SIDE * SIDE) as usize])
    }

    /// Pinta em volta de um ponto, por cima do que há. `shape` diz quanto, de 0 a 1.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
    fn paint(
        &mut self,
        (x, y): (f32, f32),
        reach: f32,
        color: [f32; 3],
        shape: impl Fn(f32, f32) -> f32,
    ) {
        let range = |at: f32| {
            let from = (at - reach).floor().clamp(0.0, WIDE) as u32;
            from..(at + reach).ceil().clamp(0.0, WIDE) as u32
        };
        for down in range(y) {
            for across in range(x) {
                let amount = shape(across as f32 + 0.5 - x, down as f32 + 0.5 - y).clamp(0.0, 1.0);
                if amount > 0.0 {
                    let spot = &mut self.0[(down * SIDE + across) as usize];
                    for (part, color) in spot.iter_mut().zip(color.into_iter().chain([1.0])) {
                        *part = part.mul_add(1.0 - amount, color * amount);
                    }
                }
            }
        }
    }

    /// Some perto da beira da área, e quase não cobre a foto.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
    fn finish(self) -> RgbaImage {
        RgbaImage::from_fn(SIDE, SIDE, |x, y| {
            let [r, g, b, a] = self.0[(y * SIDE + x) as usize];
            let (across, down) = (x as f32 + 0.5, y as f32 + 0.5);
            let edge = across.min(down).min(WIDE - across).min(WIDE - down);
            let inside = (-beyond(across, down, WIDE)).max(0.0);
            let keep = (edge / 18.0).min(1.0) * (inside / 7.0).mul_add(-1.0, 1.0).clamp(0.12, 1.0);
            let color = |part: f32| if a > 0.0 { (part / a * 255.0).min(255.0) as u8 } else { 0 };
            Rgba([color(r), color(g), color(b), (a * keep * 255.0).min(255.0) as u8])
        })
    }
}

fn mix(from: [f32; 3], to: [f32; 3], amount: f32) -> [f32; 3] {
    [0, 1, 2].map(|at| (to[at] - from[at]).mul_add(amount.clamp(0.0, 1.0), from[at]))
}

/// Línguas que sobem de toda a beira e afinam, do amarelo ao vermelho.
#[allow(clippy::cast_precision_loss)]
fn fire(air: &mut Air, now: f32) {
    const YELLOW: [f32; 3] = [1.0, 0.88, 0.42];
    const ORANGE: [f32; 3] = [1.0, 0.5, 0.1];
    const RED: [f32; 3] = [0.82, 0.12, 0.05];
    for index in 0..300 {
        let life = (now + chance(index, 1)).fract();
        // A maior parte nasce embaixo, e o resto pelos lados e em cima.
        let along = chance(index, 2);
        let (x, y) = match index % 5 {
            0 | 1 => ((along - 0.5) * 2.1 * HALF, HALF),
            2 => (-HALF, (along - 0.35) * 1.7 * HALF),
            3 => (HALF, (along - 0.35) * 1.7 * HALF),
            _ => ((along - 0.5) * 2.0 * HALF, -HALF),
        };
        // As de cima são as mais altas.
        let height = chance(index, 3).mul_add(34.0, if y < 0.0 { 34.0 } else { 24.0 });
        let sway = (life.mul_add(1.5, chance(index, 4)) * TAU).sin() * 6.0 * life;
        let size = chance(index, 5).mul_add(7.0, 8.0) * (1.0 - life).powf(0.6);
        let place = (MIDDLE + x + sway, height.mul_add(-life, MIDDLE + y + 2.0));
        let color = if life < 0.35 {
            mix(YELLOW, ORANGE, life / 0.35)
        } else {
            mix(ORANGE, RED, (life - 0.35) / 0.65)
        };
        let strength = (life * 6.0).min(1.0) * (1.0 - life).powf(0.8) * 0.75;
        air.paint(place, size * 2.2, color, |x, y| {
            // Mais alta que larga.
            let away = x.hypot(y * 0.55) / size;
            strength * (1.0 - away).max(0.0).powf(0.8)
        });
    }
}

/// Flocos que caem devagar, os de trás menores e mais apagados.
fn snow(air: &mut Air, now: f32) {
    for index in 0..70 {
        let near = chance(index, 1);
        // Voltas inteiras: o último quadro emenda no primeiro.
        let fall = (now + chance(index, 2)).fract();
        let sway = ((now + chance(index, 3)) * TAU).sin() * 5.0;
        let place = (chance(index, 4).mul_add(WIDE, sway), fall * WIDE);
        let size = near.mul_add(2.6, 1.6);
        let strength = near.mul_add(0.5, 0.45);
        air.paint(place, size + 1.5, [0.93, 0.97, 1.0], |x, y| {
            strength * (size - x.hypot(y)).mul_add(0.8, 0.5)
        });
    }
}

/// Pétalas que descem de lado, girando.
fn petals(air: &mut Air, now: f32) {
    for index in 0..26 {
        let fall = (now + chance(index, 1)).fract();
        let drift = fall.mul_add(60.0, chance(index, 2) * (WIDE + 60.0)) - 60.0;
        let sway = ((now + chance(index, 3)) * TAU).sin() * 8.0;
        let turn = (now + chance(index, 4)) * TAU;
        let (sin, cos) = turn.sin_cos();
        let long = chance(index, 5).mul_add(3.5, 5.0);
        // De lado, ela parece mais fina.
        let thin = long * (turn * 2.0 + 1.0).sin().abs().mul_add(0.4, 0.25);
        let color = mix([1.0, 0.72, 0.82], [0.98, 0.5, 0.68], chance(index, 6));
        air.paint((drift + sway, fall * WIDE), long + 1.5, color, |x, y| {
            let (along, across) = (x * cos + y * sin, y * cos - x * sin);
            let away = (along / long).hypot(across / thin);
            0.92 * (1.0 - away) * thin * 0.9
        });
    }
}

/// Estrelas de quatro pontas que acendem e apagam em volta.
fn stars(air: &mut Air, now: f32) {
    for index in 0..34 {
        let around = chance(index, 1) * TAU;
        let away = chance(index, 2).mul_add(42.0, HALF + 12.0);
        // Em volta de um quadrado, e não de uma roda.
        let reach = away / around.cos().abs().max(around.sin().abs()).max(0.76);
        let place = (around.cos().mul_add(reach, MIDDLE), around.sin().mul_add(reach, MIDDLE));
        let light = (((now + chance(index, 3)) * TAU).sin() * 0.5 + 0.5).powi(2);
        let size = chance(index, 4).mul_add(7.0, 5.0) * light.mul_add(0.6, 0.4);
        let color = mix([1.0, 0.93, 0.66], [0.78, 0.86, 1.0], chance(index, 5));
        air.paint(place, size, color, |x, y| {
            let arms = (x.abs() / size).sqrt() + (y.abs() / size).sqrt();
            light * (1.0 - arms) * 3.0
        });
    }
}

/// Um contorno que passa por todas as cores, com uma névoa em volta.
fn rainbow(air: &mut Air, now: f32) {
    let place = (MIDDLE, MIDDLE);
    let whole = [1.0, 1.0, 1.0];
    air.paint(place, MIDDLE, whole, |x, y| {
        let out = beyond(x + MIDDLE, y + MIDDLE, WIDE);
        let line = (3.0 - (out - 3.0).abs()).clamp(0.0, 1.0);
        let mist = if out > 0.0 { 0.55 * (1.0 - out / 34.0).max(0.0).powi(2) } else { 0.0 };
        line.max(mist)
    });
    #[allow(clippy::cast_precision_loss)]
    for (at, spot) in air.0.iter_mut().enumerate() {
        let (x, y) = ((at as u32 % SIDE) as f32 - MIDDLE, (at as u32 / SIDE) as f32 - MIDDLE);
        let turn = (y.atan2(x) / TAU + now).rem_euclid(1.0);
        let part = |shift: f32| ((turn + shift) * TAU).cos().mul_add(0.5, 0.5);
        let color = [part(0.0), part(-1.0 / 3.0), part(-2.0 / 3.0)];
        for (part, color) in spot.iter_mut().zip(color) {
            *part *= color.mul_add(0.85, 0.15);
        }
    }
    // Um ponto de luz dá a volta mais depressa.
    let (sin, cos) = (now * 2.0 * PI).sin_cos();
    let reach = (HALF + 4.0) / cos.abs().max(sin.abs()).max(0.76);
    let place = (cos.mul_add(reach, MIDDLE), sin.mul_add(reach, MIDDLE));
    air.paint(place, 12.0, whole, |x, y| 0.9 * (1.0 - x.hypot(y) / 12.0).max(0.0).powi(2));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ready_ones_open_and_stay_out_of_the_face() {
        for ready in Ready::ALL {
            let made = ready.made().unwrap();
            let file = made.motion.unwrap();
            assert_eq!((file.len(), Ready::of(&file)), (9, Some(ready)));
            assert!(made.photo.starts_with(&[0xFF, 0xD8]));
            for index in [0, FRAMES / 2] {
                let frame = ready.frame(index);
                assert!(frame.pixels().filter(|it| it.0[3] > 60).count() > 300, "{ready:?} sumiu");
                let middle = (100..140).flat_map(|x| (100..140).map(move |y| (x, y)));
                let most = middle.map(|(x, y)| frame.get_pixel(x, y).0[3]).max().unwrap();
                assert!(most < 40, "{ready:?} cobre o rosto: {most}");
                assert!((0..SIDE).all(|at| frame.get_pixel(at, 0).0[3] < 20), "{ready:?} cortado");
            }
            // O último quadro emenda no primeiro: o seguinte a ele seria igual.
            assert_eq!(ready.frame(0).as_raw().len(), ready.frame(FRAMES).as_raw().len());
        }
        assert!(Ready::of(b"NEKOFX00").is_none() && Ready::of(b"NEKOFX00\xFF").is_none());
    }

    /// `cargo test --release -p nekoyobu how_long -- --ignored --nocapture`
    #[test]
    #[ignore = "mede a velocidade deste computador"]
    fn how_long_each_one_takes_to_open() {
        for ready in Ready::ALL {
            let start = std::time::Instant::now();
            let film = open(&ready.file()).unwrap();
            println!("{ready:?}: {} quadros em {:?}", film.frames().len(), start.elapsed());
        }
    }

    /// Um GIF feito sobre o modelo chega ao outro lado com a transparência, no lugar certo.
    #[test]
    fn a_made_one_keeps_its_place_and_its_holes() {
        use image::codecs::gif::GifEncoder;
        use image::{Delay, Frame};
        let folder = std::env::temp_dir().join(format!("neko-efeito-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("meu.gif");
        let frame = |shift: u32| {
            let picture = RgbaImage::from_fn(500, 500, |x, _| {
                if x < 100 + shift { Rgba([255, 120, 0, 255]) } else { Rgba([0; 4]) }
            });
            Frame::from_parts(picture, 0, 0, Delay::from_numer_denom_ms(80, 1))
        };
        let mut encoder = GifEncoder::new(std::fs::File::create(&path).unwrap());
        encoder.encode_frames((0..60).map(frame)).unwrap();
        drop(encoder);
        let made = make(&path).unwrap();
        let file = made.motion.unwrap();
        assert!(file.len() <= MOST_MOTION && Ready::of(&file).is_none());
        let film = open(&file).unwrap();
        assert_eq!((film.size(), film.frames().len()), ((SIDE, SIDE), 30));
        let Handle::Rgba { pixels, .. } = &film.frames()[0].0 else { panic!() };
        let at = |x: usize, y: usize| pixels[(y * SIDE as usize + x) * 4 + 3];
        assert!(at(10, 120) > 240 && at(200, 120) < 15);
        // Uma parada também vale.
        let still = folder.join("meu.png");
        frame(0).into_buffer().save(&still).unwrap();
        assert_eq!(open(&make(&still).unwrap().motion.unwrap()).unwrap().frames().len(), 1);
        // O que vem de outra pessoa pode ser qualquer coisa.
        for end in [0, 8, 9, 12, file.len() / 2] {
            assert!(open(&file[..end]).is_none(), "{end}");
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_template_marks_the_place_of_the_photo() {
        let page = image::load_from_memory(&template().unwrap()).unwrap().into_rgba8();
        assert_eq!(page.dimensions(), (TEMPLATE, TEMPLATE));
        // A foto ocupa de 300 a 700.
        assert_eq!((page.get_pixel(310, 400).0[3], page.get_pixel(290, 400).0[3]), (90, 0));
        assert_eq!((page.get_pixel(400, 690).0[3], page.get_pixel(400, 710).0[3]), (90, 0));
    }
}
