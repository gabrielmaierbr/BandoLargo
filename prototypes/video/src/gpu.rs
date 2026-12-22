//! Texturas NV12 e conversão de cor na placa de vídeo.
#![allow(unsafe_code)]

use std::mem::ManuallyDrop;
use std::sync::mpsc::{Receiver, Sender, channel};

use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT,
    D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, D3D11_VIDEO_PROCESSOR_CONTENT_DESC,
    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC,
    D3D11_VIDEO_PROCESSOR_STREAM, D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
    D3D11_VPIV_DIMENSION_TEXTURE2D, D3D11_VPOV_DIMENSION_TEXTURE2D, ID3D11Device,
    ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D, ID3D11VideoContext1,
    ID3D11VideoDevice, ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
    DXGI_FORMAT_NV12, DXGI_RATIONAL, DXGI_SAMPLE_DESC,
};
use windows::core::{Error, Interface, Result};

/// Permite usar o mesmo dispositivo na captura e no codificador.
pub fn share_between_threads(context: &ID3D11DeviceContext) -> Result<()> {
    let multithread: ID3D11Multithread = context.cast()?;
    // SAFETY: só liga a trava interna do Direct3D.
    let _ = unsafe { multithread.SetMultithreadProtected(true) };
    Ok(())
}

/// Texturas que voltam para cá quando o codificador termina com elas.
pub struct Pool {
    returned: Receiver<ID3D11Texture2D>,
    returns: Sender<ID3D11Texture2D>,
}

impl Pool {
    pub fn new(device: &ID3D11Device, size: (u32, u32), count: usize) -> Result<Self> {
        let (returns, returned) = channel();
        for _ in 0..count {
            let _ = returns.send(create_nv12(device, size)?);
        }
        Ok(Self { returned, returns })
    }

    /// Por onde o codificador devolve as texturas.
    pub fn returns(&self) -> Sender<ID3D11Texture2D> {
        self.returns.clone()
    }

    pub fn try_take(&self) -> Option<ID3D11Texture2D> {
        self.returned.try_recv().ok()
    }

    pub fn take(&self, timeout: std::time::Duration) -> Option<ID3D11Texture2D> {
        self.returned.recv_timeout(timeout).ok()
    }
}

fn create_nv12(device: &ID3D11Device, size: (u32, u32)) -> Result<ID3D11Texture2D> {
    let description = D3D11_TEXTURE2D_DESC {
        Width: size.0,
        Height: size.1,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_NV12,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_RENDER_TARGET.0.cast_unsigned(),
        CPUAccessFlags: 0,
        MiscFlags: 0,
    };
    let mut texture = None;
    // SAFETY: a descrição vive durante a chamada e o resultado é conferido.
    unsafe { device.CreateTexture2D(&raw const description, None, Some(&raw mut texture))? };
    texture.ok_or_else(Error::empty)
}

/// Copia um quadro NV12 da memória. `data` precisa ter largura × altura × 1,5 bytes.
pub fn upload(
    context: &ID3D11DeviceContext,
    texture: &ID3D11Texture2D,
    size: (u32, u32),
    data: &[u8],
) {
    assert_eq!(data.len(), nv12_len(size));
    // SAFETY: `data` tem todas as linhas dos dois planos, com `size.0` bytes cada.
    unsafe { context.UpdateSubresource(texture, 0, None, data.as_ptr().cast(), size.0, 0) };
}

pub const fn nv12_len(size: (u32, u32)) -> usize {
    size.0 as usize * size.1 as usize * 3 / 2
}

/// Converte a tela (RGB) para o formato do codificador (NV12, BT.709).
pub struct Converter {
    device: ID3D11VideoDevice,
    context: ID3D11VideoContext1,
    layout: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
}

impl Converter {
    pub fn new(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        size: (u32, u32),
    ) -> Result<Self> {
        let device: ID3D11VideoDevice = device.cast()?;
        let context: ID3D11VideoContext1 = context.cast()?;
        let rate = DXGI_RATIONAL { Numerator: 60, Denominator: 1 };
        let content = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: size.0,
            InputHeight: size.1,
            OutputFrameRate: rate,
            OutputWidth: size.0,
            OutputHeight: size.1,
            Usage: D3D11_VIDEO_USAGE_PLAYBACK_NORMAL,
        };
        // SAFETY: a descrição vive durante a chamada. Os objetos são do mesmo dispositivo.
        unsafe {
            let layout = device.CreateVideoProcessorEnumerator(&raw const content)?;
            let processor = device.CreateVideoProcessor(&layout, 0)?;
            context.VideoProcessorSetStreamColorSpace1(
                &processor,
                0,
                DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
            );
            context.VideoProcessorSetOutputColorSpace1(
                &processor,
                DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
            );
            // Sem os “melhoramentos” automáticos da placa.
            context.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            Ok(Self { device, context, layout, processor })
        }
    }

    pub fn convert(&self, source: &ID3D11Texture2D, target: &ID3D11Texture2D) -> Result<()> {
        let input = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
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
