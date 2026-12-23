//! Pedaços de áudio de duração fixa, com o instante em que foram captados.

pub const SAMPLE_RATE: u32 = 48_000;
/// Um canal com 20 ms em 48 kHz, ou dois com 10 ms.
pub const MAX_SAMPLES: usize = 960;
/// Canais de um microfone. Os que passarem disto são ignorados.
const MAX_CHANNELS: usize = 8;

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

    pub fn scale(&mut self, by: f32) {
        for sample in &mut self.samples[..self.len] {
            *sample *= by;
        }
    }
}

pub fn samples_to_nanos(samples: usize) -> u64 {
    samples as u64 * 1_000_000_000 / u64::from(SAMPLE_RATE)
}

/// Junta o áudio do microfone, em mono, até completar um quadro.
pub struct Framer {
    frame_len: usize,
    block: Block,
    /// Força de cada canal, que sobe na hora e desce em alguns segundos.
    strength: [f32; MAX_CHANNELS],
}

impl Framer {
    pub fn new(frame_len: usize) -> Self {
        assert!(frame_len <= MAX_SAMPLES);
        Self { frame_len, block: Block::empty(), strength: [0.0; MAX_CHANNELS] }
    }

    /// Canais que trazem a voz, e por quanto multiplicar a soma deles.
    ///
    /// Muitos aparelhos de dois canais usam um só. A média com o vazio cortaria a voz ao meio.
    #[allow(clippy::cast_precision_loss)]
    fn used(&mut self, data: &[f32], channels: usize) -> ([bool; MAX_CHANNELS], f32) {
        let frames = (data.len() / channels).max(1) as f32;
        let known = channels.min(MAX_CHANNELS);
        // Meia-vida de uns três segundos, qualquer que seja o tamanho da entrega.
        let decay = 0.5_f32.powf(frames / SAMPLE_RATE as f32 / 3.0);
        for (index, strength) in self.strength[..known].iter_mut().enumerate() {
            let energy = data.iter().skip(index).step_by(channels).map(|s| s * s).sum::<f32>();
            *strength = (*strength * decay).max(energy / frames);
        }
        let most = self.strength[..known].iter().copied().fold(0.0, f32::max);
        let mut used = [false; MAX_CHANNELS];
        for (used, strength) in used.iter_mut().zip(&self.strength[..known]) {
            // Vinte decibéis abaixo do mais forte já não é a mesma voz.
            *used = *strength * 100.0 >= most;
        }
        let count = used.iter().filter(|used| **used).count();
        (used, 1.0 / count.max(1) as f32)
    }

    /// `captured_at` é o instante da primeira amostra de `data`.
    pub fn push(
        &mut self,
        data: &[f32],
        channels: usize,
        captured_at: u64,
        mut on_block: impl FnMut(Block),
    ) {
        let (used, scale) = self.used(data, channels);
        for (index, frame) in data.chunks_exact(channels).enumerate() {
            if self.block.len == 0 {
                self.block.captured_at = captured_at + samples_to_nanos(index);
            }
            let sum: f32 = frame.iter().zip(used).filter(|(_, used)| *used).map(|(s, _)| s).sum();
            self.block.samples[self.block.len] = sum * scale;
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
    fn empty_channel_does_not_halve_the_voice() {
        let mut framer = Framer::new(480);
        let one_side: Vec<f32> = [0.4, 0.0].repeat(480);
        let mut voice = Vec::new();
        framer.push(&one_side, 2, 0, |block| voice.extend_from_slice(block.samples()));
        assert!(voice.iter().all(|sample| (sample - 0.4).abs() < 1e-6));
        // Nos dois lados, a mesma voz continua igual.
        let mut framer = Framer::new(480);
        let mut both = Vec::new();
        framer.push(&[0.4; 960], 2, 0, |block| both.extend_from_slice(block.samples()));
        assert!(both.iter().all(|sample| (sample - 0.4).abs() < 1e-6));
    }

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
