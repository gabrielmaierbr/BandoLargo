//! Ida e volta pelo Opus, como se a voz passasse pela rede.

use opus::{Application, Bitrate, Channels, Decoder, Encoder};

use crate::block::{Block, SAMPLE_RATE};

/// Maior pacote que cabe em um datagrama comum.
const MAX_PACKET: usize = 1_200;

pub struct Codec {
    encoder: Encoder,
    decoder: Decoder,
    packet: [u8; MAX_PACKET],
}

impl Codec {
    pub fn new(bitrate: i32) -> opus::Result<Self> {
        let mut encoder = Encoder::new(SAMPLE_RATE, Channels::Mono, Application::Voip)?;
        encoder.set_bitrate(Bitrate::Bits(bitrate))?;
        let decoder = Decoder::new(SAMPLE_RATE, Channels::Mono)?;
        Ok(Self { encoder, decoder, packet: [0; MAX_PACKET] })
    }

    /// Atraso próprio do codificador, em amostras.
    pub fn lookahead(&mut self) -> opus::Result<usize> {
        self.encoder.get_lookahead().map(|samples| usize::try_from(samples).unwrap_or(0))
    }

    /// Codifica e decodifica o quadro no lugar. Devolve o tamanho do pacote em bytes.
    pub fn round_trip(&mut self, block: &mut Block) -> opus::Result<usize> {
        let size = self.encoder.encode_float(block.samples(), &mut self.packet)?;
        let len = block.len;
        self.decoder.decode_float(&self.packet[..size], &mut block.samples[..len], false)?;
        Ok(size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn voice_tone_survives_with_small_packets() {
        let mut codec = Codec::new(64_000).unwrap();
        let (mut input, mut output, mut bytes) = (0.0, 0.0, 0);
        for frame in 0..50 {
            let mut block = Block { len: 480, ..Block::empty() };
            for (index, sample) in block.samples[..480].iter_mut().enumerate() {
                let time = (frame * 480 + index) as f32 / SAMPLE_RATE as f32;
                *sample = 0.3 * (std::f32::consts::TAU * 220.0 * time).sin();
            }
            let energy = |block: &Block| block.samples().iter().map(|s| s * s).sum::<f32>();
            let before = energy(&block);
            bytes += codec.round_trip(&mut block).unwrap();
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
}
