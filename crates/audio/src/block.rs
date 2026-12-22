//! Pedaços de áudio de duração fixa, com o instante em que foram captados.

pub const SAMPLE_RATE: u32 = 48_000;
/// Um canal com 20 ms em 48 kHz, ou dois com 10 ms.
pub const MAX_SAMPLES: usize = 960;

/// Quadro de voz, em mono, ou do som da tela, com os dois lados intercalados. Tamanho fixo,
/// para trafegar entre threads sem alocar.
#[derive(Debug, Clone, Copy)]
pub struct Block {
    /// Instante da primeira amostra, em nanossegundos do relógio de áudio.
    pub captured_at: u64,
    pub len: usize,
    pub samples: [f32; MAX_SAMPLES],
}

impl Block {
    pub const fn empty() -> Self {
        Self { captured_at: 0, len: 0, samples: [0.0; MAX_SAMPLES] }
    }

    pub fn samples(&self) -> &[f32] {
        &self.samples[..self.len]
    }
}

pub fn samples_to_nanos(samples: usize) -> u64 {
    samples as u64 * 1_000_000_000 / u64::from(SAMPLE_RATE)
}

/// Junta o áudio do microfone, em mono, até completar um quadro.
pub struct Framer {
    frame_len: usize,
    block: Block,
}

impl Framer {
    pub fn new(frame_len: usize) -> Self {
        assert!(frame_len <= MAX_SAMPLES);
        Self { frame_len, block: Block::empty() }
    }

    /// `captured_at` é o instante da primeira amostra de `data`.
    pub fn push(
        &mut self,
        data: &[f32],
        channels: usize,
        captured_at: u64,
        mut on_block: impl FnMut(Block),
    ) {
        #[allow(clippy::cast_precision_loss)]
        let scale = 1.0 / channels as f32;
        for (index, frame) in data.chunks_exact(channels).enumerate() {
            if self.block.len == 0 {
                self.block.captured_at = captured_at + samples_to_nanos(index);
            }
            self.block.samples[self.block.len] = frame.iter().sum::<f32>() * scale;
            self.block.len += 1;
            if self.block.len == self.frame_len {
                on_block(self.block);
                self.block.len = 0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_keep_capture_time_across_callbacks() {
        let mut framer = Framer::new(480);
        let mut blocks = Vec::new();
        // Duas entregas de 360 amostras estéreo formam um quadro e meio.
        framer.push(&[0.5; 720], 2, 1_000_000, |block| blocks.push(block));
        assert!(blocks.is_empty());
        framer.push(&[0.5; 720], 2, 8_500_000, |block| blocks.push(block));
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].captured_at, 1_000_000);
        assert!(blocks[0].samples().iter().all(|sample| (sample - 0.5).abs() < 1e-6));
        framer.push(&[0.5; 480], 2, 16_000_000, |block| blocks.push(block));
        // O segundo quadro começou 120 amostras (2,5 ms) depois da segunda entrega.
        assert_eq!(blocks[1].captured_at, 11_000_000);
    }
}
