//! Imagens do chat: chegam sozinhas, aparecem na conversa e somem ao sair da sala.

use std::fs;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use bandolargo_network::FileId;
use iced::widget::image::Handle;
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageReader, Limits};

/// Maior que isto, é preciso aceitar, como qualquer arquivo.
const LARGEST_FILE: u64 = 10 * 1024 * 1024;
/// Quanto pode chegar sozinho em uma chamada.
const MOST: u64 = 300 * 1024 * 1024;
/// Lado maior do que se guarda para mostrar. Salvar usa o arquivo original.
const SIDE: u32 = 1600;
/// Uma imagem pequena no disco pode pedir uma memória enorme ao abrir.
const LARGEST_SIDE: u32 = 12_000;
const MEMORY: u64 = 256 * 1024 * 1024;
/// Restos de um programa que não fechou direito.
const FORGOTTEN: Duration = Duration::from_secs(24 * 3600);

#[derive(Debug, Clone)]
pub enum Picture {
    /// Ainda chegando, ou sendo aberta.
    Waiting,
    Ready(Handle, (u32, u32)),
}

pub fn is_picture(name: &str) -> bool {
    let kind = name.rsplit_once('.').map(|(_, kind)| kind.to_lowercase());
    kind.is_some_and(|kind| ["png", "jpg", "jpeg", "webp", "gif"].contains(&kind.as_str()))
}

/// Onde ficam as que chegaram nesta chamada. Descartar apaga todas.
#[derive(Debug, Default)]
pub struct Album {
    folder: Option<PathBuf>,
    used: u64,
}

impl Album {
    fn root() -> PathBuf {
        std::env::temp_dir().join("BandoLargo")
    }

    /// Onde guardar esta, se ela puder chegar sozinha.
    pub fn place_for(&mut self, id: FileId, name: &str, size: u64) -> Option<PathBuf> {
        if !is_picture(name) || size > LARGEST_FILE || self.used + size > MOST {
            return None;
        }
        if self.folder.is_none() {
            clean_up(&Self::root());
            let folder = Self::root().join(format!("{}-{}", std::process::id(), id.number));
            fs::create_dir_all(&folder).ok()?;
            self.folder = Some(folder);
        }
        self.used += size;
        let owner = id.owner.map_or(0, |owner| owner.0);
        let kind = name.rsplit_once('.').map_or("", |(_, kind)| kind);
        Some(self.folder.as_ref()?.join(format!("{owner}-{}.{kind}", id.number)))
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
    for folder in folders.flatten() {
        let changed = folder.metadata().and_then(|it| it.modified()).ok();
        let age = changed.and_then(|at| SystemTime::now().duration_since(at).ok());
        if age.is_some_and(|age| age > FORGOTTEN) {
            let _ = fs::remove_dir_all(folder.path());
        }
    }
}

/// Abre e reduz. Pode levar um instante: chame fora da thread da janela.
pub fn load(path: &Path) -> Option<Picture> {
    let mut reader = ImageReader::new(BufReader::new(fs::File::open(path).ok()?));
    let mut limits = Limits::default();
    limits.max_image_width = Some(LARGEST_SIDE);
    limits.max_image_height = Some(LARGEST_SIDE);
    limits.max_alloc = Some(MEMORY);
    reader.limits(limits);
    // Vale o conteúdo, e não o que o nome diz.
    let mut decoder = reader.with_guessed_format().ok()?.into_decoder().ok()?;
    let orientation = decoder.orientation().ok();
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    if picture.width().max(picture.height()) > SIDE {
        picture = picture.resize(SIDE, SIDE, FilterType::Triangle);
    }
    // Fotos de celular dizem para que lado ficam.
    if let Some(orientation) = orientation {
        picture.apply_orientation(orientation);
    }
    let pixels = picture.into_rgba8();
    let size = pixels.dimensions();
    Some(Picture::Ready(Handle::from_rgba(size.0, size.1, pixels.into_raw()), size))
}

#[cfg(test)]
mod tests {
    use bandolargo_network::PeerId;
    use image::{ImageFormat, RgbImage};

    use super::*;

    #[test]
    fn pictures_open_by_content_and_leave_nothing_behind() {
        let id = |number| FileId { owner: Some(PeerId(3)), number };
        let mut album = Album::default();
        assert!(album.place_for(id(1), "mapa.zip", 10).is_none());
        assert!(album.place_for(id(1), "foto.png", LARGEST_FILE + 1).is_none());
        // O nome diz PNG, e o conteúdo é JPEG.
        let place = album.place_for(id(1), "../../Foto.PNG", 1000).unwrap();
        assert_eq!(place.file_name().unwrap(), "3-1.PNG");
        let photo = RgbImage::from_pixel(3200, 1000, image::Rgb([200, 30, 30]));
        photo.save_with_format(&place, ImageFormat::Jpeg).unwrap();
        let Some(Picture::Ready(_, size)) = load(&place) else { panic!("não abriu") };
        assert_eq!(size, (1600, 500));
        fs::write(&place, b"nada").unwrap();
        assert!(load(&place).is_none());
        // Uma chamada não recebe sozinha sem fim.
        album.used = MOST - 5;
        assert!(album.place_for(id(2), "foto.png", 10).is_none());
        let folder = place.parent().unwrap().to_owned();
        drop(album);
        assert!(!folder.exists());
    }
}
