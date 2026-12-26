//! H.264 na placa, pelo VideoToolbox.

use std::ffi::c_void;
use std::ptr::{NonNull, null, null_mut};
use std::sync::{Mutex, PoisonError};

use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, kCFBooleanFalse,
    kCFBooleanTrue,
};
use objc2_core_media::{
    CMSampleBuffer, CMTime, CMVideoFormatDescriptionGetH264ParameterSetAtIndex,
    kCMVideoCodecType_H264,
};
use objc2_core_video::{
    CVPixelBuffer, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRowOfPlane,
    CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferPool,
    CVPixelBufferUnlockBaseAddress, kCVImageBufferColorPrimaries_ITU_R_709_2,
    kCVImageBufferTransferFunction_ITU_R_709_2, kCVImageBufferYCbCrMatrix_ITU_R_709_2,
    kCVPixelBufferHeightKey, kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey,
    kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
};
use objc2_video_toolbox::{
    VTCompressionSession, VTEncodeInfoFlags, VTSessionSetProperty,
    kVTCompressionPropertyKey_AllowFrameReordering, kVTCompressionPropertyKey_AverageBitRate,
    kVTCompressionPropertyKey_ColorPrimaries, kVTCompressionPropertyKey_DataRateLimits,
    kVTCompressionPropertyKey_ExpectedFrameRate, kVTCompressionPropertyKey_MaxKeyFrameInterval,
    kVTCompressionPropertyKey_ProfileLevel, kVTCompressionPropertyKey_RealTime,
    kVTCompressionPropertyKey_TransferFunction, kVTCompressionPropertyKey_YCbCrMatrix,
    kVTEncodeFrameOptionKey_ForceKeyFrame, kVTProfileLevel_H264_High_AutoLevel,
    kVTVideoEncoderSpecification_EnableLowLatencyRateControl,
    kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder,
};

/// O começo de cada parte do vídeo, como os outros programas esperam.
const START: [u8; 4] = [0, 0, 0, 1];

/// Como o sistema codifica.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    /// Na placa, no modo das chamadas.
    Call,
    Card,
    Any,
}

type Finished = Mutex<Option<Result<Vec<u8>, String>>>;

/// Um vídeo sendo codificado. Cada quadro termina antes de o próximo entrar.
pub struct Coder {
    session: CFRetained<VTCompressionSession>,
    /// Onde o sistema deixa o quadro pronto. O endereço dele não muda enquanto a sessão existir.
    finished: Box<Finished>,
    size: (usize, usize),
    fps: i32,
    sent: i64,
}

fn check(step: &str, status: i32) -> Result<(), String> {
    if status == 0 { Ok(()) } else { Err(format!("VideoToolbox, {step}: erro {status}")) }
}

impl Coder {
    /// `on_card`: só na placa. Sem ela, o sistema também aceita o processador.
    pub fn new(size: (u32, u32), fps: u32, bitrate: u32, on_card: bool) -> Result<Self, String> {
        // O modo das chamadas obedece à taxa em meio segundo, e pula quadros se for preciso. Nos
        // outros, uma cena difícil passa do dobro. Nem todo Mac o tem.
        let quick = on_card.then(|| Self::open(size, fps, bitrate, Way::Call).ok()).flatten();
        let usual = if on_card { Way::Card } else { Way::Any };
        quick.map_or_else(|| Self::open(size, fps, bitrate, usual), Ok)
    }

    fn open((width, height): (u32, u32), fps: u32, bitrate: u32, way: Way) -> Result<Self, String> {
        let wrong = |_| "tamanho grande demais".to_owned();
        let (across, down) =
            (i32::try_from(width).map_err(wrong)?, i32::try_from(height).map_err(wrong)?);
        let finished = Box::<Finished>::default();
        // SAFETY: chaves e valores são dos tipos que cada chave pede. `finished` vive mais que a
        // sessão, que `drop` encerra antes.
        let session = unsafe {
            let yes = kCFBooleanTrue.ok_or("sem o sim do sistema")?;
            let card = kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder;
            let quick = kVTVideoEncoderSpecification_EnableLowLatencyRateControl;
            let wanted = match way {
                Way::Call => Some(CFDictionary::<CFString, CFBoolean>::from_slices(
                    &[card, quick],
                    &[yes, yes],
                )),
                Way::Card => Some(CFDictionary::from_slices(&[card], &[yes])),
                Way::Any => None,
            };
            let format =
                CFNumber::new_i32(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange.cast_signed());
            let pictures = CFDictionary::<CFString, CFNumber>::from_slices(
                &[
                    kCVPixelBufferPixelFormatTypeKey,
                    kCVPixelBufferWidthKey,
                    kCVPixelBufferHeightKey,
                ],
                &[&format, &CFNumber::new_i32(across), &CFNumber::new_i32(down)],
            );
            let mut session = null_mut();
            let status = VTCompressionSession::create(
                None,
                across,
                down,
                kCMVideoCodecType_H264,
                wanted.as_ref().map(|wanted| wanted.as_opaque()),
                Some(pictures.as_opaque()),
                None,
                Some(done),
                (&raw const *finished).cast_mut().cast(),
                NonNull::from(&mut session),
            );
            check("abrir", status)?;
            CFRetained::from_raw(NonNull::new(session).ok_or("a sessão não veio")?)
        };
        let size = (width as usize, height as usize);
        let fps = i32::try_from(fps.max(1)).unwrap_or(60);
        let coder = Self { session, finished, size, fps, sent: 0 };
        // SAFETY: cada valor é do tipo que a chave pede.
        unsafe {
            coder.set(kVTCompressionPropertyKey_RealTime, kCFBooleanTrue.map(AsRef::as_ref))?;
            // Nenhum quadro depende do futuro.
            coder.set(
                kVTCompressionPropertyKey_AllowFrameReordering,
                kCFBooleanFalse.map(AsRef::as_ref),
            )?;
            let profile = kVTProfileLevel_H264_High_AutoLevel;
            coder.set(kVTCompressionPropertyKey_ProfileLevel, Some(profile.as_ref()))?;
            // Quadros completos só quando alguém pede: eles são enormes.
            let never = CFNumber::new_i32(i32::MAX);
            coder.set(kVTCompressionPropertyKey_MaxKeyFrameInterval, Some(never.as_ref()))?;
            // O resto ajuda, mas nem toda placa aceita.
            let pace = CFNumber::new_i32(fps);
            let _ = coder.set(kVTCompressionPropertyKey_ExpectedFrameRate, Some(pace.as_ref()));
            for (key, value) in [
                (
                    kVTCompressionPropertyKey_ColorPrimaries,
                    kCVImageBufferColorPrimaries_ITU_R_709_2,
                ),
                (
                    kVTCompressionPropertyKey_TransferFunction,
                    kCVImageBufferTransferFunction_ITU_R_709_2,
                ),
                (kVTCompressionPropertyKey_YCbCrMatrix, kCVImageBufferYCbCrMatrix_ITU_R_709_2),
            ] {
                let _ = coder.set(key, Some(value.as_ref()));
            }
        }
        coder.set_bitrate(bitrate)?;
        Ok(coder)
    }

    fn set(&self, key: &CFString, value: Option<&CFType>) -> Result<(), String> {
        // SAFETY: a sessão está aberta, e quem chama deu um valor do tipo da chave.
        let status = unsafe { VTSessionSetProperty(self.session.as_ref(), key, value) };
        check(&key.to_string(), status)
    }

    /// Em bits por segundo, a partir do próximo quadro.
    pub fn set_bitrate(&self, bitrate: u32) -> Result<(), String> {
        let rate = CFNumber::new_i64(bitrate.into());
        // O teto, em bytes a cada segundo: um pouco de folga para o que muda de repente.
        let most = CFNumber::new_i64(i64::from(bitrate) / 8 * 5 / 4);
        let limits = CFArray::from_objects(&[&*most, &*CFNumber::new_i32(1)]);
        // SAFETY: as chaves são constantes do sistema.
        let (average, limit) = unsafe {
            (kVTCompressionPropertyKey_AverageBitRate, kVTCompressionPropertyKey_DataRateLimits)
        };
        self.set(average, Some(rate.as_ref()))?;
        let _ = self.set(limit, Some(limits.as_ref()));
        Ok(())
    }

    /// `picture` em NV12, sem espaço entre as linhas. Devolve o quadro pronto, com os cabeçalhos
    /// quando é completo.
    pub fn encode(&mut self, picture: &[u8], is_whole: bool) -> Result<Vec<u8>, String> {
        let (width, height) = self.size;
        if picture.len() < width * height * 3 / 2 {
            return Err("a imagem veio menor que o vídeo".into());
        }
        // SAFETY: a sessão está aberta. As cópias ficam dentro de cada plano, que tem a altura e pelo
        // menos a largura pedidas. O quadro termina antes de esta função voltar.
        unsafe {
            let pool = self.session.pixel_buffer_pool().ok_or("sem memória para a imagem")?;
            let mut buffer = null_mut::<CVPixelBuffer>();
            let status =
                CVPixelBufferPool::create_pixel_buffer(None, &pool, NonNull::from(&mut buffer));
            check("criar a imagem", status)?;
            let buffer = CFRetained::from_raw(NonNull::new(buffer).ok_or("a imagem não veio")?);
            check(
                "abrir a imagem",
                CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags(0)),
            )?;
            let (light, color) = picture.split_at(width * height);
            for (plane, (lines, data)) in [(height, light), (height / 2, color)].iter().enumerate()
            {
                let start = CVPixelBufferGetBaseAddressOfPlane(&buffer, plane).cast::<u8>();
                let pitch = CVPixelBufferGetBytesPerRowOfPlane(&buffer, plane);
                if start.is_null() || pitch < width {
                    CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags(0));
                    return Err("a imagem não abriu".into());
                }
                for (line, data) in data.chunks_exact(width).take(*lines).enumerate() {
                    start.add(line * pitch).copy_from_nonoverlapping(data.as_ptr(), width);
                }
            }
            CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags(0));

            let whole = is_whole.then_some(kCFBooleanTrue).flatten().map(|yes| {
                let key = kVTEncodeFrameOptionKey_ForceKeyFrame;
                CFDictionary::<CFString, CFBoolean>::from_slices(&[key], &[yes])
            });
            let at = CMTime::new(self.sent, self.fps);
            self.sent += 1;
            *self.finished.lock().unwrap_or_else(PoisonError::into_inner) = None;
            let status = self.session.encode_frame(
                &buffer,
                at,
                CMTime::new(1, self.fps),
                whole.as_ref().map(|whole| whole.as_opaque()),
                null_mut(),
                null_mut(),
            );
            check("codificar", status)?;
            check("esperar", self.session.complete_frames(at))?;
        }
        let mut finished = self.finished.lock().unwrap_or_else(PoisonError::into_inner);
        // O sistema pode deixar um quadro de lado para não passar da taxa.
        finished.take().unwrap_or_else(|| Ok(Vec::new()))
    }
}

impl Drop for Coder {
    fn drop(&mut self) {
        // SAFETY: nada está em uso, porque cada quadro termina antes de `encode` voltar. Depois disto
        // o sistema não escreve mais em `finished`.
        unsafe { self.session.invalidate() };
    }
}

/// O sistema terminou um quadro. Roda em uma thread dele.
unsafe extern "C-unwind" fn done(
    finished: *mut c_void,
    _: *mut c_void,
    status: i32,
    _: VTEncodeInfoFlags,
    sample: *mut CMSampleBuffer,
) {
    // SAFETY: é o endereço dado ao abrir a sessão, que vive mais que ela. A amostra vale durante a
    // chamada.
    let (finished, sample) = unsafe { (&*finished.cast::<Finished>(), sample.as_ref()) };
    let result = match (check("terminar", status), sample) {
        (Err(error), _) => Err(error),
        (Ok(()), Some(sample)) => written(sample),
        (Ok(()), None) => return,
    };
    *finished.lock().unwrap_or_else(PoisonError::into_inner) = Some(result);
}

/// O quadro como vai pela rede: cada parte com o começo de sempre no lugar do tamanho dela.
fn written(sample: &CMSampleBuffer) -> Result<Vec<u8>, String> {
    // SAFETY: a amostra é válida. A cópia tem o tamanho que o sistema diz haver, e cada cabeçalho é
    // copiado enquanto a descrição que o guarda vive.
    unsafe {
        let block = sample.data_buffer().ok_or("o quadro veio vazio")?;
        let mut data = vec![0_u8; block.data_length()];
        let Some(start) = NonNull::new(data.as_mut_ptr().cast::<c_void>()) else {
            return Ok(Vec::new());
        };
        if data.is_empty() {
            return Ok(Vec::new());
        }
        check("ler o quadro", block.copy_data_bytes(0, data.len(), start))?;
        let parts = parts(&data)?;
        let mut all = Vec::with_capacity(data.len() + 128);
        if parts.iter().any(|part| part.first().is_some_and(|kind| kind & 31 == 5)) {
            let about = sample.format_description().ok_or("o quadro veio sem cabeçalho")?;
            let mut count = 0;
            let mut index = 0;
            loop {
                let (mut header, mut len) = (null(), 0);
                let status = CMVideoFormatDescriptionGetH264ParameterSetAtIndex(
                    &about,
                    index,
                    &raw mut header,
                    &raw mut len,
                    &raw mut count,
                    null_mut(),
                );
                check("ler o cabeçalho", status)?;
                if !header.is_null() {
                    all.extend(START);
                    all.extend(std::slice::from_raw_parts(header, len));
                }
                index += 1;
                if index >= count {
                    break;
                }
            }
        }
        for part in parts {
            all.extend(START);
            all.extend(part);
        }
        Ok(all)
    }
}

/// Cada parte, que vem depois do próprio tamanho, em quatro bytes.
fn parts(mut data: &[u8]) -> Result<Vec<&[u8]>, String> {
    let mut all = Vec::new();
    while !data.is_empty() {
        let (len, rest) = data.split_first_chunk::<4>().ok_or("o quadro veio cortado")?;
        let part = rest.split_at_checked(u32::from_be_bytes(*len) as usize);
        let (part, rest) = part.ok_or("o quadro veio cortado")?;
        all.push(part);
        data = rest;
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_keeps_its_size() {
        let data = [0, 0, 0, 2, 0x65, 9, 0, 0, 0, 1, 7];
        assert_eq!(parts(&data).unwrap(), [&[0x65, 9][..], &[7]]);
        assert!(parts(&data[..5]).is_err() && parts(&data[..8]).is_err());
        assert!(parts(&[]).unwrap().is_empty());
    }
}
