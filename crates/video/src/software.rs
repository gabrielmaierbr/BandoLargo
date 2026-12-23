//! Codificador H.264 do Windows que usa só o processador.
//!
//! Para computadores cuja placa não codifica, ou quando a pessoa prefere poupar a placa.
#![allow(unsafe_code)]

use std::mem::ManuallyDrop;

use windows::Win32::Graphics::Direct3D11::ID3D11Device;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Variant::VARIANT;
use windows::core::{GUID, Interface};

use crate::Result;
use crate::encoder::{
    Picture, Settings, at, media_type, output_type, rare_keyframes, start_media_foundation,
};
use crate::gpu::Reader;

const TICKS_PER_SECOND: i64 = 10_000_000;

pub struct Software {
    transform: IMFTransform,
    /// `None` quando as imagens já chegam pela memória.
    reader: Option<Reader>,
    size: (u32, u32),
    fps: u32,
    sent: i64,
    /// Tamanho que o codificador pede para cada pacote.
    packet_len: u32,
    nv12: Vec<u8>,
}

impl Software {
    /// Sem `device`, as imagens chegam prontas, pela memória.
    pub fn new(device: Option<&ID3D11Device>, settings: &Settings) -> Result<Self> {
        start_media_foundation()?;
        let transform = find()?;
        // SAFETY: tipos na ordem exigida, saída antes da entrada. Os objetos vivem nas chamadas.
        let packet_len = unsafe {
            configure(&transform, settings);
            transform
                .SetOutputType(0, &output_type(settings)?, 0)
                .map_err(at("definir a saída do processador"))?;
            transform
                .SetInputType(0, &media_type(settings, &MFVideoFormat_NV12)?, 0)
                .map_err(at("definir a entrada do processador"))?;
            configure(&transform, settings);
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            transform.GetOutputStreamInfo(0)?.cbSize
        };
        let (width, height) = settings.size;
        Ok(Self {
            transform,
            reader: device
                .map(|device| Reader::new(device, settings.size))
                .transpose()
                .map_err(at("ler a imagem da placa"))?,
            size: settings.size,
            fps: settings.fps,
            sent: 0,
            // Um quadro completo em cena difícil não passa disto.
            packet_len: packet_len.max(width * height),
            nv12: Vec::new(),
        })
    }

    /// Codifica um quadro. Vazio quando o codificador ainda não entregou nada.
    pub fn encode(&mut self, picture: &Picture) -> Result<Vec<u8>> {
        let (size, nv12) = (self.size, &mut self.nv12);
        let nv12 = match (picture, &self.reader) {
            (Picture::Memory(ready), _) => ready,
            (Picture::Card(texture), Some(reader)) => {
                reader
                    .read(texture, |bgra, pitch| to_nv12(bgra, pitch, size, nv12))
                    .map_err(at("ler a imagem da placa"))?;
                &self.nv12
            }
            (Picture::Card(_), None) => return Err("a imagem não veio pela memória".into()),
        };
        let len = u32::try_from(nv12.len())?;
        let fps = i64::from(self.fps);
        // SAFETY: a cópia tem o tamanho do buffer recém-criado, entre `Lock` e `Unlock`.
        unsafe {
            let buffer = MFCreateMemoryBuffer(len)?;
            let mut target = std::ptr::null_mut();
            buffer.Lock(&raw mut target, None, None)?;
            target.copy_from_nonoverlapping(nv12.as_ptr(), nv12.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(len)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(self.sent * TICKS_PER_SECOND / fps)?;
            sample.SetSampleDuration(TICKS_PER_SECOND / fps)?;
            self.transform.ProcessInput(0, &sample, 0).map_err(at("codificar no processador"))?;
        }
        self.sent += 1;
        self.take()
    }

    fn take(&self) -> Result<Vec<u8>> {
        let mut all = Vec::new();
        loop {
            // SAFETY: a amostra de saída é nossa e sai de `ManuallyDrop` uma vez. O pacote só é
            // lido entre `Lock` e `Unlock`.
            unsafe {
                let sample = MFCreateSample()?;
                sample.AddBuffer(&MFCreateMemoryBuffer(self.packet_len)?)?;
                let mut buffers = [MFT_OUTPUT_DATA_BUFFER {
                    pSample: ManuallyDrop::new(Some(sample.clone())),
                    ..Default::default()
                }];
                let mut status = 0;
                let result = self.transform.ProcessOutput(0, &mut buffers, &raw mut status);
                let [mut buffer] = buffers;
                ManuallyDrop::drop(&mut buffer.pSample);
                ManuallyDrop::drop(&mut buffer.pEvents);
                match result {
                    Ok(()) => {}
                    Err(error) if error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => {
                        return Ok(all);
                    }
                    Err(error) => return Err(at("codificar no processador")(error)),
                }
                let packet = sample.ConvertToContiguousBuffer()?;
                let (mut data, mut len) = (std::ptr::null_mut(), 0);
                packet.Lock(&raw mut data, None, Some(&raw mut len))?;
                all.extend_from_slice(std::slice::from_raw_parts(data, len as usize));
                packet.Unlock()?;
            }
        }
    }

    fn set(&self, key: &GUID, value: u32) {
        if let Ok(api) = self.transform.cast::<ICodecAPI>() {
            // SAFETY: chave e valor vivem durante a chamada.
            let _ = unsafe { api.SetValue(key, &VARIANT::from(value)) };
        }
    }

    pub fn request_keyframe(&self) {
        self.set(&CODECAPI_AVEncVideoForceKeyFrame, 1);
    }

    pub fn set_bitrate(&self, bitrate: u32) {
        self.set(&CODECAPI_AVEncCommonMeanBitRate, bitrate);
    }
}

fn find() -> Result<IMFTransform> {
    let output = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: MFVideoFormat_H264,
    };
    // SAFETY: a lista devolvida tem `count` posições. Cada item é tomado uma vez e a memória da
    // lista é liberada em seguida.
    unsafe {
        let (mut list, mut count) = (std::ptr::null_mut(), 0);
        MFTEnumEx(
            MFT_CATEGORY_VIDEO_ENCODER,
            MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER,
            None,
            Some(&raw const output),
            &raw mut list,
            &raw mut count,
        )?;
        let found: Vec<IMFActivate> =
            (0..count as usize).filter_map(|index| list.add(index).read()).collect();
        CoTaskMemFree(Some(list.cast_const().cast()));
        let activate = found.first().ok_or("o Windows não tem codificador H.264")?;
        Ok(activate.ActivateObject()?)
    }
}

fn configure(transform: &IMFTransform, settings: &Settings) {
    let Ok(api) = transform.cast::<ICodecAPI>() else { return };
    let mode = eAVEncCommonRateControlMode_CBR.0.cast_unsigned();
    let values: [(GUID, VARIANT); 5] = [
        (CODECAPI_AVLowLatencyMode, true.into()),
        (CODECAPI_AVEncCommonRateControlMode, mode.into()),
        (CODECAPI_AVEncCommonMeanBitRate, settings.bitrate.into()),
        (CODECAPI_AVEncMPVGOPSize, rare_keyframes(settings.fps).into()),
        // Mais rápido, menos qualidade: o jogo precisa do processador.
        (CODECAPI_AVEncCommonQualityVsSpeed, 20_u32.into()),
    ];
    for (key, value) in &values {
        // SAFETY: chave e valor vivem durante a chamada.
        let _ = unsafe { api.SetValue(key, value) };
    }
}

/// De BGRA para NV12 em BT.709, com a faixa de vídeo.
pub fn to_nv12(bgra: &[u8], pitch: usize, (width, height): (u32, u32), nv12: &mut Vec<u8>) {
    let (width, height) = (width as usize, height as usize);
    nv12.resize(width * height * 3 / 2, 0);
    let (luma, chroma) = nv12.split_at_mut(width * height);
    let row = |line: usize| &bgra[line * pitch..line * pitch + width * 4];
    for (line, target) in luma.chunks_exact_mut(width).enumerate() {
        for (pixel, value) in row(line).as_chunks::<4>().0.iter().zip(target) {
            let [b, g, r, _] = pixel.map(i32::from);
            *value = ((47 * r + 157 * g + 16 * b + 128) >> 8) as u8 + 16;
        }
    }
    for (line, target) in chroma.chunks_exact_mut(width).enumerate() {
        // Média de quatro pontos vizinhos.
        let (above, below) = (row(line * 2), row(line * 2 + 1));
        let pairs = above.as_chunks::<8>().0.iter().zip(below.as_chunks::<8>().0);
        for ((above, below), value) in pairs.zip(target.as_chunks_mut::<2>().0) {
            let sum = |channel: usize| {
                [above[channel], above[channel + 4], below[channel], below[channel + 4]]
                    .iter()
                    .map(|value| i32::from(*value))
                    .sum::<i32>()
            };
            let (b, g, r) = (sum(0), sum(1), sum(2));
            let near = |value: i32| ((value + 512 + (128 << 10)) >> 10).clamp(0, 255) as u8;
            *value = [near(-26 * r - 87 * g + 112 * b), near(112 * r - 102 * g - 10 * b)];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_match_the_video_standard() {
        // Valores de BT.709 em faixa de vídeo.
        for (bgra, expected) in [
            ([255, 255, 255, 255], [235, 128, 128]),
            ([0, 0, 0, 255], [16, 128, 128]),
            ([0, 0, 255, 255], [63, 102, 240]),
            ([0, 255, 0, 255], [173, 42, 26]),
            ([255, 0, 0, 255], [32, 240, 118]),
        ] {
            // Uma linha de 4 pontos com sobra no fim, como a placa entrega.
            let line: Vec<u8> = bgra.iter().copied().cycle().take(16).chain([9; 8]).collect();
            let mut nv12 = Vec::new();
            to_nv12(&line.repeat(2), 24, (4, 2), &mut nv12);
            assert_eq!(nv12.len(), 12);
            let got = [nv12[0], nv12[8], nv12[9]];
            for (got, expected) in got.iter().zip(expected) {
                assert!(got.abs_diff(expected) <= 2, "{bgra:?}: {got} e {expected}");
            }
        }
    }
}
