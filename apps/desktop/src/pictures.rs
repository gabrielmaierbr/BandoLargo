//! Imagens e vídeos do chat: aparecem na conversa e somem ao sair da sala.

use std::fs;
use std::io::{BufReader, Cursor};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant, SystemTime};

use crate::film::audio_comes_alone;
use iced::widget::image::Handle;
use image::codecs::{
    bmp::BmpDecoder, gif::GifDecoder, jpeg::JpegEncoder, png::PngDecoder, webp::WebPDecoder,
};
use image::imageops::{self, FilterType};
use image::{
    AnimationDecoder, DynamicImage, Frames, ImageBuffer, ImageDecoder, ImageFormat, ImageReader,
    Limits, RgbImage, Rgba, RgbaImage,
};
use nekoyobu_network::{FileId, clean_file_name};
use nekoyobu_window::{Pasted, Pixels};

/// Maior que isto, é preciso aceitar, como qualquer arquivo.
const LARGEST_FILE: u64 = 10 * 1024 * 1024;
/// Quanto pode chegar sozinho em uma chamada.
const MOST: u64 = 300 * 1024 * 1024;
/// Lado maior do que se guarda para mostrar. Salvar usa o arquivo original.
const SIDE: u32 = 1600;
/// O mesmo no chat de um servidor, em que há um histórico inteiro de imagens.
pub const LIGHT: u32 = 840;
/// Uma imagem pequena no disco pode pedir uma memória enorme ao abrir.
const LARGEST_SIDE: u32 = 12_000;
const MEMORY: u64 = 256 * 1024 * 1024;
/// Lados de uma imagem animada, do preferido ao último recurso, e a memória de todos os quadros.
const FILM_SIDES: [u32; 4] = [480, 320, 200, 120];
const FILM_MEMORY: usize = 96 * 1024 * 1024;
const LIGHT_SIDES: [u32; 3] = [320, 200, 120];
const LIGHT_MEMORY: usize = 24 * 1024 * 1024;
/// Muitas dizem “o mais rápido possível”. Os navegadores as mostram neste ritmo.
const USUAL_PACE: Duration = Duration::from_millis(100);

/// Restos de um programa que não fechou direito.
const FORGOTTEN: Duration = Duration::from_secs(24 * 3600);

#[derive(Debug, Clone)]
pub enum Picture {
    /// Ainda chegando, ou sendo aberta.
    Waiting,
    Ready(Handle, (u32, u32)),
    Moving(Arc<Film>),
}

impl Picture {
    /// O que mostrar agora.
    pub fn now(&self) -> Option<(&Handle, (u32, u32))> {
        match self {
            Self::Waiting => None,
            Self::Ready(handle, size) => Some((handle, *size)),
            Self::Moving(film) => Some((film.now(), film.size)),
        }
    }

    /// Quanto ocupa da memória, em bytes.
    pub fn weight(&self) -> usize {
        let of = |(width, height): (u32, u32)| width as usize * height as usize * 4;
        match self {
            Self::Waiting => 0,
            Self::Ready(_, size) => of(*size),
            Self::Moving(film) => film.frames.len() * of(film.size),
        }
    }

    pub const fn is_moving(&self) -> bool {
        matches!(self, Self::Moving(_))
    }
}

/// Uma imagem animada, que se repete sem fim.
#[derive(Debug)]
pub struct Film {
    /// Cada quadro, e quando ele termina. A mesma imagem em dois lugares usa os mesmos.
    frames: Arc<Reel>,
    size: (u32, u32),
    since: Instant,
}

pub type Reel = Vec<(Handle, Duration)>;

impl Film {
    pub fn new(frames: Arc<Reel>, size: (u32, u32)) -> Option<Self> {
        (!frames.is_empty()).then(|| Self { frames, size, since: Instant::now() })
    }

    pub const fn frames(&self) -> &Arc<Reel> {
        &self.frames
    }

    pub const fn size(&self) -> (u32, u32) {
        self.size
    }

    /// O quadro de agora.
    pub fn now(&self) -> &Handle {
        self.at(self.since.elapsed())
    }

    fn at(&self, time: Duration) -> &Handle {
        let end = self.frames.last().map_or(Duration::ZERO, |(_, end)| *end);
        let time = time.as_nanos() % end.as_nanos().max(1);
        let index = self.frames.partition_point(|(_, end)| end.as_nanos() <= time);
        &self.frames[index.min(self.frames.len() - 1)].0
    }
}

pub const KINDS: &[&str] = &["png", "jpg", "jpeg", "webp", "gif"];

pub fn is_picture(name: &str) -> bool {
    let kind = name.rsplit_once('.').map(|(_, kind)| kind.to_lowercase());
    kind.is_some_and(|kind| KINDS.contains(&kind.as_str()))
}

/// Uma imagem que não precisa ser aceita como um arquivo.
pub fn comes_alone(name: &str, size: u64) -> bool {
    is_picture(name) && size <= LARGEST_FILE
}

/// Onde ficam as que chegaram nesta chamada. Descartar apaga todas.
#[derive(Debug, Default)]
pub struct Album {
    folder: Option<PathBuf>,
    used: u64,
    /// Quantas imagens colei.
    pasted: u32,
}

impl Album {
    fn root() -> PathBuf {
        std::env::temp_dir().join("Nekoyobu")
    }

    /// Onde guardar esta, se ela puder chegar sozinha.
    pub fn place_for(&mut self, id: FileId, name: &str, size: u64) -> Option<PathBuf> {
        let is_welcome = comes_alone(name, size) || audio_comes_alone(name, size);
        if !is_welcome || self.used + size > MOST {
            return None;
        }
        let place = self.place(id, name)?;
        self.used += size;
        Some(place)
    }

    /// Uma pasta só para uma imagem colada por mim.
    pub fn place_pasted(&mut self) -> Option<PathBuf> {
        self.pasted += 1;
        // O dono zero nunca é uma pessoa da sala, e nesta conta não há outro.
        let id = FileId { owner: None, number: u32::MAX - self.pasted };
        self.place(id, "imagem.png")?.parent().map(Path::to_owned)
    }

    /// Um lugar só para este arquivo, com o nome dele: é o nome que aparece ao colar em outro lugar.
    pub fn place(&mut self, id: FileId, name: &str) -> Option<PathBuf> {
        if self.folder.is_none() {
            clean_up(&Self::root());
            // Cada conversa tem a sua, e a apaga quando acaba.
            static NEXT: AtomicU32 = AtomicU32::new(0);
            let next = NEXT.fetch_add(1, Ordering::Relaxed);
            let folder = Self::root().join(format!("{}-{next}", std::process::id()));
            fs::create_dir_all(&folder).ok()?;
            self.folder = Some(folder);
        }
        let owner = id.owner.map_or(0, |owner| owner.0);
        let folder = self.folder.as_ref()?.join(format!("{owner}-{}", id.number));
        fs::create_dir_all(&folder).ok()?;
        Some(folder.join(clean_file_name(name)))
    }
}

impl Drop for Album {
    fn drop(&mut self) {
        if let Some(folder) = &self.folder {
            let _ = fs::remove_dir_all(folder);
        }
    }
}

fn clean_up(root: &Path) {
    let Ok(folders) = fs::read_dir(root) else { return };
    let mine = format!("{}-", std::process::id());
    for folder in folders.flatten() {
        // Com o programa aberto há dias, uma conversa antiga ainda pode estar à vista.
        if folder.file_name().to_string_lossy().starts_with(&mine) {
            continue;
        }
        let changed = folder.metadata().and_then(|it| it.modified()).ok();
        let age = changed.and_then(|at| SystemTime::now().duration_since(at).ok());
        if age.is_some_and(|age| age > FORGOTTEN) {
            let _ = fs::remove_dir_all(folder.path());
        }
    }
}

pub fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(LARGEST_SIDE);
    limits.max_image_height = Some(LARGEST_SIDE);
    limits.max_alloc = Some(MEMORY);
    limits
}

/// Os quadros, se for uma imagem animada.
fn frames(path: &Path, format: ImageFormat) -> Option<Frames<'static>> {
    let file = BufReader::new(fs::File::open(path).ok()?);
    Some(match format {
        ImageFormat::Gif => {
            let mut decoder = GifDecoder::new(file).ok()?;
            decoder.set_limits(limits()).ok()?;
            decoder.into_frames()
        }
        ImageFormat::WebP => {
            let mut decoder = WebPDecoder::new(file).ok()?;
            decoder.set_limits(limits()).ok()?;
            if !decoder.has_animation() {
                return None;
            }
            decoder.into_frames()
        }
        ImageFormat::Png => {
            let decoder = PngDecoder::with_limits(file, limits()).ok()?;
            if !decoder.is_apng().ok()? {
                return None;
            }
            decoder.apng().ok()?.into_frames()
        }
        _ => return None,
    })
}

/// Quadros neste tamanho. `Err` quando não cabem na memória, com os que couberam.
fn film(frames: Frames<'_>, side: u32, most: usize) -> Result<Film, Film> {
    let (mut shown, mut size, mut used, mut end) = (Vec::new(), (1, 1), 0, Duration::ZERO);
    // Um quadro estragado no fim não perde os outros.
    for frame in frames.map_while(Result::ok) {
        let pace = Duration::from(frame.delay());
        end += if pace <= Duration::from_millis(10) { USUAL_PACE } else { pace };
        let mut pixels = frame.into_buffer();
        let (width, height) = pixels.dimensions();
        if width.max(height) > side {
            size = reduced((width, height), side);
            pixels = imageops::resize(&pixels, size.0, size.1, FilterType::Triangle);
        } else {
            size = (width, height);
        }
        used += pixels.len();
        shown.push((Handle::from_rgba(size.0, size.1, pixels.into_raw()), end));
        if used > most {
            return Err(Film { frames: shown.into(), size, since: Instant::now() });
        }
    }
    Ok(Film { frames: shown.into(), size, since: Instant::now() })
}

fn reduced((width, height): (u32, u32), side: u32) -> (u32, u32) {
    let longest = u64::from(width.max(height).max(1));
    let part = |length: u32| {
        u32::try_from(u64::from(length) * u64::from(side) / longest).unwrap_or(side).max(1)
    };
    (part(width), part(height))
}

/// Animada, no maior tamanho em que todos os quadros cabem. `None` se ela for parada.
fn moving(path: &Path, format: ImageFormat, sides: &[u32], most: usize) -> Option<Picture> {
    let mut last = None;
    for side in sides {
        match film(frames(path, format)?, *side, most) {
            Ok(film) if film.frames.len() < 2 => return None,
            Ok(film) => return Some(Picture::Moving(Arc::new(film))),
            // Longa demais até no menor: mostra o começo.
            Err(film) => last = Some(Picture::Moving(Arc::new(film))),
        }
    }
    last
}

/// Cada quadro de uma imagem animada, e quanto ele dura. Vazio se ela for parada.
pub fn each_frame(path: &Path) -> impl Iterator<Item = (RgbaImage, Duration)> {
    let format = || ImageReader::open(path).ok()?.with_guessed_format().ok()?.format();
    let frames = format().and_then(|format| frames(path, format));
    frames.into_iter().flatten().map_while(Result::ok).map(|frame| {
        let pace = Duration::from(frame.delay());
        let pace = if pace <= Duration::from_millis(10) { USUAL_PACE } else { pace };
        (frame.into_buffer(), pace)
    })
}

/// Abre e reduz. Pode levar um instante: chame fora da thread da janela.
pub fn load(path: &Path) -> Option<Picture> {
    load_within(path, SIDE, &FILM_SIDES, FILM_MEMORY)
}

/// O mesmo, mais leve.
pub fn load_light(path: &Path) -> Option<Picture> {
    load_within(path, LIGHT, &LIGHT_SIDES, LIGHT_MEMORY)
}

/// Para uma grade de muitas.
pub fn load_tiny(path: &Path) -> Option<Picture> {
    const MOST: usize = 4 * 1024 * 1024;
    load_within(path, 192, &[160, 120], MOST)
}

fn load_within(path: &Path, side: u32, sides: &[u32], most: usize) -> Option<Picture> {
    let mut reader = ImageReader::new(BufReader::new(fs::File::open(path).ok()?));
    reader.limits(limits());
    // Vale o conteúdo, e não o que o nome diz.
    let reader = reader.with_guessed_format().ok()?;
    if let Some(film) = reader.format().and_then(|format| moving(path, format, sides, most)) {
        return Some(film);
    }
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().ok();
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    if picture.width().max(picture.height()) > side {
        picture = picture.resize(side, side, FilterType::Triangle);
    }
    // Fotos de celular dizem para que lado ficam.
    if let Some(orientation) = orientation {
        picture.apply_orientation(orientation);
    }
    let pixels = picture.into_rgba8();
    let size = pixels.dimensions();
    Some(Picture::Ready(Handle::from_rgba(size.0, size.1, pixels.into_raw()), size))
}

/// A imagem inteira, para copiar. Das animadas, o primeiro quadro.
pub fn pixels(path: &Path) -> Option<Pixels> {
    let mut reader = ImageReader::new(BufReader::new(fs::File::open(path).ok()?));
    reader.limits(limits());
    let mut decoder = reader.with_guessed_format().ok()?.into_decoder().ok()?;
    let orientation = decoder.orientation().ok();
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    if let Some(orientation) = orientation {
        picture.apply_orientation(orientation);
    }
    let picture = picture.into_rgba8();
    Some(Pixels { size: picture.dimensions(), rgba: picture.into_raw() })
}

/// Uma imagem colada vira um arquivo do chat, em PNG. Uma enorme vai em JPEG, para chegar sozinha
/// aos outros. Demora um pouco: chame fora da janela.
pub fn keep_pasted(pasted: Pasted, folder: &Path) -> Option<PathBuf> {
    let picture = match pasted {
        Pasted::Files(_) => return None,
        Pasted::Png(data) => {
            let mut reader = ImageReader::with_format(Cursor::new(data), ImageFormat::Png);
            reader.limits(limits());
            reader.decode().ok()?
        }
        Pasted::Bitmap(data) => {
            let decoder = BmpDecoder::new_without_file_header(Cursor::new(data)).ok()?;
            DynamicImage::from_decoder(decoder).ok()?
        }
        Pasted::Pixels(Pixels { size, rgba }) => {
            DynamicImage::ImageRgba8(RgbaImage::from_raw(size.0, size.1, rgba)?)
        }
    };
    let mut picture = picture.into_rgba8();
    // Muitos programas deixam a transparência toda zerada, sem querer dizer nada com isso.
    if picture.pixels().all(|pixel| pixel.0[3] == 0) {
        picture.pixels_mut().for_each(|pixel| pixel.0[3] = 255);
    }
    fs::create_dir_all(folder).ok()?;
    let path = folder.join("imagem.png");
    picture.save_with_format(&path, ImageFormat::Png).ok()?;
    if fs::metadata(&path).ok()?.len() <= LARGEST_FILE {
        return Some(path);
    }
    let _ = fs::remove_file(path);
    let path = folder.join("imagem.jpg");
    fs::write(&path, jpeg(&picture, usize::try_from(LARGEST_FILE).ok()?)?).ok()?;
    Some(path)
}

/// Em JPEG, com até `most` bytes.
pub fn jpeg(picture: &RgbaImage, most: usize) -> Option<Vec<u8>> {
    // O JPEG não tem transparência. Sobre preto, um recorte ficaria com letras sumidas no escuro.
    let mut solid = RgbImage::new(picture.width(), picture.height());
    for (from, to) in picture.pixels().zip(solid.pixels_mut()) {
        let [r, g, b, a] = from.0.map(u32::from);
        let over = |part: u32| u8::try_from((part * a + 0x24 * (255 - a)) / 255).unwrap_or(255);
        to.0 = [over(r), over(g), over(b)];
    }
    let solid = DynamicImage::ImageRgb8(solid);
    [85, 70, 50, 30].into_iter().find_map(|quality| {
        let mut file = Vec::new();
        solid.write_with_encoder(JpegEncoder::new_with_quality(&mut file, quality)).ok()?;
        (file.len() <= most).then_some(file)
    })
}

/// Largura da tela desfocada. O desenho a estica, o que já é parte do desfoque.
const FROSTED: u32 = 640;
/// Quanto cada ponto se espalha, em pontos da tela pequena.
const SPREAD: f32 = 1.3;

/// Uma foto da tela, pequena e desfocada.
pub fn frosted(rgba: &[u8], (width, height): (u32, u32)) -> Option<Handle> {
    let whole = ImageBuffer::<Rgba<u8>, _>::from_raw(width, height, rgba)?;
    if width == 0 || height == 0 {
        return None;
    }
    let high = u32::try_from(u64::from(height) * u64::from(FROSTED) / u64::from(width)).ok()?;
    let small = imageops::thumbnail(&whole, FROSTED, high.max(1));
    let soft = imageops::fast_blur(&small, SPREAD);
    Some(Handle::from_rgba(soft.width(), soft.height(), soft.into_raw()))
}

/// Um JPEG pequeno, recebido de outra pessoa. Pode ser qualquer coisa.
pub fn open_small(data: &[u8], largest: u32) -> Option<(Handle, (u32, u32))> {
    let mut reader = ImageReader::with_format(Cursor::new(data), ImageFormat::Jpeg);
    let mut limits = limits();
    limits.max_image_width = Some(largest);
    limits.max_image_height = Some(largest);
    reader.limits(limits);
    let picture = reader.decode().ok()?.into_rgba8();
    let size = picture.dimensions();
    Some((Handle::from_rgba(size.0, size.1, picture.into_raw()), size))
}

/// Uma imagem da internet, com o lado maior em `side`, em até `most` bytes.
pub fn reduce(data: &[u8], side: u32, most: usize) -> Option<Vec<u8>> {
    let mut reader = ImageReader::new(Cursor::new(data)).with_guessed_format().ok()?;
    reader.limits(limits());
    let picture = reader.decode().ok()?;
    let picture = if picture.width().max(picture.height()) > side {
        picture.resize(side, side, FilterType::Lanczos3)
    } else {
        picture
    };
    jpeg(&picture.into_rgba8(), most)
}

#[cfg(test)]
mod tests {
    use image::codecs::gif::GifEncoder;
    use image::{Delay, Frame, Rgba};
    use nekoyobu_network::PeerId;

    use super::*;

    #[test]
    fn animated_pictures_move_at_their_pace() {
        let path = std::env::temp_dir().join(format!("turma-{}.gif", std::process::id()));
        // Vermelho por 200 ms e azul por 100 ms. O terceiro pede pressa, e vale 100 ms.
        let frames = [([255, 0, 0, 255], 200), ([0, 0, 255, 255], 100), ([0, 255, 0, 255], 0)];
        let frames = frames.map(|(color, pace)| {
            let picture = RgbaImage::from_pixel(960, 480, Rgba(color));
            Frame::from_parts(picture, 0, 0, Delay::from_numer_denom_ms(pace, 1))
        });
        GifEncoder::new(fs::File::create(&path).unwrap()).encode_frames(frames).unwrap();
        let Some(Picture::Moving(film)) = load(&path) else { panic!("ficou parada") };
        assert_eq!((film.frames.len(), film.size), (3, (480, 240)));
        let at = |time| film.at(Duration::from_millis(time)).id();
        assert_eq!(at(0), at(199));
        assert_ne!(at(199), at(201));
        assert_ne!(at(250), at(350));
        // Depois do fim, recomeça.
        assert_eq!((at(401), at(699)), (at(0), at(299)));
        // Um quadro só é uma imagem comum.
        let one = Frame::new(RgbaImage::from_pixel(20, 10, Rgba([9, 9, 9, 255])));
        GifEncoder::new(fs::File::create(&path).unwrap()).encode_frames([one]).unwrap();
        assert!(matches!(load(&path), Some(Picture::Ready(_, (20, 10)))));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn pasted_pictures_become_files() {
        let folder = std::env::temp_dir().join(format!("turma-colar-{}", std::process::id()));
        // Como o Windows entrega: de baixo para cima, em azul, verde e vermelho, sem transparência.
        let mut dib = Vec::new();
        for word in [40_u32, 2, 2, 1 | (32 << 16), 0, 16, 0, 0, 0, 0] {
            dib.extend(word.to_le_bytes());
        }
        dib.extend([0, 0, 255, 0, 0, 0, 255, 0, 255, 0, 0, 0, 255, 0, 0, 0]);
        let path = keep_pasted(Pasted::Bitmap(dib), &folder).unwrap();
        assert_eq!(path.file_name().unwrap(), "imagem.png");
        let picture = image::open(&path).unwrap().into_rgba8();
        assert_eq!((picture[(0, 0)].0, picture[(1, 1)].0), ([0, 0, 255, 255], [255, 0, 0, 255]));
        let half = Pixels { size: (1, 1), rgba: vec![9, 8, 7, 100] };
        let path = keep_pasted(Pasted::Pixels(half), &folder).unwrap();
        assert_eq!(image::open(path).unwrap().into_rgba8()[(0, 0)].0, [9, 8, 7, 100]);
        assert!(keep_pasted(Pasted::Png(b"nada".to_vec()), &folder).is_none());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn pictures_open_by_content_and_leave_nothing_behind() {
        let id = |number| FileId { owner: Some(PeerId(3)), number };
        let mut album = Album::default();
        assert!(album.place_for(id(1), "mapa.zip", 10).is_none());
        assert!(album.place_for(id(1), "foto.png", LARGEST_FILE + 1).is_none());
        // O nome diz PNG, e o conteúdo é JPEG.
        let place = album.place_for(id(1), "../../Foto.PNG", 1000).unwrap();
        let folder = place.parent().unwrap().parent().unwrap().to_owned();
        assert_eq!(folder.join("3-1"), place.parent().unwrap(), "o nome não escolhe a pasta");
        assert!(place.to_string_lossy().ends_with("Foto.PNG"), "{place:?}");
        let photo = RgbImage::from_pixel(3200, 1000, image::Rgb([200, 30, 30]));
        photo.save_with_format(&place, ImageFormat::Jpeg).unwrap();
        let Some(Picture::Ready(_, size)) = load(&place) else { panic!("não abriu") };
        assert_eq!(size, (1600, 500));
        fs::write(&place, b"nada").unwrap();
        assert!(load(&place).is_none());
        // Uma chamada não recebe sozinha sem fim.
        album.used = MOST - 5;
        assert!(album.place_for(id(2), "foto.png", 10).is_none());
        drop(album);
        assert!(!folder.exists());
    }
}
