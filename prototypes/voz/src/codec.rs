//! Ida e volta pelo Opus, como se a voz passasse pela rede.

use opus::{Application, Bitrate, Channels, Decoder, Encoder};

use crate::block::{Block, SAMPLE_RATE};

pub use opus::Result as OpusResult;

/// Maior pacote que cabe em um datagrama comum.
const MAX_PACKET: usize = 1_200;

pub struct VoiceEncoder {
    encoder: Encoder,
    packet: [u8; MAX_PACKET],
}

impl VoiceEncoder {
    pub fn new(bitrate: i32) -> opus::Result<Self> {
        let mut encoder = Encoder::new(SAMPLE_RATE, Channels::Mono, Application::Voip)?;
        encoder.set_bitrate(Bitrate::Bits(bitrate))?;
        Ok(Self { encoder, packet: [0; MAX_PACKET] })
    }

    pub fn encode(&mut self, block: &Block) -> opus::Result<&[u8]> {
        let size = self.encoder.encode_float(block.samples(), &mut self.packet)?;
        Ok(&self.packet[..size])
    }
}

pub struct VoiceDecoder(Decoder);

impl VoiceDecoder {
    pub fn new() -> opus::Result<Self> {
        Decoder::new(SAMPLE_RATE, Channels::Mono).map(Self)
    }

    /// Decodifica um pacote captado em `captured_at`.
    pub fn decode(&mut self, packet: &[u8], captured_at: u64) -> opus::Result<Block> {
        let mut block = Block { captured_at, ..Block::empty() };
        block.len = self.0.decode_float(packet, &mut block.samples, false)?;
        Ok(block)
    }

    /// Disfarça um quadro perdido de `len` amostras a partir dos anteriores.
    pub fn conceal(&mut self, len: usize, captured_at: u64) -> opus::Result<Block> {
        let mut block = Block { captured_at, ..Block::empty() };
        block.len = self.0.decode_float(&[], &mut block.samples[..len], false)?;
        Ok(block)
    }
}

pub struct Codec {
    encoder: VoiceEncoder,
    decoder: VoiceDecoder,
}

impl Codec {
    pub fn new(bitrate: i32) -> opus::Result<Self> {
        Ok(Self { encoder: VoiceEncoder::new(bitrate)?, decoder: VoiceDecoder::new()? })
    }

    /// Atraso próprio do codificador, em amostras.
    pub fn lookahead(&mut self) -> opus::Result<usize> {
        self.encoder.encoder.get_lookahead().map(|samples| usize::try_from(samples).unwrap_or(0))
    }

    /// Codifica e decodifica o quadro no lugar. Devolve o tamanho do pacote em bytes.
    pub fn round_trip(&mut self, block: &mut Block) -> opus::Result<usize> {
        let packet = self.encoder.encode(block)?;
        *block = self.decoder.decode(packet, block.captured_at)?;
        Ok(packet.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lost_packet_is_replaced_by_same_duration() {
        let mut decoder = VoiceDecoder::new().unwrap();
        let block = decoder.conceal(480, 7).unwrap();
        assert_eq!((block.len, block.captured_at), (480, 7));
    }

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
