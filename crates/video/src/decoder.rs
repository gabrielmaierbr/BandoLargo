//! Decodificação na placa de vídeo pelo Media Foundation.
#![allow(unsafe_code)]

use std::mem::ManuallyDrop;

use windows::Win32::Graphics::Direct3D11::{
    D3D11_DECODER_PROFILE_AV1_VLD_PROFILE0, D3D11_DECODER_PROFILE_H264_VLD_NOFGT,
    D3D11_TEXTURE2D_DESC, ID3D11Device, ID3D11Texture2D, ID3D11VideoDevice,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_NV12;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
use windows::core::Interface;

use crate::encoder::subtype;
use crate::{Codec, Result};

/// Imagem decodificada, válida até o próximo quadro.
pub struct Decoded {
    pub texture: ID3D11Texture2D,
    /// Posição da imagem dentro da textura.
    pub slice: u32,
    /// Tamanho da textura, que pode ter sobras.
    pub coded: (u32, u32),
    pub visible: (u32, u32),
    /// O mesmo valor entregue em [`Decoder::decode`].
    pub time: i64,
}

pub struct Decoder {
    transform: IMFTransform,
    /// O decodificador usa o gerente enquanto existir.
    _manager: IMFDXGIDeviceManager,
    visible: (u32, u32),
}

/// Se esta placa e este Windows decodificam o formato.
pub fn supports(device: &ID3D11Device, codec: Codec) -> bool {
    let profile = match codec {
        Codec::H264 => D3D11_DECODER_PROFILE_H264_VLD_NOFGT,
        Codec::Av1 => D3D11_DECODER_PROFILE_AV1_VLD_PROFILE0,
    };
    let in_hardware = device.cast::<ID3D11VideoDevice>().is_ok_and(|video| {
        // SAFETY: consulta com um perfil que vive durante a chamada.
        unsafe { video.CheckVideoDecoderFormat(&raw const profile, DXGI_FORMAT_NV12) }
            .is_ok_and(|supported| supported.as_bool())
    });
    in_hardware && start().and_then(|()| find(codec)).is_ok()
}

fn start() -> Result<()> {
    // SAFETY: inicializações contadas pelo sistema. O programa as mantém até fechar.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
    }
    Ok(())
}

fn find(codec: Codec) -> Result<IMFTransform> {
    let input =
        MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: subtype(codec) };
    // SAFETY: a lista devolvida tem `count` posições. Cada item é tomado uma vez e a memória da
    // lista é liberada em seguida.
    unsafe {
        let (mut list, mut count) = (std::ptr::null_mut(), 0);
        MFTEnumEx(
            MFT_CATEGORY_VIDEO_DECODER,
            MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER,
            Some(&raw const input),
            None,
            &raw mut list,
            &raw mut count,
        )?;
        let found: Vec<IMFActivate> =
            (0..count as usize).filter_map(|index| list.add(index).read()).collect();
        CoTaskMemFree(Some(list.cast_const().cast()));
        let activate = found.first().ok_or("o Windows não tem decodificador para este formato")?;
        Ok(activate.ActivateObject()?)
    }
}

impl Decoder {
    pub fn new(device: &ID3D11Device, codec: Codec) -> Result<Self> {
        start()?;
        let transform = find(codec)?;
        // SAFETY: chamadas na ordem exigida: dispositivo, baixo atraso, entrada e saída.
        unsafe {
            let (mut token, mut manager) = (0, None);
            MFCreateDXGIDeviceManager(&raw mut token, &raw mut manager)?;
            let manager = manager.ok_or("o Windows não criou o gerente de dispositivo")?;
            manager.ResetDevice(device, token)?;
            transform.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize)?;
            // Sem isto, o decodificador guarda quadros para reordenar.
            if let Ok(attributes) = transform.GetAttributes() {
                let _ = attributes.SetUINT32(&MF_LOW_LATENCY, 1);
            }
            let kind = MFCreateMediaType()?;
            kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            kind.SetGUID(&MF_MT_SUBTYPE, &subtype(codec))?;
            // Valor provisório. O tamanho real vem no próprio vídeo.
            kind.SetUINT64(&MF_MT_FRAME_SIZE, (1920 << 32) | 1080)?;
            transform.SetInputType(0, &kind, 0)?;
            let mut decoder = Self { transform, _manager: manager, visible: (0, 0) };
            decoder.choose_output()?;
            decoder.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            decoder.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(decoder)
        }
    }

    fn choose_output(&mut self) -> Result<()> {
        // SAFETY: consultas e escolha de tipos do próprio decodificador.
        unsafe {
            for index in 0.. {
                let kind = self.transform.GetOutputAvailableType(0, index)?;
                if kind.GetGUID(&MF_MT_SUBTYPE)? != MFVideoFormat_NV12 {
                    continue;
                }
                self.transform.SetOutputType(0, &kind, 0)?;
                let size = kind.GetUINT64(&MF_MT_FRAME_SIZE)?;
                self.visible = ((size >> 32) as u32, (size & 0xFFFF_FFFF) as u32);
                let mut area = MFVideoArea::default();
                let bytes = std::slice::from_raw_parts_mut(
                    (&raw mut area).cast::<u8>(),
                    size_of::<MFVideoArea>(),
                );
                if kind.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, bytes, None).is_ok()
                    && area.Area.cx > 0
                {
                    self.visible = (area.Area.cx.cast_unsigned(), area.Area.cy.cast_unsigned());
                }
                return Ok(());
            }
        }
        Err("o decodificador não oferece NV12".into())
    }

    pub fn decode(
        &mut self,
        data: &[u8],
        time: i64,
        on_frame: &mut dyn FnMut(Decoded) -> Result<()>,
    ) -> Result<()> {
        let len = u32::try_from(data.len())?;
        // SAFETY: `data` é copiado para um buffer do tamanho dele, entre `Lock` e `Unlock`.
        unsafe {
            let buffer = MFCreateMemoryBuffer(len)?;
            let mut target = std::ptr::null_mut();
            buffer.Lock(&raw mut target, None, None)?;
            target.copy_from_nonoverlapping(data.as_ptr(), data.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(len)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(time)?;
            self.transform.ProcessInput(0, &sample, 0)?;
        }
        while let Some(frame) = self.take()? {
            on_frame(frame)?;
        }
        Ok(())
    }

    fn take(&mut self) -> Result<Option<Decoded>> {
        loop {
            // SAFETY: com Direct3D, o decodificador fornece a amostra. Ela sai de `ManuallyDrop`
            // uma vez. `GetResource` devolve uma referência nova, tomada por `from_raw`.
            unsafe {
                let mut buffers = [MFT_OUTPUT_DATA_BUFFER::default()];
                let mut status = 0;
                let result = self.transform.ProcessOutput(0, &mut buffers, &raw mut status);
                let [mut buffer] = buffers;
                let sample = ManuallyDrop::take(&mut buffer.pSample);
                ManuallyDrop::drop(&mut buffer.pEvents);
                match result {
                    Ok(()) => {}
                    Err(error) if error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => {
                        return Ok(None);
                    }
                    Err(error) if error.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                        self.choose_output()?;
                        continue;
                    }
                    Err(error) => return Err(error.into()),
                }
                let sample = sample.ok_or("o decodificador não entregou a amostra")?;
                let buffer: IMFDXGIBuffer = sample.GetBufferByIndex(0)?.cast()?;
                let mut raw = std::ptr::null_mut();
                buffer.GetResource(&ID3D11Texture2D::IID, &raw mut raw)?;
                let texture = ID3D11Texture2D::from_raw(raw);
                let mut description = D3D11_TEXTURE2D_DESC::default();
                texture.GetDesc(&raw mut description);
                return Ok(Some(Decoded {
                    slice: buffer.GetSubresourceIndex()?,
                    coded: (description.Width, description.Height),
                    visible: self.visible,
                    time: sample.GetSampleTime()?,
                    texture,
                }));
            }
        }
    }
}
