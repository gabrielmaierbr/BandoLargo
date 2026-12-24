//! Voz e som da tela em Opus.

use opus::{Application, Bitrate, Channels, Decoder, Encoder};

use crate::block::{Block, SAMPLE_RATE};
use crate::outside::{Heard, Stream};

/// Maior pacote que cabe em um datagrama comum.
const MAX_PACKET: usize = 1_200;

pub struct VoiceEncoder {
    encoder: Encoder,
    packet: [u8; MAX_PACKET],
}

impl VoiceEncoder {
    /// Voz de uma pessoa, em um canal.
    ///
    /// Todos os pacotes saem do mesmo tamanho. Se variassem com o que se fala, quem espia a rede
    /// poderia adivinhar palavras só pelos tamanhos, mesmo sem abrir a cifra.
    pub fn new(bitrate: i32) -> opus::Result<Self> {
        let mut voice = Self::open(Channels::Mono, Application::Voip, bitrate)?;
        voice.encoder.set_vbr(false)?;
        Ok(voice)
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
    /// Abre o pacote do lado de fora. Ver [`crate::outside`].
    outside: Option<Stream>,
    /// O mesmo aqui dentro, para onde o sistema não deixa.
    decoder: Option<Decoder>,
    channels: usize,
}

/// Quem abriu o pacote pode estar tomado, e um valor estranho estragaria a mistura de todos.
fn tame(block: &mut Block) {
    for sample in &mut block.samples[..block.len] {
        *sample = if sample.is_finite() { sample.clamp(-1.0, 1.0) } else { 0.0 };
    }
}

impl VoiceDecoder {
    /// `channels` é 1 para voz e 2 para o som da tela.
    pub fn new(channels: usize) -> opus::Result<Self> {
        let mut made = Self { outside: Stream::new(channels), decoder: None, channels };
        if made.outside.is_none() {
            made.inside()?;
        }
        Ok(made)
    }

    fn inside(&mut self) -> opus::Result<&mut Decoder> {
        let kind = if self.channels == 2 { Channels::Stereo } else { Channels::Mono };
        match &mut self.decoder {
            Some(decoder) => Ok(decoder),
            none => Ok(none.insert(Decoder::new(SAMPLE_RATE, kind)?)),
        }
    }

    /// Decodifica um pacote captado em `captured_at`.
    pub fn decode(&mut self, packet: &[u8], captured_at: u64) -> opus::Result<Block> {
        let heard = self.outside.as_mut().map(|it| it.decode(packet, captured_at));
        let mut block = match heard.unwrap_or(Heard::Inside) {
            Heard::Sound(block) => block,
            Heard::Nothing => Block { captured_at, ..Block::empty() },
            Heard::Inside => {
                let mut block = Block { captured_at, ..Block::empty() };
                let len = self.inside()?.decode_float(packet, &mut block.samples, false)?;
                block.len = len * self.channels;
                block
            }
        };
        tame(&mut block);
        Ok(block)
    }

    /// Disfarça um quadro perdido de `len` amostras por canal a partir dos anteriores.
    pub fn conceal(&mut self, len: usize, captured_at: u64) -> opus::Result<Block> {
        let heard = self.outside.as_mut().map(|it| it.conceal(len, captured_at));
        let mut block = match heard.unwrap_or(Heard::Inside) {
            Heard::Sound(block) => block,
            Heard::Nothing => Block { captured_at, ..Block::empty() },
            Heard::Inside => {
                let mut block = Block { captured_at, ..Block::empty() };
                let samples = &mut block.samples[..len * self.channels];
                let len = self.inside()?.decode_float(&[], samples, false)?;
                block.len = len * self.channels;
                block
            }
        };
        tame(&mut block);
        Ok(block)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Silêncio, fala e chiado saem do mesmo tamanho, e lixo no lugar de um pacote não faz mal.
    #[test]
    fn sizes_tell_nothing_and_garbage_is_harmless() {
        let mut encoder = VoiceEncoder::new(64_000).unwrap();
        let mut seed = 7_u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f32::from_bits(0x3f80_0000 | (seed >> 9)) - 1.5
        };
        let mut sizes = std::collections::HashSet::new();
        for frame in 0..300 {
            let mut block = Block { len: 480, ..Block::empty() };
            for (at, sample) in block.samples[..480].iter_mut().enumerate() {
                #[allow(clippy::cast_precision_loss)]
                let time = (frame * 480 + at) as f32 / 48_000.0;
                *sample = match frame / 100 {
                    0 => 0.0,
                    1 => 0.4 * (time * 900.0).sin() * (time * 20.0).sin(),
                    _ => 0.8 * noise(),
                };
            }
            sizes.insert(encoder.encode(&block).unwrap().len());
        }
        assert_eq!(sizes.len(), 1, "{sizes:?}");
        let mut decoder = VoiceDecoder::new(1).unwrap();
        for len in (0..1_400_usize).step_by(7) {
            let packet: Vec<_> = (0..len).map(|_| noise().to_bits().to_le_bytes()[1]).collect();
            if let Ok(block) = decoder.decode(&packet, 0) {
                assert!(block.len <= block.samples.len());
                assert!(block.samples().iter().all(|sample| sample.abs() <= 1.0));
            }
        }
    }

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
