//! Deixa a voz em um volume bom antes de enviar.
//!
//! Muitos microfones entregam a voz 20 dB abaixo do ideal, mesmo no máximo do Windows. O ganho
//! automático a traz para o mesmo volume em qualquer aparelho. O mesmo ajuste serve a quem ouve.
//!
//! Ele aprende só com a voz da pessoa. Uma rede neural diz a chance de haver voz, e o que soa muito
//! abaixo do normal dela, como uma TV ao fundo, não conta. Fora da fala, nada é reforçado.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use nnnoiseless::DenoiseState;

use crate::block::Block;
use crate::engine::FRAME;
use crate::player::Volume;

/// A rede trabalha na escala de 16 bits.
const SCALE: f32 = 32_768.0;
/// Volume da fala depois do ajuste, em decibéis.
const TARGET: f32 = -18.0;
const MOST: f32 = 24.0;
const LEAST: f32 = -12.0;
/// Quanto o ganho muda por quadro de 10 ms. Desce rápido, para um grito não estourar.
const RISE: f32 = 0.1;
const FALL: f32 = 0.5;
/// Chance de voz que conta como fala.
const VOICE: f32 = 0.7;
/// Abaixo disto nunca é fala.
const QUIETEST_SPEECH: f32 = -55.0;
/// Mais baixo que o normal da pessoa por esta diferença, não é ela falando.
const NEAR: f32 = 12.0;
/// Quanto o normal dela desce por quadro com vozes distantes: 0,4 dB por segundo.
const DRIFT: f32 = 0.004;
/// E 2 dB por segundo quando só se ouve isso há tempo: ela se afastou, ou outro programa baixou o
/// microfone. Também no começo, em que o normal ainda pode ter saído de um grito.
const LOST: f32 = 0.02;
const FAR: u32 = 1000;
/// Quadros de fala até o normal valer de verdade, e quantos o ensinam depressa.
const SETTLED: u32 = 500;
const FIRST: u32 = 50;
/// Quanto o normal sobe por quadro, no máximo. Uma risada de alguns segundos não vira o normal:
/// depois dela, a voz de sempre soaria distante, e ficaria baixa por meio minuto.
const LOUDER: f32 = 0.02;
const SHOUTING: f32 = 0.01;
/// Nenhum quadro sai mais alto que o normal por mais que isto.
const LOUDEST: f32 = 9.0;
/// O que não é fala não é reforçado acima disto.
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
    listener: Option<Box<DenoiseState<'static>>>,
    /// Volume da fala, quando já ouviu alguma.
    speech: Option<f32>,
    /// O mesmo, em um prazo longo: voltar a ele não é gritar.
    usual: f32,
    /// Quadros de fala já ouvidos, e os seguidos em que ela soou distante.
    heard: u32,
    far: u32,
    gain: f32,
    /// Quadros desde a última fala.
    quiet: u32,
    /// Quanto já recuou: 0 na fala, 1 no silêncio.
    closed: f32,
    /// Multiplicador no fim do quadro anterior.
    applied: f32,
}

pub(crate) fn decibels(samples: &[f32]) -> f32 {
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
            listener: None,
            speech: None,
            usual: 0.0,
            heard: 0,
            far: 0,
            gain: 0.0,
            quiet: HOLD,
            closed: 1.0,
            applied: 1.0,
        }
    }

    pub fn process(&mut self, block: &mut Block) {
        let automatic = if self.settings.automatic.load(Ordering::Relaxed) {
            let chance = self.chance_of_voice(block.samples());
            10.0_f32.powf(self.learn(decibels(block.samples()), chance) / 20.0)
        } else {
            self.listener = None;
            1.0
        };
        self.apply(automatic, block);
    }

    fn chance_of_voice(&mut self, samples: &[f32]) -> f32 {
        // Quem está calado não custa nada: a rede só ouve o que pode ser fala.
        if decibels(samples) < QUIETEST_SPEECH {
            return 0.0;
        }
        let Ok(samples) = <&[f32; FRAME]>::try_from(samples) else { return 0.0 };
        let (loud, mut clean) = (samples.map(|sample| sample * SCALE), [0.0; FRAME]);
        self.listener.get_or_insert_with(DenoiseState::new).process_frame(&mut clean, &loud)
    }

    fn apply(&mut self, automatic: f32, block: &mut Block) {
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
    fn learn(&mut self, level: f32, chance: f32) -> f32 {
        let is_voice = chance > VOICE && level > QUIETEST_SPEECH;
        let is_near = self.speech.is_none_or(|speech| level > speech - NEAR);
        if is_voice && is_near {
            let speech = self.speech.get_or_insert(level);
            // Vale o volume das sílabas fortes: as fracas quase não o baixam.
            *speech += if level <= *speech {
                (level - *speech) * 0.004
            } else if self.heard < FIRST || level < self.usual + NEAR / 2.0 {
                (level - *speech) * 0.1
            } else {
                let most = if level > *speech + NEAR { SHOUTING } else { LOUDER };
                ((level - *speech) * 0.1).min(most)
            };
            let pace = if self.heard < SETTLED { 0.02 } else { 0.0005 };
            let usual = if self.heard == 0 { *speech } else { self.usual };
            self.usual = usual + (*speech - usual) * pace;
            let wanted = (TARGET - *speech).clamp(LEAST, MOST);
            self.gain += (wanted - self.gain).clamp(-FALL, RISE);
            (self.quiet, self.closed) = (0, 0.0);
            (self.heard, self.far) = (self.heard.saturating_add(1), 0);
        } else {
            if let Some(speech) = self.speech.as_mut().filter(|_| is_voice) {
                self.far += 1;
                *speech -= if self.heard < SETTLED || self.far > FAR { LOST } else { DRIFT };
            }
            self.quiet += 1;
            if self.quiet > HOLD {
                self.closed = (self.closed + RELEASE).min(1.0);
            }
        }
        // O que soa distante não é reforçado, e também não é baixado.
        let resting = self.gain.clamp(0.0, (NOISE_LIMIT - level).max(0.0));
        let gain = self.gain + (resting - self.gain) * self.closed;
        // Quem volta a falar bem mais alto não espera o ajuste descer aos poucos.
        gain.min((TARGET + LOUDEST - level).max(LEAST))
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

    /// Volume no fim de `frames` quadros iguais, com esta chance de voz, e o mais alto deles.
    fn hear(leveler: &mut Leveler, level: f32, chance: f32, frames: usize) -> (f32, f32) {
        let (mut last, mut most) = (-90.0, -90.0_f32);
        for _ in 0..frames {
            let mut block = tone(level);
            let gain = leveler.learn(level, chance);
            leveler.apply(10.0_f32.powf(gain / 20.0), &mut block);
            last = decibels(block.samples());
            most = most.max(last);
        }
        (last, most)
    }

    #[test]
    fn quiet_and_loud_microphones_end_up_alike() {
        for microphone in [-40.0, -30.0, -18.0, -8.0] {
            let mut leveler = Leveler::new(Settings::default());
            hear(&mut leveler, -65.0, 0.1, 100);
            let (voice, _) = hear(&mut leveler, microphone, 1.0, 300);
            assert!((voice - TARGET).abs() < 2.0, "{microphone} dB virou {voice}");
        }
    }

    #[test]
    fn faint_sounds_never_grow_nor_make_the_voice_come_back_loud() {
        let mut leveler = Leveler::new(Settings::default());
        // Antes da primeira palavra, o ambiente não ensina nada.
        let (_, most) = hear(&mut leveler, -45.0, 0.3, 500);
        assert!(most < -44.0, "{most}");
        hear(&mut leveler, -30.0, 1.0, 600);
        // O fim da palavra passa inteiro, e só depois recua.
        assert!(hear(&mut leveler, -45.0, 0.2, 10).0 > -38.0);
        let (room, _) = hear(&mut leveler, -45.0, 0.2, 2000);
        assert!(room < -44.0, "{room}");
        // Uma TV ao fundo por 10 segundos: é voz, mas não a dele.
        let (tv, _) = hear(&mut leveler, -50.0, 1.0, 1000);
        assert!(tv < -48.0, "{tv}");
        // A volta não estoura, e logo está no lugar.
        let (_, most) = hear(&mut leveler, -30.0, 1.0, 20);
        assert!(most < TARGET + LOUDEST, "{most}");
        let (voice, _) = hear(&mut leveler, -30.0, 1.0, 50);
        assert!((voice - TARGET).abs() < 3.0, "{voice}");
        // Um grito é segurado já no primeiro quadro inteiro.
        hear(&mut leveler, -8.0, 1.0, 1);
        let (shout, _) = hear(&mut leveler, -8.0, 1.0, 1);
        assert!(shout < TARGET + LOUDEST + 0.5, "{shout}");
    }

    /// Uma risada, um grito ou um tapa na mesa não deixam a voz de sempre baixa depois.
    #[test]
    fn a_shout_does_not_leave_the_voice_faint() {
        for (before, shout) in [(1000, 300), (1000, 1000), (0, 200)] {
            let mut leveler = Leveler::new(Settings::default());
            hear(&mut leveler, -32.0, 1.0, before);
            // O primeiro quadro ainda está descendo.
            hear(&mut leveler, -8.0, 1.0, 1);
            let (_, most) = hear(&mut leveler, -8.0, 1.0, shout);
            assert!(before == 0 || most < TARGET + LOUDEST + 0.5, "{most}");
            // Logo depois, nunca muito abaixo do normal. Em poucos segundos, no lugar.
            let (soon, _) = hear(&mut leveler, -32.0, 1.0, 100);
            assert!(soon > -33.0, "{before} e {shout}: {soon}");
            let (voice, _) = hear(&mut leveler, -32.0, 1.0, 900);
            assert!((voice - TARGET).abs() < 3.0, "{before} e {shout}: {voice}");
        }
    }

    /// Quem se afasta de vez do microfone volta a ser ouvido, em algumas frases.
    #[test]
    fn someone_who_moved_away_is_found_again() {
        let mut leveler = Leveler::new(Settings::default());
        hear(&mut leveler, -18.0, 1.0, 400);
        let (voice, _) = hear(&mut leveler, -34.0, 1.0, 3000);
        assert!((voice - TARGET).abs() < 3.0, "{voice}");
    }

    fn played(leveler: &mut Leveler, level: f32) -> f32 {
        let mut last = 0.0;
        for _ in 0..5 {
            let mut block = tone(level);
            leveler.process(&mut block);
            last = decibels(block.samples());
        }
        last
    }

    #[test]
    fn manual_volume_alone_multiplies_and_never_clips() {
        let settings = Settings::default();
        settings.automatic.store(false, Ordering::Relaxed);
        let mut leveler = Leveler::new(settings.clone());
        assert!((played(&mut leveler, -40.0) + 40.0).abs() < 0.1);
        settings.volume.set_percent(200);
        assert!((played(&mut leveler, -40.0) + 28.0).abs() < 0.1);
        settings.volume.set_percent(0);
        assert!(played(&mut leveler, -40.0) < -80.0);
        settings.volume.set_percent(200);
        let mut loud = tone(-3.0);
        leveler.process(&mut loud);
        leveler.process(&mut loud);
        assert!(loud.samples().iter().all(|sample| sample.abs() <= 1.0));
        assert_eq!((soften(0.5), soften(-0.5)), (0.5, -0.5));
    }
}
