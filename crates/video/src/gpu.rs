//! Texturas NV12 e conversão de cor na placa de vídeo.
#![allow(unsafe_code)]

use std::collections::VecDeque;
use std::mem::ManuallyDrop;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use windows::Win32::Foundation::{HMODULE, LUID, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
    D3D11_FEATURE_D3D11_OPTIONS2, D3D11_FEATURE_DATA_D3D11_OPTIONS2, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEX2D_VPIV, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11_VIDEO_COLOR, D3D11_VIDEO_COLOR_0,
    D3D11_VIDEO_COLOR_YCbCrA, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
    D3D11_VIDEO_PROCESSOR_CONTENT_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_STREAM, D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
    D3D11_VPIV_DIMENSION_TEXTURE2D, D3D11_VPOV_DIMENSION_TEXTURE2D, D3D11CreateDevice,
    ID3D11Device, ID3D11DeviceContext, ID3D11DeviceContext4, ID3D11Fence, ID3D11Multithread,
    ID3D11Texture2D, ID3D11VideoContext1, ID3D11VideoDevice, ID3D11VideoProcessor,
    ID3D11VideoProcessorEnumerator,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, DXGI_COLOR_SPACE_TYPE,
    DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709, DXGI_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM,
    DXGI_FORMAT_NV12, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIAdapter, IDXGIDevice, IDXGIFactory4,
};
use windows::core::{Error, Interface, Result};

use crate::encoder::{Picture, fault};
use crate::texture::{SharedTexture, TextureRing};

/// Permite usar o mesmo dispositivo na captura e no codificador.
pub fn share_between_threads(context: &ID3D11DeviceContext) -> Result<()> {
    let multithread: ID3D11Multithread = context.cast()?;
    // SAFETY: só liga a trava interna do Direct3D.
    let _ = unsafe { multithread.SetMultithreadProtected(true) };
    Ok(())
}

/// Texturas que voltam para cá quando o codificador termina com elas.
pub struct Pool {
    returned: Receiver<Picture>,
    returns: Sender<Picture>,
}

impl Pool {
    pub fn new(device: &ID3D11Device, size: (u32, u32), count: usize) -> Result<Self> {
        let (returns, returned) = channel();
        for _ in 0..count {
            let _ = returns.send(Picture::Card(create_nv12(device, size)?));
        }
        Ok(Self { returned, returns })
    }

    /// Imagens na memória, sem usar a placa. Cada uma ganha o tamanho no primeiro uso.
    pub fn in_memory(count: usize) -> Self {
        let (returns, returned) = channel();
        (0..count).for_each(|_| drop(returns.send(Picture::Memory(Vec::new()))));
        Self { returned, returns }
    }

    /// Por onde o codificador devolve as texturas.
    pub fn returns(&self) -> Sender<Picture> {
        self.returns.clone()
    }

    pub fn try_take(&self) -> Option<Picture> {
        self.returned.try_recv().ok()
    }
}

fn create_nv12(device: &ID3D11Device, size: (u32, u32)) -> Result<ID3D11Texture2D> {
    let target = D3D11_BIND_RENDER_TARGET.0.cast_unsigned();
    create_texture(device, size, DXGI_FORMAT_NV12, (D3D11_USAGE_DEFAULT, target, 0))
}

/// Imagem em BGRA, para receber da memória e converter.
pub fn create_picture(device: &ID3D11Device, size: (u32, u32)) -> Result<ID3D11Texture2D> {
    let bind = (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0).cast_unsigned();
    create_texture(device, size, DXGI_FORMAT_B8G8R8A8_UNORM, (D3D11_USAGE_DEFAULT, bind, 0))
}

fn create_texture(
    device: &ID3D11Device,
    size: (u32, u32),
    format: DXGI_FORMAT,
    (usage, bind, access): (D3D11_USAGE, u32, u32),
) -> Result<ID3D11Texture2D> {
    let description = D3D11_TEXTURE2D_DESC {
        Width: size.0,
        Height: size.1,
        MipLevels: 1,
        ArraySize: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: usage,
        BindFlags: bind,
        CPUAccessFlags: access,
        MiscFlags: 0,
    };
    let mut texture = None;
    // SAFETY: a descrição vive durante a chamada e o resultado é conferido.
    unsafe { device.CreateTexture2D(&raw const description, None, Some(&raw mut texture))? };
    texture.ok_or_else(Error::empty)
}

/// Leva a tela de uma placa para outra, passando pela memória, e a converte na segunda.
///
/// Em laptops, a placa integrada comanda a tela e a dedicada codifica melhor. A travessia usa
/// RGB: em NV12, cada fabricante expõe os planos de cor de um jeito na leitura pela memória.
pub struct Bridge {
    source: ID3D11DeviceContext,
    target: ID3D11DeviceContext,
    readable: ID3D11Texture2D,
    arrived: ID3D11Texture2D,
    converter: Converter,
    size: (u32, u32),
}

impl Bridge {
    pub fn new(
        (source_device, source): (&ID3D11Device, &ID3D11DeviceContext),
        (target_device, target): (&ID3D11Device, &ID3D11DeviceContext),
        framing: Framing,
    ) -> Result<Self> {
        let size = framing.input;
        let read = D3D11_CPU_ACCESS_READ.0.cast_unsigned();
        let bind = (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0).cast_unsigned();
        let rgb = DXGI_FORMAT_B8G8R8A8_UNORM;
        Ok(Self {
            source: source.clone(),
            target: target.clone(),
            readable: create_texture(source_device, size, rgb, (D3D11_USAGE_STAGING, 0, read))?,
            arrived: create_texture(target_device, size, rgb, (D3D11_USAGE_DEFAULT, bind, 0))?,
            converter: Converter::to_nv12(target_device, target, framing)?,
            size,
        })
    }

    /// Entrega `screen`, da placa de origem, em `nv12`, da placa de destino.
    pub fn carry(&self, screen: &ID3D11Texture2D, nv12: &ID3D11Texture2D) -> Result<()> {
        let area =
            D3D11_BOX { right: self.size.0, bottom: self.size.1, back: 1, ..Default::default() };
        // SAFETY: a área cabe nas duas texturas de origem. A memória mapeada tem `size.1` linhas
        // de `RowPitch` bytes e só é lida até `Unmap`.
        unsafe {
            let area = Some(&raw const area);
            self.source.CopySubresourceRegion(&self.readable, 0, 0, 0, 0, screen, 0, area);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.source.Map(&self.readable, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped))?;
            self.target.UpdateSubresource(
                &self.arrived,
                0,
                None,
                mapped.pData.cast_const(),
                mapped.RowPitch,
                0,
            );
            self.source.Unmap(&self.readable, 0);
        }
        self.converter.convert(&self.arrived, 0, nv12)
    }
}

/// Leva a tela a outro dispositivo da mesma placa, sem passar pela memória, e a converte lá.
pub struct Link {
    source: ID3D11DeviceContext,
    target: ID3D11Device,
    ring: TextureRing,
    opened: Vec<(u64, ID3D11Texture2D)>,
    /// As últimas entregues. Só voltam a ser escritas quando as seguintes já tiverem sido lidas.
    recent: VecDeque<Arc<SharedTexture>>,
    /// O contexto de destino, e a marca que ele espera antes de ler.
    waits: (ID3D11DeviceContext4, ID3D11Fence),
    converter: Converter,
    size: (u32, u32),
}

impl Link {
    pub fn new(
        (source_device, source): (&ID3D11Device, &ID3D11DeviceContext),
        (target, context): (&ID3D11Device, &ID3D11DeviceContext),
        framing: Framing,
    ) -> Result<Self> {
        let ring = TextureRing::new(source_device, source)?;
        Ok(Self {
            source: source.clone(),
            target: target.clone(),
            waits: (context.cast()?, ring.marks.open_on(target)?),
            ring,
            opened: Vec::new(),
            recent: VecDeque::new(),
            converter: Converter::to_nv12(target, context, framing)?,
            size: framing.input,
        })
    }

    /// Entrega `screen`, da placa de origem, em `nv12`, do dispositivo de destino.
    pub fn carry(&mut self, screen: &ID3D11Texture2D, nv12: &ID3D11Texture2D) -> Result<()> {
        let (right, bottom) = self.size;
        let area = D3D11_BOX { right, bottom, back: 1, ..Default::default() };
        let source = &self.source;
        let written = self.ring.write_later(self.size, |to| {
            let area = Some(&raw const area);
            // SAFETY: a área cabe nas duas texturas.
            unsafe { source.CopySubresourceRegion(to, 0, 0, 0, 0, screen, 0, area) };
            Ok(())
        })?;
        // Sem textura livre, a placa está atrasada, e este quadro se perde.
        let (shared, end) = written.ok_or_else(Error::empty)?;
        // SAFETY: a marca foi aberta no dispositivo deste contexto.
        unsafe { self.waits.0.Wait(&self.waits.1, end.value)? };
        let known = self.opened.iter().position(|(id, _)| *id == shared.id);
        let index = match known {
            Some(index) => index,
            None => {
                self.opened.push((shared.id, shared.open_on(&self.target)?));
                self.opened.len() - 1
            }
        };
        self.converter.convert(&self.opened[index].1, 0, nv12)?;
        self.recent.push_back(shared);
        if self.recent.len() > 2 {
            self.recent.pop_front();
        }
        Ok(())
    }
}

/// Textura que o processador consegue ler.
pub fn create_readable(device: &ID3D11Device, size: (u32, u32)) -> Result<ID3D11Texture2D> {
    let read = D3D11_CPU_ACCESS_READ.0.cast_unsigned();
    create_texture(device, size, DXGI_FORMAT_B8G8R8A8_UNORM, (D3D11_USAGE_STAGING, 0, read))
}

/// Miniatura de uma tela, que o processador consegue ler.
///
/// Reduzir pela fila de vídeo da placa é o que não atrasa a transmissão: um jogo pode lotar a fila
/// 3D, e uma cópia direta da imagem dele fez 60 quadros por segundo virarem 40.
pub struct Miniature {
    context: ID3D11DeviceContext,
    converter: Converter,
    small: ID3D11Texture2D,
    readable: ID3D11Texture2D,
}

impl Miniature {
    const SIZE: (u32, u32) = (96, 54);

    pub fn new(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        input: (u32, u32),
    ) -> Result<Self> {
        let rgb = DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709;
        Ok(Self {
            context: context.clone(),
            converter: Converter::new(device, context, (input, rgb), (Self::SIZE, rgb))?,
            small: create_picture(device, Self::SIZE)?,
            readable: create_readable(device, Self::SIZE)?,
        })
    }

    /// Pede a miniatura, sem esperar.
    pub fn take(&self, screen: &ID3D11Texture2D) -> Result<()> {
        self.converter.convert(screen, 0, &self.small)?;
        // SAFETY: as duas têm o mesmo tamanho e formato.
        unsafe { self.context.CopyResource(&self.readable, &self.small) };
        Ok(())
    }

    /// Se ela é toda preta. Só chamar depois que a placa terminar, para não a segurar.
    pub fn is_black(&self) -> Result<bool> {
        let (width, height) = (Self::SIZE.0 as usize, Self::SIZE.1 as usize);
        // SAFETY: a memória mapeada tem `height` linhas de `RowPitch` bytes e só é lida até
        // `Unmap`.
        unsafe {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&self.readable, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped))?;
            let is_black = (0..height).all(|line| {
                let start = mapped.pData.cast::<u8>().add(line * mapped.RowPitch as usize);
                let row = std::slice::from_raw_parts(start, width * 4);
                row.as_chunks::<4>().0.iter().all(|pixel| pixel[..3].iter().all(|part| *part < 2))
            });
            self.context.Unmap(&self.readable, 0);
            Ok(is_black)
        }
    }
}

/// Identifica a placa de um dispositivo.
pub fn card_of(device: &ID3D11Device) -> Result<i64> {
    // SAFETY: consulta ao próprio dispositivo.
    let luid = unsafe { device.cast::<IDXGIDevice>()?.GetAdapter()?.GetDesc()?.AdapterLuid };
    Ok((i64::from(luid.HighPart) << 32) | i64::from(luid.LowPart))
}

/// Lê quadros NV12 da placa para a memória, em BGRA.
///
/// Passa por RGB pelo mesmo motivo de [`Bridge`].
pub struct Reader {
    context: ID3D11DeviceContext,
    converter: Converter,
    picture: ID3D11Texture2D,
    readable: ID3D11Texture2D,
    height: usize,
}

impl Reader {
    pub fn new(device: &ID3D11Device, size: (u32, u32)) -> Result<Self> {
        fault("converter")?;
        // SAFETY: consulta ao próprio dispositivo.
        let context = unsafe { device.GetImmediateContext()? };
        let read = D3D11_CPU_ACCESS_READ.0.cast_unsigned();
        let bind = (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0).cast_unsigned();
        let rgb = DXGI_FORMAT_B8G8R8A8_UNORM;
        Ok(Self {
            converter: Converter::to_rgb(device, &context, size, size)?,
            picture: create_texture(device, size, rgb, (D3D11_USAGE_DEFAULT, bind, 0))?,
            readable: create_texture(device, size, rgb, (D3D11_USAGE_STAGING, 0, read))?,
            context,
            height: size.1 as usize,
        })
    }

    /// Entrega as linhas e quantos bytes separam uma da outra.
    pub fn read(&self, nv12: &ID3D11Texture2D, use_it: impl FnOnce(&[u8], usize)) -> Result<()> {
        self.converter.convert(nv12, 0, &self.picture)?;
        // SAFETY: a memória mapeada tem `height` linhas de `RowPitch` bytes e só é lida até
        // `Unmap`.
        unsafe {
            self.context.CopyResource(&self.readable, &self.picture);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(&self.readable, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped))?;
            let pitch = mapped.RowPitch as usize;
            let bytes = std::slice::from_raw_parts(mapped.pData.cast::<u8>(), pitch * self.height);
            use_it(bytes, pitch);
            self.context.Unmap(&self.readable, 0);
        }
        Ok(())
    }
}

/// Se a placa divide a memória com o processador, como as integradas.
fn is_integrated(device: &ID3D11Device) -> bool {
    let mut options = D3D11_FEATURE_DATA_D3D11_OPTIONS2::default();
    // SAFETY: a estrutura vive durante a chamada e o tamanho informado é o dela.
    unsafe {
        device.CheckFeatureSupport(
            D3D11_FEATURE_D3D11_OPTIONS2,
            (&raw mut options).cast(),
            size_of_val(&options).try_into().unwrap_or(0),
        )
    }
    .is_ok_and(|()| options.UnifiedMemoryArchitecture.as_bool())
}

/// Placa dedicada, quando quem comanda a tela é uma integrada. Todo o vídeo do programa passa
/// por ela. `None` quando a placa da tela já é a certa.
pub fn dedicated_beside_integrated() -> Option<i64> {
    let (main, _) = create_device(None).ok()?;
    if !is_integrated(&main) {
        return None;
    }
    adapters().ok()?.into_iter().map(|(adapter, _)| adapter).find(|adapter| {
        create_device(Some(*adapter)).is_ok_and(|(device, _)| !is_integrated(&device))
    })
}

/// Retângulo em pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Area {
    pub const fn whole((width, height): (u32, u32)) -> Self {
        Self { x: 0, y: 0, width, height }
    }

    const fn rect(self) -> RECT {
        RECT {
            left: self.x.cast_signed(),
            top: self.y.cast_signed(),
            right: (self.x + self.width).cast_signed(),
            bottom: (self.y + self.height).cast_signed(),
        }
    }

    /// A parte que cabe em uma imagem deste tamanho. Nunca vazia.
    pub fn within(self, (width, height): (u32, u32)) -> Self {
        let (x, y) = (self.x.min(width.saturating_sub(2)), self.y.min(height.saturating_sub(2)));
        let width = self.width.clamp(1, (width - x).max(1));
        Self { x, y, width, height: self.height.clamp(1, (height - y).max(1)) }
    }
}

/// O que recortar da imagem capturada e o tamanho do vídeo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Framing {
    pub input: (u32, u32),
    pub area: Area,
    pub output: (u32, u32),
}

impl Framing {
    /// Onde a imagem fica no vídeo, inteira e sem distorcer.
    pub fn fitted(self) -> Area {
        let (width, height) = (u64::from(self.area.width), u64::from(self.area.height));
        let (out_width, out_height) = (u64::from(self.output.0), u64::from(self.output.1));
        let (fit_width, fit_height) = if width * out_height > height * out_width {
            (out_width, (height * out_width / width).max(2))
        } else {
            ((width * out_height / height).max(2), out_height)
        };
        let narrow = |value: u64| u32::try_from(value).unwrap_or(u32::MAX);
        Area {
            x: narrow((out_width - fit_width) / 2),
            y: narrow((out_height - fit_height) / 2),
            width: narrow(fit_width),
            height: narrow(fit_height),
        }
    }
}

/// Converte cor e formato na placa, em BT.709.
pub struct Converter {
    device: ID3D11VideoDevice,
    context: ID3D11VideoContext1,
    layout: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
}

impl Converter {
    /// Da tela (RGB) para o codificador (NV12), com faixas pretas onde a proporção não bate.
    pub fn to_nv12(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        framing: Framing,
    ) -> Result<Self> {
        fault("converter")?;
        let rgb = DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709;
        let yuv = DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709;
        let converter = Self::new(device, context, (framing.input, rgb), (framing.output, yuv))?;
        let (source, target) = (framing.area.rect(), framing.fitted().rect());
        let black = D3D11_VIDEO_COLOR {
            Anonymous: D3D11_VIDEO_COLOR_0 {
                YCbCr: D3D11_VIDEO_COLOR_YCbCrA {
                    Y: 16.0 / 255.0,
                    Cb: 128.0 / 255.0,
                    Cr: 128.0 / 255.0,
                    A: 1.0,
                },
            },
        };
        // SAFETY: as áreas e a cor vivem durante as chamadas, e as áreas cabem nas texturas.
        unsafe {
            let (context, processor) = (&converter.context, &converter.processor);
            let (source, target) = (Some(&raw const source), Some(&raw const target));
            context.VideoProcessorSetStreamSourceRect(processor, 0, true, source);
            context.VideoProcessorSetStreamDestRect(processor, 0, true, target);
            context.VideoProcessorSetOutputBackgroundColor(processor, true, &raw const black);
        }
        Ok(converter)
    }

    /// Do codificador (NV12) para a janela (RGB), inteira e em outro tamanho.
    pub fn to_smaller_rgb(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        from: (u32, u32),
        to: (u32, u32),
    ) -> Result<Self> {
        let rgb = DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709;
        let yuv = DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709;
        Self::new(device, context, (from, yuv), (to, rgb))
    }

    /// Do decodificador (NV12) para a janela (RGB). `coded` pode ter sobras nas bordas de
    /// `visible`, que são cortadas.
    pub fn to_rgb(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        coded: (u32, u32),
        visible: (u32, u32),
    ) -> Result<Self> {
        let rgb = DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709;
        let yuv = DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709;
        let converter = Self::new(device, context, (coded, yuv), (visible, rgb))?;
        let area = Area { x: 0, y: 0, width: visible.0, height: visible.1 }.rect();
        // SAFETY: a área vive durante a chamada e cabe na textura decodificada.
        unsafe {
            converter.context.VideoProcessorSetStreamSourceRect(
                &converter.processor,
                0,
                true,
                Some(&raw const area),
            );
        }
        Ok(converter)
    }

    fn new(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        (input, input_color): ((u32, u32), DXGI_COLOR_SPACE_TYPE),
        (output, output_color): ((u32, u32), DXGI_COLOR_SPACE_TYPE),
    ) -> Result<Self> {
        let device: ID3D11VideoDevice = device.cast()?;
        let context: ID3D11VideoContext1 = context.cast()?;
        let rate = DXGI_RATIONAL { Numerator: 60, Denominator: 1 };
        let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: input.0,
            InputHeight: input.1,
            OutputFrameRate: rate,
            OutputWidth: output.0,
            OutputHeight: output.1,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        // SAFETY: a descrição vive durante a chamada. Os objetos são do mesmo dispositivo.
        unsafe {
            let layout = device.CreateVideoProcessorEnumerator(&raw const content)?;
            let processor = device.CreateVideoProcessor(&layout, 0)?;
            context.VideoProcessorSetStreamColorSpace1(&processor, 0, input_color);
            context.VideoProcessorSetOutputColorSpace1(&processor, output_color);
            // Sem os “melhoramentos” automáticos da placa.
            context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            Ok(Self { device, context, layout, processor })
        }
    }

    /// `slice` escolhe a imagem quando `source` guarda várias.
    pub fn convert(
        &self,
        source: &ID3D11Texture2D,
        slice: u32,
        target: &ID3D11Texture2D,
    ) -> Result<()> {
        let input = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: slice },
            },
            ..Default::default()
        };
        let output = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
            ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
            ..Default::default()
        };
        // SAFETY: descrições e vistas vivem durante as chamadas. A vista de entrada fica em
        // `ManuallyDrop` na estrutura e é liberada uma vez, no fim.
        unsafe {
            let (mut input_view, mut output_view) = (None, None);
            self.device.CreateVideoProcessorInputView(
                source,
                &self.layout,
                &raw const input,
                Some(&raw mut input_view),
            )?;
            self.device.CreateVideoProcessorOutputView(
                target,
                &self.layout,
                &raw const output,
                Some(&raw mut output_view),
            )?;
            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: ManuallyDrop::new(input_view),
                ..Default::default()
            };
            let result = self.context.VideoProcessorBlt(
                &self.processor,
                output_view.as_ref().ok_or_else(Error::empty)?,
                0,
                std::slice::from_ref(&stream),
            );
            ManuallyDrop::drop(&mut stream.pInputSurface);
            result
        }
    }
}

/// Placas de vídeo do computador, com o nome, sem as simuladas por programa.
pub fn adapters() -> Result<Vec<(i64, String)>> {
    // SAFETY: percorre a lista até o Windows avisar que acabou.
    unsafe {
        let factory: IDXGIFactory4 = CreateDXGIFactory1()?;
        Ok((0..)
            .map_while(|index| factory.EnumAdapters1(index).ok())
            .filter_map(|adapter| adapter.GetDesc1().ok())
            .filter(|adapter| adapter.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0.cast_unsigned() == 0)
            .map(|adapter| {
                let luid = adapter.AdapterLuid;
                let end = adapter.Description.iter().position(|unit| *unit == 0).unwrap_or(128);
                let name = String::from_utf16_lossy(&adapter.Description[..end]);
                ((i64::from(luid.HighPart) << 32) | i64::from(luid.LowPart), name.trim().to_owned())
            })
            .collect())
    }
}

/// Dispositivo de vídeo na placa pedida, ou na principal.
pub fn create_device(adapter: Option<i64>) -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let (mut device, mut context) = (None, None);
    // SAFETY: os resultados são conferidos. Com uma placa escolhida, o tipo deve ser desconhecido.
    unsafe {
        let adapter = match adapter {
            Some(luid) => {
                let factory: IDXGIFactory4 = CreateDXGIFactory1()?;
                let luid =
                    LUID { LowPart: (luid & 0xFFFF_FFFF) as u32, HighPart: (luid >> 32) as i32 };
                Some(factory.EnumAdapterByLuid::<IDXGIAdapter>(luid)?)
            }
            None => None,
        };
        let kind =
            if adapter.is_some() { D3D_DRIVER_TYPE_UNKNOWN } else { D3D_DRIVER_TYPE_HARDWARE };
        D3D11CreateDevice(
            adapter.as_ref(),
            kind,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&raw mut device),
            None,
            Some(&raw mut context),
        )?;
    }
    let context = context.ok_or_else(Error::empty)?;
    share_between_threads(&context)?;
    Ok((device.ok_or_else(Error::empty)?, context))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lê azul, verde e vermelho de uma textura pintada de uma cor só.
    fn color(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        rgb: &ID3D11Texture2D,
    ) -> [u8; 3] {
        let read = D3D11_CPU_ACCESS_READ.0.cast_unsigned();
        let format = DXGI_FORMAT_B8G8R8A8_UNORM;
        let copy =
            create_texture(device, (64, 64), format, (D3D11_USAGE_STAGING, 0, read)).unwrap();
        // SAFETY: lê o primeiro ponto de uma textura mapeada, antes de `Unmap`.
        unsafe {
            context.CopyResource(&copy, rgb);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped)).unwrap();
            let value = mapped.pData.cast::<[u8; 3]>().read();
            context.Unmap(&copy, 0);
            value
        }
    }

    #[test]
    fn image_fits_without_distortion() {
        let framing = |area: (u32, u32), output| Framing {
            input: (5000, 5000),
            area: Area::whole(area),
            output,
        };
        let fitted = |area, output| {
            let fit = framing(area, output).fitted();
            (fit.x, fit.y, fit.width, fit.height)
        };
        assert_eq!(fitted((2560, 1440), (1920, 1080)), (0, 0, 1920, 1080));
        assert_eq!(fitted((1000, 1000), (1920, 1080)), (420, 0, 1080, 1080));
        assert_eq!(fitted((3440, 1440), (1920, 1080)), (0, 138, 1920, 803));
        assert_eq!(fitted((4000, 1), (1920, 1080)).3, 2);
        let area = Area { x: 1900, y: 5000, width: 500, height: 500 };
        assert_eq!(area.within((1920, 1080)), Area { x: 1900, y: 1078, width: 20, height: 2 });
    }

    #[test]
    #[ignore = "precisa de placa de vídeo"]
    fn image_crosses_between_devices_intact() {
        let size = (64, 64);
        let (source, target) = (create_device(None).unwrap(), create_device(None).unwrap());
        let bind = (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0).cast_unsigned();
        let rgb = DXGI_FORMAT_B8G8R8A8_UNORM;
        let usage = (D3D11_USAGE_DEFAULT, bind, 0);
        let screen = create_texture(&source.0, size, rgb, usage).unwrap();
        let bright = [200_u8, 60, 20, 255];
        let pixels = bright.repeat(64 * 64);
        // SAFETY: `pixels` tem todas as linhas da textura.
        unsafe {
            source.1.UpdateSubresource(&screen, 0, None, pixels.as_ptr().cast(), 64 * 4, 0);
        }
        let nv12 = create_nv12(&target.0, size).unwrap();
        let framing = Framing { input: size, area: Area::whole(size), output: size };
        let bridge = Bridge::new((&source.0, &source.1), (&target.0, &target.1), framing).unwrap();
        bridge.carry(&screen, &nv12).unwrap();
        let back = create_texture(&target.0, size, rgb, usage).unwrap();
        let converter = Converter::to_rgb(&target.0, &target.1, size, size).unwrap();
        converter.convert(&nv12, 0, &back).unwrap();
        let seen = color(&target.0, &target.1, &back);
        assert!(seen.iter().zip(bright).all(|(a, b)| a.abs_diff(b) <= 4), "{seen:?}");
    }
}
