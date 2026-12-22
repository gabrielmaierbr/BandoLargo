//! H.264 no processador.
#![allow(unsafe_code)] // Ajustes que a biblioteca só oferece pela interface original.

use openh264::OpenH264API;
use openh264::encoder::{
    BitRate, Complexity, Encoder as Raw, EncoderConfig, FrameRate, IntraFramePeriod,
    RateControlMode, SpsPpsStrategy, UsageType, VuiConfig,
};

use super::picture::Planar;
use crate::Result;

/// Uma imagem completa a cada tantos segundos, além das pedidas.
const REFRESH: u32 = 10;

pub struct Encoder {
    raw: Raw,
    size: (u32, u32),
    fps: u32,
    is_first: bool,
}

impl Encoder {
    pub fn new(size: (u32, u32), fps: u32, bitrate: u32) -> Result<Self> {
        let config = EncoderConfig::new()
            .bitrate(BitRate::from_bps(bitrate))
            .max_frame_rate(FrameRate::from_hz(fps as f32))
            .rate_control_mode(RateControlMode::Bitrate)
            .usage_type(UsageType::CameraVideoRealTime)
            // Mais rápido, menos qualidade: o jogo precisa do processador.
            .complexity(Complexity::Low)
            .sps_pps_strategy(SpsPpsStrategy::ConstantId)
            .intra_frame_period(IntraFramePeriod::from_num_frames(fps * REFRESH))
            .skip_frames(false)
            .scene_change_detect(false)
            .adaptive_quantization(false)
            .background_detection(true)
            .vui(VuiConfig::bt709());
        let raw = Raw::with_api_config(OpenH264API::from_source(), config)?;
        Ok(Self { raw, size, fps, is_first: true })
    }

    pub fn encode(&mut self, picture: &Planar) -> Result<Vec<u8>> {
        if picture.size() != self.size {
            return Err("a imagem mudou de tamanho".into());
        }
        let data = self.raw.encode(picture)?.to_vec();
        self.is_first = false;
        Ok(data)
    }

    pub fn request_keyframe(&mut self) {
        // O primeiro quadro já sai completo, e antes dele não há a quem pedir.
        if !self.is_first {
            self.raw.force_intra_frame();
        }
    }

    pub fn set_bitrate(&mut self, bitrate: u32) {
        use openh264_sys2::{
            ENCODER_OPTION_BITRATE, ENCODER_OPTION_MAX_BITRATE, SBitrateInfo, SPATIAL_LAYER_ALL,
        };
        if self.is_first {
            return;
        }
        let mut info = SBitrateInfo {
            iLayer: SPATIAL_LAYER_ALL,
            iBitrate: i32::try_from(bitrate).unwrap_or(i32::MAX),
        };
        // SAFETY: o codificador já foi iniciado, e cada opção lê esta estrutura durante a chamada.
        // Uma recusa mantém a taxa anterior.
        unsafe {
            let api = self.raw.raw_api();
            // O teto primeiro: a taxa não pode passar dele.
            api.set_option(ENCODER_OPTION_MAX_BITRATE, (&raw mut info).cast());
            api.set_option(ENCODER_OPTION_BITRATE, (&raw mut info).cast());
        }
    }

    pub const fn fps(&self) -> u32 {
        self.fps
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use openh264::decoder::Decoder;
    use openh264::formats::YUVSource;

    use super::*;
    use crate::linux::picture::{Order, Raw as Image, Scaler};

    /// Imagem que muda inteira a cada quadro, como um jogo.
    fn scene((width, height): (u32, u32), index: u32) -> Vec<u8> {
        (0..height)
            .flat_map(|y| {
                (0..width).flat_map(move |x| {
                    let value = (x / 8 + index * 3) ^ (y / 8 + index);
                    [(value * 5) as u8, (value * 3 + x / 9) as u8, (y / 5 + index) as u8, 255]
                })
            })
            .collect()
    }

    #[test]
    fn what_goes_in_comes_out_and_the_rate_is_obeyed() {
        let size = (640, 360);
        let mut encoder = Encoder::new(size, 60, 2_000_000).unwrap();
        let mut decoder = Decoder::new().unwrap();
        let (mut planar, mut scaler) = (Planar::new(size), Scaler::default());
        let mut sums = [0_usize; 2];
        for index in 0..240 {
            let image = scene(size, index);
            let image = Image { data: &image, pitch: 640 * 4, size, order: Order::Bgrx };
            scaler.convert(image, None, &mut planar).unwrap();
            if index == 120 {
                encoder.set_bitrate(500_000);
                encoder.request_keyframe();
            }
            let data = encoder.encode(&planar).unwrap();
            // Completos: o primeiro e o pedido. Trazem o cabeçalho, de tipo 7.
            let is_key =
                data.windows(5).any(|bytes| bytes[..4] == [0, 0, 0, 1] && bytes[4] & 31 == 7);
            assert_eq!(is_key, index == 0 || index == 120, "{index}");
            let picture = decoder.decode(&data).unwrap().expect("nenhuma imagem saiu");
            assert_eq!(picture.dimensions(), (640, 360));
            if index % 120 >= 60 {
                sums[index as usize / 120] += data.len() * 8;
            }
        }
        println!("bits em um segundo: {sums:?}");
        assert!(sums[1] < sums[0] * 2 / 3, "{sums:?}");
    }

    /// `cargo test --release -p bandolargo-video speed -- --ignored --nocapture`
    #[test]
    #[ignore = "mede a velocidade deste computador"]
    fn speed_of_each_step() {
        for (size, bitrate) in
            [((1280, 720), 5_000_000), ((1920, 1080), 9_000_000), ((2560, 1440), 14_000_000)]
        {
            let source = (2560, 1440);
            let images: Vec<_> = (0..8).map(|index| scene(source, index)).collect();
            let mut encoder = Encoder::new(size, 60, bitrate).unwrap();
            let mut decoder = Decoder::new().unwrap();
            let (mut planar, mut scaler) = (Planar::new(size), Scaler::default());
            let mut pixels = vec![0; size.0 as usize * size.1 as usize * 4];
            let mut times = [0.0; 4];
            for index in 0..60 {
                let image = Image {
                    data: &images[index % 8],
                    pitch: source.0 as usize * 4,
                    size: source,
                    order: Order::Bgrx,
                };
                let mut start = Instant::now();
                let mut lap = |step: usize| {
                    times[step] += start.elapsed().as_secs_f64() * 1000.0 / 60.0;
                    start = Instant::now();
                };
                scaler.convert(image, None, &mut planar).unwrap();
                lap(0);
                let data = encoder.encode(&planar).unwrap();
                lap(1);
                let picture = decoder.decode(&data).unwrap().unwrap();
                lap(2);
                super::super::viewer::draw(&picture, &mut pixels).unwrap();
                lap(3);
            }
            println!("{size:?}: converter, codificar, decodificar e pintar: {times:.1?} ms");
        }
    }
}
