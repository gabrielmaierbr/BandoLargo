//! Deixa a voz em um volume bom antes de enviar.
//!
//! Muitos microfones entregam a voz 20 dB abaixo do ideal, mesmo no máximo do Windows. O ganho
//! automático a traz para o mesmo volume em qualquer aparelho. Ele aprende só com a fala: no
//! silêncio, recua, para o chiado do ambiente não crescer junto.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::block::Block;
use crate::player::Volume;

/// Volume da fala depois do ajuste, em decibéis.
const TARGET: f32 = -18.0;
const MOST: f32 = 24.0;
const LEAST: f32 = -12.0;
/// Quanto o ganho muda por quadro de 10 ms. Desce rápido, para um grito não estourar.
const RISE: f32 = 0.1;
const FALL: f32 = 0.5;
/// A fala fica acima do ruído do ambiente por esta diferença.
const ABOVE_NOISE: f32 = 9.0;
/// Abaixo disto nunca é fala.
const QUIETEST_SPEECH: f32 = -55.0;
/// O ruído entre as frases não passa disto.
const NOISE_LIMIT: f32 = -52.0;
/// Quadros até começar a recuar, e quanto recua em cada um. Fim de palavra não é cortado.
const HOLD: u32 = 30;
const RELEASE: f32 = 0.03;

/// Ajustes da pessoa, mudados a qualquer momento.
#[derive(Debug, Clone)]
pub(crate) struct Settings {
    pub volume: Volume,
    pub automatic: Arc<AtomicBool>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { volume: Volume::default(), automatic: Arc::new(AtomicBool::new(true)) }
    }
}

pub(crate) struct Leveler {
    settings: Settings,
    /// Ruído do ambiente, em decibéis.
    noise: f32,
    /// Volume da fala, quando já ouviu alguma.
    speech: Option<f32>,
    gain: f32,
    /// Quadros desde a última fala.
    quiet: u32,
    /// Quanto já recuou: 0 na fala, 1 no silêncio.
    closed: f32,
    /// Multiplicador no fim do quadro anterior.
    applied: f32,
}

fn decibels(samples: &[f32]) -> f32 {
    #[allow(clippy::cast_precision_loss)]
    let power = samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32;
    10.0 * power.max(1e-9).log10()
}

/// Volume acima do máximo vira compressão suave, em vez de estalo.
pub(crate) fn soften(sample: f32) -> f32 {
    const KNEE: f32 = 0.8;
    let size = sample.abs();
    if size <= KNEE {
        return sample;
    }
    sample.signum() * (KNEE + (1.0 - KNEE) * ((size - KNEE) / (1.0 - KNEE)).tanh())
}

impl Leveler {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            noise: -60.0,
            speech: None,
            gain: 0.0,
            quiet: HOLD,
            closed: 1.0,
            applied: 1.0,
        }
    }

    pub fn process(&mut self, block: &mut Block) {
        let automatic = if self.settings.automatic.load(Ordering::Relaxed) {
            10.0_f32.powf(self.learn(decibels(block.samples())) / 20.0)
        } else {
            1.0
        };
        let wanted = automatic * self.settings.volume.get();
        #[allow(clippy::cast_precision_loss)]
        let step = (wanted - self.applied) / block.len.max(1) as f32;
        let len = block.len;
        for sample in &mut block.samples[..len] {
            // Aos poucos dentro do quadro: um degrau faria um clique.
            self.applied += step;
            *sample = soften(*sample * self.applied);
        }
        self.applied = wanted;
    }

    /// Ganho para este quadro, em decibéis.
    fn learn(&mut self, level: f32) -> f32 {
        let is_speech = level > (self.noise + ABOVE_NOISE).max(QUIETEST_SPEECH);
        // O ruído desce logo e sobe devagar, para a própria fala não virar “ambiente”.
        self.noise += if level < self.noise { (level - self.noise) * 0.1 } else { 0.01 };
        if is_speech {
            let speech = self.speech.get_or_insert(level);
            let speed = if level > *speech { 0.1 } else { 0.01 };
            *speech += (level - *speech) * speed;
            let wanted = (TARGET - *speech).clamp(LEAST, MOST);
            self.gain += (wanted - self.gain).clamp(-FALL, RISE);
            (self.quiet, self.closed) = (0, 0.0);
        } else {
            self.quiet += 1;
            if self.quiet > HOLD {
                self.closed = (self.closed + RELEASE).min(1.0);
            }
        }
        let resting = self.gain.min((NOISE_LIMIT - self.noise).max(0.0));
        self.gain + (resting - self.gain) * self.closed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tom na altura da voz, com este volume em decibéis.
    fn tone(level: f32) -> Block {
        let peak = 10.0_f32.powf(level / 20.0) * std::f32::consts::SQRT_2;
        let mut block = Block { len: 480, ..Block::empty() };
        for (index, sample) in (0_u16..).zip(&mut block.samples[..480]) {
            *sample = peak * (std::f32::consts::TAU * 200.0 * f32::from(index) / 48_000.0).sin();
        }
        block
    }

    /// Volume no fim de `frames` quadros iguais.
    fn after(leveler: &mut Leveler, level: f32, frames: usize) -> f32 {
        let mut last = 0.0;
        for _ in 0..frames {
            let mut block = tone(level);
            leveler.process(&mut block);
            last = decibels(block.samples());
        }
        last
    }

    #[test]
    fn quiet_and_loud_microphones_end_up_alike() {
        for microphone in [-40.0, -30.0, -18.0, -8.0] {
            let mut leveler = Leveler::new(Settings::default());
            after(&mut leveler, -65.0, 100);
            let voice = after(&mut leveler, microphone, 300);
            assert!((voice - TARGET).abs() < 2.0, "{microphone} dB virou {voice}");
        }
    }

    #[test]
    fn room_noise_does_not_grow_between_sentences() {
        let mut leveler = Leveler::new(Settings::default());
        after(&mut leveler, -57.0, 300);
        after(&mut leveler, -38.0, 300);
        // O fim da palavra passa inteiro, e só depois recua.
        assert!(after(&mut leveler, -57.0, 10) > -40.0);
        let noise = after(&mut leveler, -57.0, 200);
        assert!(noise < NOISE_LIMIT + 1.0, "{noise}");
        // A próxima frase já começa no volume certo.
        let voice = after(&mut leveler, -38.0, 2);
        assert!((voice - TARGET).abs() < 3.0, "{voice}");
    }

    #[test]
    fn manual_volume_alone_multiplies_and_never_clips() {
        let settings = Settings::default();
        settings.automatic.store(false, Ordering::Relaxed);
        let mut leveler = Leveler::new(settings.clone());
        assert!((after(&mut leveler, -40.0, 5) + 40.0).abs() < 0.1);
        settings.volume.set_percent(200);
        assert!((after(&mut leveler, -40.0, 5) + 28.0).abs() < 0.1);
        settings.volume.set_percent(0);
        assert!(after(&mut leveler, -40.0, 5) < -80.0);
        settings.volume.set_percent(200);
        let mut loud = tone(-3.0);
        leveler.process(&mut loud);
        leveler.process(&mut loud);
        assert!(loud.samples().iter().all(|sample| sample.abs() <= 1.0));
        assert_eq!((soften(0.5), soften(-0.5)), (0.5, -0.5));
    }
}
