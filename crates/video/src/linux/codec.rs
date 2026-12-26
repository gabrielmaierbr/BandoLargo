//! H.264 na placa de vídeo, se houver uma que codifique, ou no processador.
#![allow(unsafe_code)] // Ajustes que a biblioteca só oferece pela interface original.

use openh264::OpenH264API;
use openh264::decoder::Decoder;
use openh264::encoder::{
    BitRate, Complexity, Encoder as Raw, EncoderConfig, FrameRate, IntraFramePeriod,
    RateControlMode, SpsPpsStrategy, UsageType, VuiConfig,
};
use openh264::formats::YUVSource;

use super::card::{self, Card};
use super::picture::Planar;
use crate::{Device, Result};

/// Codifica onde der. Uma placa que falha no meio dá lugar ao processador, e o vídeo continua.
pub struct Encoder {
    way: Way,
    size: (u32, u32),
    fps: u32,
    bitrate: u32,
    /// Quantos quadros a placa já deixou de mandar no começo, ou [`PROVEN`].
    proof: u32,
}

/// A placa já mandou um quadro que abre.
const PROVEN: u32 = 30;

enum Way {
    Card {
        card: Box<dyn Card>,
        /// A imagem do jeito que a placa pede.
        picture: Vec<u8>,
        needs_whole: bool,
    },
    Processor(Box<Processor>),
}

impl Encoder {
    pub fn new(size: (u32, u32), fps: u32, bitrate: u32, device: &Device) -> Result<Self> {
        let card = if *device == Device::Processor { None } else { card::open(size, fps, bitrate) };
        Self::with(card, size, fps, bitrate)
    }

    fn with(card: Option<Box<dyn Card>>, size: (u32, u32), fps: u32, bitrate: u32) -> Result<Self> {
        let way = match card {
            Some(card) => Way::Card { card, picture: Vec::new(), needs_whole: true },
            None => Way::Processor(Box::new(Processor::new(fps, bitrate)?)),
        };
        Ok(Self { way, size, fps, bitrate, proof: 0 })
    }

    pub fn encode(&mut self, planar: &Planar) -> Result<Vec<u8>> {
        if planar.size() != self.size {
            return Err("a imagem mudou de tamanho".into());
        }
        let is_first = self.proof < PROVEN;
        let Way::Card { card, picture, needs_whole } = &mut self.way else {
            return self.on_processor(planar);
        };
        planar.nv12(picture);
        let done = card.encode(picture, *needs_whole);
        let done = done.and_then(|data| match is_first {
            // Antes de confiar na placa: o que ela fez precisa abrir do outro lado.
            // Pode deixar algum de lado, mas não todos.
            true if data.is_empty() && self.proof < PROVEN - 1 => Ok(data),
            true => opens(&data, self.size).map(|()| data),
            false => Ok(data),
        });
        match done {
            Ok(data) => {
                self.proof = if data.is_empty() { self.proof + 1 } else { PROVEN };
                // Um quadro que ela deixou de lado não conta como o completo.
                *needs_whole &= data.is_empty();
                Ok(data)
            }
            Err(_) => {
                self.way = Way::Processor(Box::new(Processor::new(self.fps, self.bitrate)?));
                self.on_processor(planar)
            }
        }
    }

    fn on_processor(&mut self, planar: &Planar) -> Result<Vec<u8>> {
        match &mut self.way {
            Way::Processor(processor) => processor.encode(planar),
            Way::Card { .. } => Err("o codificador mudou no meio".into()),
        }
    }

    pub fn request_keyframe(&mut self) {
        match &mut self.way {
            Way::Card { needs_whole, .. } => *needs_whole = true,
            Way::Processor(processor) => processor.request_keyframe(),
        }
    }

    pub fn set_bitrate(&mut self, bitrate: u32) {
        self.bitrate = bitrate;
        match &mut self.way {
            // Uma recusa mantém a taxa anterior.
            Way::Card { card, .. } => _ = card.set_bitrate(bitrate),
            Way::Processor(processor) => processor.set_bitrate(bitrate),
        }
    }
}

/// O primeiro quadro é completo, traz os cabeçalhos e tem o tamanho certo.
fn opens(data: &[u8], size: (u32, u32)) -> Result<()> {
    let has = |wanted: u8| {
        data.windows(4).any(|bytes| bytes[..3] == [0, 0, 1] && bytes[3] & 31 == wanted)
    };
    if ![7, 8, 5].into_iter().all(has) {
        return Err("a placa não mandou um quadro completo".into());
    }
    let mut decoder = Decoder::new()?;
    let known = decoder.decode(data)?.map(|picture| picture.dimensions());
    // Alguns só saem quando o seguinte entra: aí basta não haver erro.
    let wanted = (size.0 as usize, size.1 as usize);
    if known.is_some_and(|known| known != wanted) {
        return Err("a placa mudou o tamanho do vídeo".into());
    }
    Ok(())
}

struct Processor {
    raw: Raw,
    is_first: bool,
}

impl Processor {
    fn new(fps: u32, bitrate: u32) -> Result<Self> {
        let config = EncoderConfig::new()
            .bitrate(BitRate::from_bps(bitrate))
            .max_frame_rate(FrameRate::from_hz(fps as f32))
            .rate_control_mode(RateControlMode::Bitrate)
            .usage_type(UsageType::CameraVideoRealTime)
            // Mais rápido, menos qualidade: o jogo precisa do processador.
            .complexity(Complexity::Low)
            .sps_pps_strategy(SpsPpsStrategy::ConstantId)
            // Quadros completos só quando alguém pede: eles são enormes e enchem a conexão.
            .intra_frame_period(IntraFramePeriod::from_num_frames(0))
            .skip_frames(false)
            .scene_change_detect(false)
            .adaptive_quantization(false)
            .background_detection(true)
            .vui(VuiConfig::bt709());
        let raw = Raw::with_api_config(OpenH264API::from_source(), config)?;
        Ok(Self { raw, is_first: true })
    }

    fn encode(&mut self, picture: &Planar) -> Result<Vec<u8>> {
        let data = self.raw.encode(picture)?.to_vec();
        self.is_first = false;
        Ok(data)
    }

    fn request_keyframe(&mut self) {
        // O primeiro quadro já sai completo, e antes dele não há a quem pedir.
        if !self.is_first {
            self.raw.force_intra_frame();
        }
    }

    fn set_bitrate(&mut self, bitrate: u32) {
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
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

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
        let mut encoder = Encoder::new(size, 60, 2_000_000, &Device::Processor).unwrap();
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

    /// Uma placa de mentira: o processador faz o trabalho dela, até a hora de falhar.
    struct Fake {
        inside: Processor,
        size: (u32, u32),
        /// Quantos quadros ainda saem.
        left: u32,
        whole: Vec<bool>,
        is_wrong: bool,
    }

    impl Fake {
        fn boxed(size: (u32, u32), left: u32, is_wrong: bool) -> Option<Box<dyn Card>> {
            let inside = Processor::new(60, 1_000_000).unwrap();
            Some(Box::new(Self { inside, size, left, whole: Vec::new(), is_wrong }))
        }
    }

    impl Card for Fake {
        fn encode(&mut self, nv12: &[u8], is_whole: bool) -> Result<Vec<u8>> {
            let (width, height) = (self.size.0 as usize, self.size.1 as usize);
            assert_eq!(nv12.len(), width * height * 3 / 2);
            if self.left == 0 {
                return Err("a placa sumiu".into());
            }
            self.left -= 1;
            self.whole.push(is_whole);
            assert_eq!(is_whole, self.whole.len() == 1 || self.whole.len() == 4);
            if self.is_wrong {
                return Ok(vec![0, 0, 0, 1, 0x65, 1, 2, 3]);
            }
            if is_whole {
                self.inside.request_keyframe();
            }
            let mut planar = Planar::new(self.size);
            planar.fill(nv12);
            self.inside.encode(&planar)
        }

        fn set_bitrate(&mut self, bitrate: u32) -> Result<()> {
            self.inside.set_bitrate(bitrate);
            Ok(())
        }
    }

    /// Quem assiste não percebe a troca: o vídeo continua, com um quadro completo no meio.
    #[test]
    fn a_card_that_fails_gives_way_to_the_processor() {
        let size = (320, 180);
        for (left, is_wrong) in [(6, false), (0, false), (6, true)] {
            let card = Fake::boxed(size, left, is_wrong);
            let mut encoder = Encoder::with(card, size, 60, 1_000_000).unwrap();
            let mut decoder = Decoder::new().unwrap();
            let (mut planar, mut scaler) = (Planar::new(size), Scaler::default());
            for index in 0..10 {
                let image = scene(size, index);
                let image = Image { data: &image, pitch: 320 * 4, size, order: Order::Bgrx };
                scaler.convert(image, None, &mut planar).unwrap();
                if index == 3 {
                    encoder.request_keyframe();
                }
                let data = encoder.encode(&planar).unwrap();
                let picture = decoder.decode(&data).unwrap().expect("nenhuma imagem saiu");
                assert_eq!(picture.dimensions(), (320, 180));
            }
            assert!(matches!(encoder.way, Way::Processor(_)));
        }
    }

    /// A placa deste computador, se houver uma: o que sai dela abre, e a taxa é obedecida.
    /// `cargo test --release -p nekoyobu-video the_card -- --ignored --nocapture`
    #[test]
    #[ignore = "usa a placa de vídeo deste computador"]
    fn the_card_of_this_computer() {
        let (size, fps) = ((1280, 720), 60);
        let card = card::open(size, fps, 8_000_000);
        println!("há uma placa que codifica: {}", card.is_some());
        // O mesmo caminho do sistema, também nas máquinas do GitHub, que podem não ter a placa.
        #[cfg(target_os = "macos")]
        let card = card.or_else(|| {
            let coder = nekoyobu_mac::Coder::new(size, fps, 8_000_000, false).unwrap();
            Some(Box::new(coder))
        });
        let Some(card) = card else {
            println!("nenhuma placa que codifique");
            return;
        };
        let mut encoder = Encoder::with(Some(card), size, fps, 8_000_000).unwrap();
        let mut decoder = Decoder::new().unwrap();
        let (mut planar, mut scaler) = (Planar::new(size), Scaler::default());
        let (mut sums, mut shown, mut spent) = ([0_usize; 2], 0, 0.0);
        for index in 0..240 {
            let image = scene(size, index);
            let image = Image { data: &image, pitch: 1280 * 4, size, order: Order::Bgrx };
            scaler.convert(image, None, &mut planar).unwrap();
            if index == 120 {
                encoder.set_bitrate(3_000_000);
                encoder.request_keyframe();
            }
            let start = Instant::now();
            let data = encoder.encode(&planar).unwrap();
            spent += start.elapsed().as_secs_f64() * 1000.0 / 240.0;
            assert!(matches!(encoder.way, Way::Card { .. }), "a placa desistiu em {index}");
            shown += u32::from(decoder.decode(&data).unwrap().is_some());
            if index % 120 >= 60 {
                sums[index as usize / 120] += data.len() * 8;
            }
        }
        println!("{spent:.1} ms por quadro, {shown} vistos, bits em um segundo: {sums:?}");
        // Alguns quadros podem ficar de lado para a taxa caber.
        assert!(shown > 160 && sums[1] < sums[0] * 2 / 3);
    }

    /// `cargo test --release -p nekoyobu-video speed -- --ignored --nocapture`
    #[test]
    #[ignore = "mede a velocidade deste computador"]
    fn speed_of_each_step() {
        for (size, bitrate) in
            [((1280, 720), 5_000_000), ((1920, 1080), 9_000_000), ((2560, 1440), 14_000_000)]
        {
            let source = (2560, 1440);
            let images: Vec<_> = (0..8).map(|index| scene(source, index)).collect();
            let mut encoder = Encoder::new(size, 60, bitrate, &Device::Processor).unwrap();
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
