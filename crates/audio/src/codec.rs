//! Voz e som da tela em Opus.

use opus::{Application, Bitrate, Channels, Decoder, Encoder};

use crate::block::{Block, SAMPLE_RATE};

/// Maior pacote que cabe em um datagrama comum.
const MAX_PACKET: usize = 1_200;

pub struct VoiceEncoder {
    encoder: Encoder,
    packet: [u8; MAX_PACKET],
}

impl VoiceEncoder {
    /// Voz de uma pessoa, em um canal.
    pub fn new(bitrate: i32) -> opus::Result<Self> {
        Self::open(Channels::Mono, Application::Voip, bitrate)
    }

    /// Música e jogo, em dois canais. O [`Block`] leva as amostras intercaladas.
    pub fn stereo(bitrate: i32) -> opus::Result<Self> {
        Self::open(Channels::Stereo, Application::Audio, bitrate)
    }

    fn open(channels: Channels, kind: Application, bitrate: i32) -> opus::Result<Self> {
        let mut encoder = Encoder::new(SAMPLE_RATE, channels, kind)?;
        encoder.set_bitrate(Bitrate::Bits(bitrate))?;
        Ok(Self { encoder, packet: [0; MAX_PACKET] })
    }

    pub fn encode(&mut self, block: &Block) -> opus::Result<&[u8]> {
        let size = self.encoder.encode_float(block.samples(), &mut self.packet)?;
        Ok(&self.packet[..size])
    }
}

pub struct VoiceDecoder {
    decoder: Decoder,
    channels: usize,
}

impl VoiceDecoder {
    /// `channels` é 1 para voz e 2 para o som da tela.
    pub fn new(channels: usize) -> opus::Result<Self> {
        let kind = if channels == 2 { Channels::Stereo } else { Channels::Mono };
        Ok(Self { decoder: Decoder::new(SAMPLE_RATE, kind)?, channels })
    }

    /// Decodifica um pacote captado em `captured_at`.
    pub fn decode(&mut self, packet: &[u8], captured_at: u64) -> opus::Result<Block> {
        let mut block = Block { captured_at, ..Block::empty() };
        block.len = self.decoder.decode_float(packet, &mut block.samples, false)? * self.channels;
        Ok(block)
    }

    /// Disfarça um quadro perdido de `len` amostras por canal a partir dos anteriores.
    pub fn conceal(&mut self, len: usize, captured_at: u64) -> opus::Result<Block> {
        let mut block = Block { captured_at, ..Block::empty() };
        let samples = &mut block.samples[..len * self.channels];
        block.len = self.decoder.decode_float(&[], samples, false)? * self.channels;
        Ok(block)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lost_packet_is_replaced_by_same_duration() {
        let mut decoder = VoiceDecoder::new(1).unwrap();
        let block = decoder.conceal(480, 7).unwrap();
        assert_eq!((block.len, block.captured_at), (480, 7));
    }

    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn voice_tone_survives_with_small_packets() {
        let mut encoder = VoiceEncoder::new(64_000).unwrap();
        let mut decoder = VoiceDecoder::new(1).unwrap();
        let (mut input, mut output, mut bytes) = (0.0, 0.0, 0);
        for frame in 0..50 {
            let mut block = Block { len: 480, ..Block::empty() };
            for (index, sample) in block.samples[..480].iter_mut().enumerate() {
                let time = (frame * 480 + index) as f32 / SAMPLE_RATE as f32;
                *sample = 0.3 * (std::f32::consts::TAU * 220.0 * time).sin();
            }
            let energy = |block: &Block| block.samples().iter().map(|s| s * s).sum::<f32>();
            let before = energy(&block);
            let packet = encoder.encode(&block).unwrap();
            bytes += packet.len();
            let block = decoder.decode(packet, 0).unwrap();
            // Os primeiros quadros incluem a partida do codificador.
            if frame >= 5 {
                input += before;
                output += energy(&block);
            }
        }
        assert!((0.8..1.2).contains(&(output / input)), "{}", output / input);
        // 0,5 s a 64 kbps dão 4000 bytes.
        assert!(bytes < 5_000, "{bytes}");
    }

    #[test]
    fn stereo_keeps_the_sides_apart() {
        let mut encoder = VoiceEncoder::stereo(128_000).unwrap();
        let mut decoder = VoiceDecoder::new(2).unwrap();
        let mut sides = [0.0_f32; 2];
        for frame in 0..30_u16 {
            let mut block = Block { len: 960, ..Block::empty() };
            for (index, pair) in (0..480_u16).zip(block.samples.chunks_mut(2)) {
                let time = (f32::from(frame) * 480.0 + f32::from(index)) / 48_000.0;
                pair[0] = 0.4 * (std::f32::consts::TAU * 440.0 * time).sin();
            }
            let heard = decoder.decode(encoder.encode(&block).unwrap(), 0).unwrap();
            assert_eq!(heard.len, 960);
            for pair in heard.samples().chunks(2) {
                sides[0] += pair[0] * pair[0];
                sides[1] += pair[1] * pair[1];
            }
        }
        assert!(sides[0] > 100.0 * sides[1], "{sides:?}");
        assert_eq!(decoder.conceal(480, 0).unwrap().len, 960);
    }
}
