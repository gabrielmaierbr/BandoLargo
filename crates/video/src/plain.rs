//! O caminho que não pede nada da placa de vídeo além de uma cópia da tela.
//!
//! Placas integradas antigas aceitam abrir o codificador, ou a conversão de cor, e falham depois.
#![allow(unsafe_code)]

use fast_image_resize::images::{Image, ImageRef};
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, ID3D11DeviceContext, ID3D11Texture2D,
};

use crate::Result;
use crate::capture::Device;
use crate::gpu::{Area, Framing, create_readable};
use crate::software::to_nv12;

/// Recorta, encaixa e converte imagens na memória.
pub struct Fitter {
    framing: Framing,
    /// Onde a imagem fica, em pontos pares, como a cor do vídeo exige.
    place: Area,
    resizer: Resizer,
    tight: Vec<u8>,
    small: Vec<u8>,
    /// O quadro inteiro, com as faixas pretas.
    canvas: Vec<u8>,
}

impl Fitter {
    pub fn new(framing: Framing) -> Self {
        let fit = framing.fitted();
        let place = Area {
            x: fit.x & !1,
            y: fit.y & !1,
            width: (fit.width & !1).max(2),
            height: (fit.height & !1).max(2),
        };
        let (width, height) = framing.output;
        let canvas = [0, 0, 0, 255].repeat(width as usize * height as usize);
        let (tight, small) = (Vec::new(), Vec::new());
        Self { framing, place, resizer: Resizer::new(), tight, small, canvas }
    }

    /// `bgra` é a imagem inteira, com `pitch` bytes entre o começo de duas linhas.
    pub fn convert(&mut self, bgra: &[u8], pitch: usize, nv12: &mut Vec<u8>) -> Result<()> {
        let (area, place, output) = (self.framing.area, self.place, self.framing.output);
        let line = area.width as usize * 4;
        self.tight.clear();
        for row in area.y as usize..(area.y + area.height) as usize {
            let start = row * pitch + area.x as usize * 4;
            let part = bgra.get(start..start + line).ok_or("a imagem veio incompleta")?;
            self.tight.extend_from_slice(part);
        }
        let small = if (area.width, area.height) == (place.width, place.height) {
            &self.tight
        } else {
            let kind = PixelType::U8x4;
            self.small.resize(place.width as usize * place.height as usize * 4, 0);
            let source = ImageRef::new(area.width, area.height, &self.tight, kind)?;
            let mut target =
                Image::from_slice_u8(place.width, place.height, &mut self.small, kind)?;
            let options = ResizeOptions::new()
                .resize_alg(ResizeAlg::Convolution(FilterType::Bilinear))
                .use_alpha(false);
            self.resizer.resize(&source, &mut target, &options)?;
            &self.small
        };
        let (width, wide) = (place.width as usize * 4, output.0 as usize * 4);
        for (index, row) in small.chunks_exact(width).enumerate() {
            let start = (place.y as usize + index) * wide + place.x as usize * 4;
            self.canvas[start..start + width].copy_from_slice(row);
        }
        to_nv12(&self.canvas, wide, output, nv12);
        Ok(())
    }
}

/// Traz a tela da placa para a memória e a prepara para o codificador.
pub struct Plain {
    context: ID3D11DeviceContext,
    readable: ID3D11Texture2D,
    size: (u32, u32),
    fitter: Fitter,
}

impl Plain {
    pub fn new((device, context): &Device, framing: Framing) -> Result<Self> {
        let size = framing.input;
        let readable = create_readable(device, size)?;
        Ok(Self { context: context.clone(), readable, size, fitter: Fitter::new(framing) })
    }

    pub fn carry(&mut self, screen: &ID3D11Texture2D, nv12: &mut Vec<u8>) -> Result<()> {
        let (right, bottom) = self.size;
        let area = D3D11_BOX { right, bottom, back: 1, ..Default::default() };
        // SAFETY: a área cabe nas duas texturas. A memória mapeada tem `bottom` linhas de
        // `RowPitch` bytes e só é lida até `Unmap`.
        unsafe {
            let area = Some(&raw const area);
            self.context.CopySubresourceRegion(&self.readable, 0, 0, 0, 0, screen, 0, area);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&self.readable, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped))?;
            let pitch = mapped.RowPitch as usize;
            let bytes = std::slice::from_raw_parts(mapped.pData.cast(), pitch * bottom as usize);
            let done = self.fitter.convert(bytes, pitch, nv12);
            self.context.Unmap(&self.readable, 0);
            done
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Metade esquerda vermelha e direita azul, com sobra no fim de cada linha.
    #[test]
    fn picture_is_cropped_and_centered_with_its_colors() {
        let (red, blue) = ([0_u8, 0, 255, 0], [255_u8, 0, 0, 0]);
        let line: Vec<u8> =
            [red.repeat(100), blue.repeat(100), vec![7; 32]].into_iter().flatten().collect();
        let image = line.repeat(100);
        let framing = |area, output| Framing { input: (200, 100), area, output };
        let luma = |nv12: &[u8], x: usize, y: usize| nv12[y * 64 + x];
        let mut nv12 = Vec::new();
        let whole = framing(Area::whole((200, 100)), (64, 64));
        Fitter::new(whole).convert(&image, line.len(), &mut nv12).unwrap();
        assert_eq!(nv12.len(), 64 * 64 * 3 / 2);
        // Preto em cima e embaixo, vermelho à esquerda e azul à direita.
        assert_eq!((luma(&nv12, 32, 2), luma(&nv12, 32, 61)), (16, 16));
        let near = |got: u8, wanted: u8| got.abs_diff(wanted) <= 2;
        assert!(near(luma(&nv12, 8, 32), 63) && near(luma(&nv12, 56, 32), 32));
        let right = framing(Area { x: 120, y: 0, width: 80, height: 80 }, (64, 64));
        Fitter::new(right).convert(&image, line.len(), &mut nv12).unwrap();
        assert!(near(luma(&nv12, 1, 1), 32) && near(luma(&nv12, 62, 62), 32));
        assert!(Fitter::new(right).convert(&image[..500], line.len(), &mut nv12).is_err());
    }
}
