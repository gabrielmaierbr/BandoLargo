//! As placas de vídeo que codificam: a da NVIDIA pelo programa dela, as da Intel e da AMD pelo VA-API, e
//! a do Mac pelo VideoToolbox. Tudo é procurado na hora: sem o programa da placa, vale o processador.

use crate::Result;

/// Uma placa codificando um vídeo.
pub trait Card {
    /// `nv12` sem espaço entre as linhas. Com `is_whole`, sai um quadro completo.
    fn encode(&mut self, nv12: &[u8], is_whole: bool) -> Result<Vec<u8>>;
    fn set_bitrate(&mut self, bitrate: u32) -> Result<()>;
}

/// A primeira que aceitar este vídeo.
#[cfg(target_os = "macos")]
pub fn open(size: (u32, u32), fps: u32, bitrate: u32) -> Option<Box<dyn Card>> {
    let coder = nekoyobu_mac::Coder::new(size, fps, bitrate, true).ok()?;
    Some(Box::new(coder))
}

#[cfg(target_os = "macos")]
impl Card for nekoyobu_mac::Coder {
    fn encode(&mut self, nv12: &[u8], is_whole: bool) -> Result<Vec<u8>> {
        Ok(Self::encode(self, nv12, is_whole)?)
    }

    fn set_bitrate(&mut self, bitrate: u32) -> Result<()> {
        Ok(Self::set_bitrate(self, bitrate)?)
    }
}

#[cfg(not(target_os = "macos"))]
pub use others::open;

#[cfg(not(target_os = "macos"))]
mod others {
    use std::num::NonZeroU32;

    use kodecs_nvenc::cuda;
    use kodecs_nvenc::encode as nvidia;
    use kodecs_vaapi::encode as va;

    use super::Card;
    use crate::Result;

    /// A primeira que aceitar este vídeo.
    pub fn open(size: (u32, u32), fps: u32, bitrate: u32) -> Option<Box<dyn Card>> {
        let nvidia = || Some(Box::new(Nvidia::open(size, fps, bitrate).ok()?) as Box<dyn Card>);
        let va = || Some(Box::new(Va::open(size, fps, bitrate).ok()?) as Box<dyn Card>);
        nvidia().or_else(va)
    }

    struct Nvidia {
        encoder: nvidia::Encoder,
        input: cuda::Buffer,
    }

    impl Nvidia {
        fn open((width, height): (u32, u32), fps: u32, bitrate: u32) -> Result<Self> {
            let cuda = cuda::open(0)?;
            let size = cuda::Size::new(width, height);
            // A reserva de um décimo de segundo limita o tamanho dos quadros grandes.
            let rate = nvidia::Rate::Constant { bitrate, buffer: (bitrate / 10).max(1) };
            let config = nvidia::Config::new(
                nvidia::Codec::H264(nvidia::Profile::High),
                size,
                nvidia::Framerate::new(fps.max(1), 1),
                rate,
                nvidia::Color::BT709,
            );
            let encoder = nvidia::Encoder::open(&cuda, &config)?;
            Ok(Self { encoder, input: cuda::Buffer::new(&cuda, size)? })
        }
    }

    impl Card for Nvidia {
        fn encode(&mut self, nv12: &[u8], is_whole: bool) -> Result<Vec<u8>> {
            self.input.upload(nv12)?;
            let force = if is_whole { nvidia::Force::Idr } else { nvidia::Force::None };
            Ok(self.encoder.encode(&self.input, force)?.data)
        }

        fn set_bitrate(&mut self, bitrate: u32) -> Result<()> {
            Ok(self.encoder.set_bitrate(bitrate.max(1))?)
        }
    }

    /// Intel e AMD.
    struct Va(va::Encoder);

    impl Va {
        fn open((width, height): (u32, u32), fps: u32, bitrate: u32) -> Result<Self> {
            let config = va::Config {
                codec: kodecs_vaapi::Codec::H264,
                width,
                height,
                framerate: fps,
                bitrate: NonZeroU32::new(bitrate).ok_or("sem taxa")?,
                // Quadros completos só quando alguém pede, ou de dez em dez minutos: algumas placas
                // se perdem com um número sem fim.
                gop: NonZeroU32::new(fps.max(1) * 600).ok_or("sem ritmo")?,
                qp: None,
                device: None,
                color: kodecs_vaapi::Color::BT709,
            };
            Ok(Self(va::Encoder::new(config)?))
        }
    }

    impl Card for Va {
        fn encode(&mut self, nv12: &[u8], is_whole: bool) -> Result<Vec<u8>> {
            Ok(self.0.encode_nv12(nv12, is_whole)?.data)
        }

        fn set_bitrate(&mut self, bitrate: u32) -> Result<()> {
            self.0.set_bitrate(NonZeroU32::new(bitrate).ok_or("sem taxa")?);
            Ok(())
        }
    }
}
