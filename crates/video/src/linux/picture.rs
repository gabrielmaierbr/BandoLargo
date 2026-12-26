//! Imagens na memória: recorte, redução, cores, e a entrega à placa da janela.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use yuv::{
    BufferStoreMut, YuvConversionMode, YuvPlanarImage, YuvPlanarImageMut, YuvRange,
    YuvStandardMatrix,
};

use crate::{Preview, Region, Result};

/// Ordem das cores em quatro bytes. O quarto não importa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    Bgrx,
    /// O Mac entrega sempre a outra.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    Rgbx,
}

/// Imagem de quatro bytes por ponto, ainda na memória de quem a entregou.
#[derive(Clone, Copy)]
pub struct Raw<'a> {
    pub data: &'a [u8],
    /// Bytes entre o começo de duas linhas.
    pub pitch: usize,
    pub size: (u32, u32),
    pub order: Order,
}

/// Imagem em YUV 4:2:0, como o codificador quer.
pub struct Planar(pub YuvPlanarImageMut<'static, u8>);

impl Planar {
    pub fn new((width, height): (u32, u32)) -> Self {
        Self(YuvPlanarImageMut::alloc(width, height, yuv::YuvChromaSubsampling::Yuv420))
    }

    pub fn size(&self) -> (u32, u32) {
        (self.0.width, self.0.height)
    }

    /// Como as placas pedem: a luz inteira e depois as duas cores alternadas, sem espaço entre as
    /// linhas.
    pub fn nv12(&self, into: &mut Vec<u8>) {
        let (width, height) = (self.0.width as usize, self.0.height as usize);
        into.clear();
        into.reserve(width * height * 3 / 2);
        for line in slice(&self.0.y_plane).chunks(self.0.y_stride as usize).take(height) {
            into.extend_from_slice(&line[..width]);
        }
        let blue = slice(&self.0.u_plane).chunks(self.0.u_stride as usize);
        let red = slice(&self.0.v_plane).chunks(self.0.v_stride as usize);
        for (blue, red) in blue.zip(red).take(height / 2) {
            let pairs = blue[..width / 2].iter().zip(&red[..width / 2]);
            into.extend(pairs.flat_map(|(blue, red)| [*blue, *red]));
        }
    }

    /// O contrário de [`Self::nv12`].
    #[cfg(test)]
    pub fn fill(&mut self, nv12: &[u8]) {
        let (width, height) = (self.0.width as usize, self.0.height as usize);
        let strides = [self.0.y_stride, self.0.u_stride, self.0.v_stride].map(|it| it as usize);
        let (light, color) = nv12.split_at(width * height);
        let light = light.chunks(width);
        for (to, from) in self.0.y_plane.borrow_mut().chunks_mut(strides[0]).zip(light) {
            to[..width].copy_from_slice(from);
        }
        for (part, plane, stride) in
            [(0, &mut self.0.u_plane, strides[1]), (1, &mut self.0.v_plane, strides[2])]
        {
            for (to, from) in plane.borrow_mut().chunks_mut(stride).zip(color.chunks(width)) {
                for (to, from) in to.iter_mut().zip(from.chunks(2)) {
                    *to = from[part];
                }
            }
        }
    }
}

fn slice<'a>(plane: &'a BufferStoreMut<'static, u8>) -> &'a [u8] {
    plane.borrow()
}

impl openh264::formats::YUVSource for Planar {
    fn dimensions(&self) -> (usize, usize) {
        (self.0.width as usize, self.0.height as usize)
    }

    fn strides(&self) -> (usize, usize, usize) {
        (self.0.y_stride as usize, self.0.u_stride as usize, self.0.v_stride as usize)
    }

    fn y(&self) -> &[u8] {
        slice(&self.0.y_plane)
    }

    fn u(&self) -> &[u8] {
        slice(&self.0.u_plane)
    }

    fn v(&self) -> &[u8] {
        slice(&self.0.v_plane)
    }
}

/// Parte da imagem escolhida, em pontos, sempre dentro dela e nunca vazia.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn area(region: Option<Region>, (width, height): (u32, u32)) -> (u32, u32, u32, u32) {
    let Some(region) = region else { return (0, 0, width, height) };
    let at = |fraction: f32, whole: u32| (fraction.clamp(0.0, 1.0) * whole as f32).round() as u32;
    let (x, y) = (at(region.x, width).min(width - 1), at(region.y, height).min(height - 1));
    let clip = |size: u32, start: u32, whole: u32| size.clamp(1, whole - start);
    (x, y, clip(at(region.width, width), x, width), clip(at(region.height, height), y, height))
}

impl Raw<'_> {
    fn row(&self, line: u32) -> &[u8] {
        let start = line as usize * self.pitch;
        &self.data[start..start + self.size.0 as usize * 4]
    }

    /// Confere que as linhas cabem nos dados. Quem captura pode mudar de tamanho no meio.
    pub fn is_whole(&self) -> bool {
        let (width, height) = (self.size.0 as usize, self.size.1 as usize);
        width > 0
            && height > 0
            && self.pitch >= width * 4
            && self.data.len() >= (height - 1) * self.pitch + width * 4
    }

    pub fn crop(self, (x, y, width, height): (u32, u32, u32, u32)) -> Self {
        let start = y as usize * self.pitch + x as usize * 4;
        Self { data: &self.data[start..], size: (width, height), ..self }
    }

    pub fn to_preview(self, limit: (u32, u32)) -> Preview {
        let size = fitted(self.size, limit);
        let mut scaler = Scaler::default();
        let small = scaler.scale(self, size).unwrap_or(self);
        let mut pixels = Vec::with_capacity(size.0 as usize * size.1 as usize * 4);
        for line in 0..small.size.1 {
            for pixel in small.row(line).as_chunks::<4>().0 {
                let [a, b, c, _] = *pixel;
                pixels.extend(match small.order {
                    Order::Bgrx => [c, b, a, 255],
                    Order::Rgbx => [a, b, c, 255],
                });
            }
        }
        Preview { size: small.size, pixels }
    }
}

/// O maior tamanho com a mesma forma que cabe em `limit`, sem aumentar.
fn fitted((width, height): (u32, u32), limit: (u32, u32)) -> (u32, u32) {
    if width <= limit.0 && height <= limit.1 {
        return (width, height);
    }
    let by_width = u64::from(limit.0) * u64::from(height) <= u64::from(limit.1) * u64::from(width);
    let part = |a: u32, b: u32, c: u32| {
        u32::try_from(u64::from(a) * u64::from(b) / u64::from(c)).unwrap_or(1).max(1)
    };
    if by_width {
        (limit.0, part(height, limit.0, width))
    } else {
        (part(width, limit.1, height), limit.1)
    }
}

/// Reduz e converte, reaproveitando a memória entre quadros.
#[derive(Default)]
pub struct Scaler {
    resizer: Resizer,
    tight: Vec<u8>,
    small: Vec<u8>,
}

impl Scaler {
    fn scale<'a>(&'a mut self, raw: Raw<'a>, size: (u32, u32)) -> Result<Raw<'a>> {
        if raw.size == size {
            return Ok(raw);
        }
        let (width, height) = raw.size;
        // A biblioteca quer as linhas coladas.
        let data = if raw.pitch == width as usize * 4 {
            &raw.data[..width as usize * height as usize * 4]
        } else {
            self.tight.clear();
            (0..height).for_each(|line| self.tight.extend_from_slice(raw.row(line)));
            &self.tight
        };
        self.small.resize(size.0 as usize * size.1 as usize * 4, 0);
        let source = ImageRef::new(width, height, data, PixelType::U8x4)?;
        let mut target = Image::from_slice_u8(size.0, size.1, &mut self.small, PixelType::U8x4)?;
        let options = ResizeOptions::new()
            .resize_alg(ResizeAlg::Convolution(FilterType::Bilinear))
            .use_alpha(false);
        self.resizer.resize(&source, &mut target, &options)?;
        Ok(Raw { data: &self.small, pitch: size.0 as usize * 4, size, order: raw.order })
    }

    /// Recorta, reduz para `size` e copia para `target`, em RGBA.
    pub fn copy(
        &mut self,
        raw: Raw<'_>,
        region: Option<Region>,
        size: (u32, u32),
        target: &mut [u8],
    ) -> Result<()> {
        let small = self.scale(raw.crop(area(region, raw.size)), size)?;
        let width = size.0 as usize * 4;
        for (line, target) in (0..size.1).zip(target.chunks_exact_mut(width)) {
            let from = small.row(line).as_chunks::<4>().0;
            for (to, from) in target.as_chunks_mut::<4>().0.iter_mut().zip(from) {
                let [a, b, c, _] = *from;
                *to = match small.order {
                    Order::Bgrx => [c, b, a, 255],
                    Order::Rgbx => [a, b, c, 255],
                };
            }
        }
        Ok(())
    }

    /// Recorta, reduz para o tamanho de `target` e converte para BT.709, na faixa de vídeo.
    pub fn convert(
        &mut self,
        raw: Raw<'_>,
        region: Option<Region>,
        target: &mut Planar,
    ) -> Result<()> {
        let raw = raw.crop(area(region, raw.size));
        let raw = self.scale(raw, target.size())?;
        let pitch = u32::try_from(raw.pitch)?;
        let convert = match raw.order {
            Order::Bgrx => yuv::bgra_to_yuv420,
            Order::Rgbx => yuv::rgba_to_yuv420,
        };
        convert(
            &mut target.0,
            raw.data,
            pitch,
            YuvRange::Limited,
            YuvStandardMatrix::Bt709,
            YuvConversionMode::Balanced,
        )?;
        Ok(())
    }
}

/// Imagem pronta para a janela, em RGBA.
#[derive(Debug)]
pub struct SharedTexture {
    /// O mesmo para todas as imagens de uma tela: a janela reaproveita a textura.
    pub id: u64,
    pixels: Vec<u8>,
}

impl SharedTexture {
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }
}

/// Imagens de uma tela, reaproveitadas quando a janela termina com elas.
pub struct Ring {
    id: u64,
    slots: Vec<Arc<SharedTexture>>,
}

/// Uma na tela, uma publicada, uma sendo escrita e uma de folga.
const RING_SIZE: usize = 4;

impl Ring {
    pub fn new() -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        Self { id: NEXT_ID.fetch_add(1, Ordering::Relaxed), slots: Vec::new() }
    }

    /// Entrega uma imagem livre para `draw` preencher. `None` se a janela ainda usa todas.
    pub fn write(
        &mut self,
        (width, height): (u32, u32),
        draw: impl FnOnce(&mut [u8]) -> Result<()>,
    ) -> Result<Option<Arc<SharedTexture>>> {
        let free = self.slots.iter_mut().position(|slot| Arc::get_mut(slot).is_some());
        let index = match free {
            Some(index) => index,
            None if self.slots.len() < RING_SIZE => {
                self.slots.push(Arc::new(SharedTexture { id: self.id, pixels: Vec::new() }));
                self.slots.len() - 1
            }
            None => return Ok(None),
        };
        if let Some(slot) = Arc::get_mut(&mut self.slots[index]) {
            slot.pixels.resize(width as usize * height as usize * 4, 255);
            draw(&mut slot.pixels)?;
        }
        Ok(Some(self.slots[index].clone()))
    }
}

/// De YUV 4:2:0 em BT.709 para RGBA.
pub fn to_rgba(planes: &YuvPlanarImage<'_, u8>, target: &mut [u8]) -> Result<()> {
    let (range, matrix) = (YuvRange::Limited, YuvStandardMatrix::Bt709);
    Ok(yuv::yuv420_to_rgba(planes, target, planes.width * 4, range, matrix)?)
}

/// Cria a textura na placa da janela e manda a imagem para ela.
pub fn import(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    shared: &SharedTexture,
    size: wgpu::Extent3d,
) -> Option<wgpu::Texture> {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("tela: imagem recebida"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    refresh(queue, &texture, shared);
    Some(texture)
}

/// Manda uma imagem nova para uma textura já criada.
pub fn refresh(queue: &wgpu::Queue, texture: &wgpu::Texture, shared: &SharedTexture) {
    let size = texture.size();
    let layout = wgpu::TexelCopyBufferLayout {
        offset: 0,
        bytes_per_row: Some(size.width * 4),
        rows_per_image: None,
    };
    if shared.pixels.len() == size.width as usize * size.height as usize * 4 {
        queue.write_texture(texture.as_image_copy(), &shared.pixels, layout, size);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(data: &[u8], width: u32, height: u32, pitch: usize) -> Raw<'_> {
        Raw { data, pitch, size: (width, height), order: Order::Bgrx }
    }

    #[test]
    fn colors_survive_the_way_there_and_back() {
        for [r, g, b] in [[255_u8, 255, 255], [0, 0, 0], [255, 0, 0], [0, 255, 0], [0, 0, 255]] {
            // Sobra no fim de cada linha, como o sistema entrega.
            let line: Vec<u8> = [b, g, r, 9].repeat(64).into_iter().chain([7; 32]).collect();
            let image = line.repeat(64);
            let mut planar = Planar::new((32, 32));
            let source = raw(&image, 64, 64, 64 * 4 + 32);
            assert!(source.is_whole());
            Scaler::default().convert(source, None, &mut planar).unwrap();
            let mut back = vec![0; 32 * 32 * 4];
            to_rgba(&planar.0.to_fixed(), &mut back).unwrap();
            for (got, wanted) in back[..3].iter().zip([r, g, b]) {
                assert!(got.abs_diff(wanted) <= 3, "{:?} no lugar de {:?}", &back[..3], [r, g, b]);
            }
        }
    }

    #[test]
    fn regions_and_sizes_never_leave_the_image() {
        let size = (100, 50);
        assert_eq!(area(None, size), (0, 0, 100, 50));
        let region = |x, y, width, height| Some(Region { x, y, width, height });
        assert_eq!(area(region(0.5, 0.5, 0.25, 0.5), size), (50, 25, 25, 25));
        assert_eq!(area(region(0.9, 1.0, 1.0, 1.0), size), (90, 49, 10, 1));
        assert_eq!(area(region(2.0, -1.0, 0.0, 9.0), size), (99, 0, 1, 50));
        assert_eq!(fitted((1920, 1080), (480, 270)), (480, 270));
        assert_eq!(fitted((1000, 2000), (480, 270)), (135, 270));
        assert_eq!(fitted((100, 50), (480, 270)), (100, 50));
        assert!(!raw(&[0; 100], 10, 10, 40).is_whole());
    }

    #[test]
    fn preview_keeps_the_colors_in_order() {
        let image = [10, 20, 30, 0].repeat(8 * 8);
        let preview = raw(&image, 8, 8, 32).to_preview((4, 4));
        assert_eq!((preview.size, &preview.pixels[..4]), ((4, 4), &[30, 20, 10, 255][..]));
    }

    #[test]
    fn window_gets_a_free_image_or_none() {
        let mut ring = Ring::new();
        let mut held = Vec::new();
        for _ in 0..RING_SIZE {
            held.push(ring.write((2, 2), |_| Ok(())).unwrap().unwrap());
        }
        assert!(ring.write((2, 2), |_| Ok(())).unwrap().is_none());
        held.pop();
        assert!(ring.write((4, 4), |_| Ok(())).unwrap().is_some());
    }
}
