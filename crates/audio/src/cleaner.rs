//! Tira do microfone o eco das caixas de som e o ruído do ambiente, antes de enviar.
//!
//! O eco sai com o cancelador do WebRTC: ele compara o microfone com o que acabou de tocar aqui.
//! O ruído sai com uma rede neural treinada em voz. Os dois trabalham só neste computador.
//!
//! A rede às vezes deixa passar um chiado constante. Ela também diz a chance de haver voz, e com
//! isso o que sobra é baixado entre as frases.
//!
//! O cancelador confundia a voz de um microfone fraco com eco: com som no fone, um décimo da fala a
//! 48 dB abaixo do máximo sumia. A voz sobe ao volume que ele espera, e volta ao de antes depois.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use nnnoiseless::DenoiseState;
use rtrb::Consumer;
use sonora::config::EchoCanceller;
use sonora::{AudioProcessing, Config, StreamConfig};

use crate::block::Block;
use crate::engine::FRAME;
use crate::microphone::decibels;

/// Quanto cada um atrasa a voz, em nanossegundos.
const ECHO_DELAY: u64 = 9_000_000;
const NOISE_DELAY: u64 = FRAME as u64 * 1_000_000_000 / 48_000;
/// Chance de voz que conta como fala.
const VOICE: f32 = 0.9;
/// Quadros até começar a baixar, para não cortar o fim das palavras.
const HOLD: u32 = 25;
/// Volume entre as frases, 18 dB abaixo, e quanto falta para ele a cada quadro.
const HUSHED: f32 = 0.125;
const CLOSING: f32 = 0.85;
/// A rede trabalha na escala de 16 bits.
const SCALE: f32 = 32_768.0;

/// Volume de fala com que o cancelador não erra, em decibéis, e o máximo que a voz sobe até ele.
const EXPECTED: f32 = -25.0;
const MOST_LIFT: f32 = 24.0;
/// Quanto a subida muda por quadro. Devagar para cima, porque ela muda também o eco.
const LIFT_UP: f32 = 0.05;
const LIFT_DOWN: f32 = 1.0;
/// Chance de voz que já ensina o volume da pessoa, e abaixo de quanto nunca é fala.
const LIKELY: f32 = 0.7;
const QUIETEST: f32 = -58.0;

/// Quanto subir a voz antes do cancelador, conforme o volume da fala neste microfone.
#[derive(Default)]
struct Lift {
    listener: Option<Box<DenoiseState<'static>>>,
    speech: Option<f32>,
    decibels: f32,
}

impl Lift {
    /// O multiplicador para este quadro, sem passar do máximo.
    fn factor(&mut self, samples: &[f32]) -> f32 {
        let wanted = self.speech.map_or(0.0, |speech| (EXPECTED - speech).clamp(0.0, MOST_LIFT));
        self.decibels += (wanted - self.decibels).clamp(-LIFT_DOWN, LIFT_UP);
        let peak = samples.iter().fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
        let room = -20.0 * peak.max(1e-4).log10() - 1.0;
        self.decibels = self.decibels.min(room.max(0.0));
        10.0_f32.powf(self.decibels / 20.0)
    }

    /// Aprende com a voz já sem o eco.
    fn hear(&mut self, samples: &[f32; FRAME]) {
        let level = decibels(samples);
        if level > QUIETEST {
            let (loud, mut clean) = (samples.map(|sample| sample * SCALE), [0.0; FRAME]);
            let listener = self.listener.get_or_insert_with(DenoiseState::new);
            let chance = listener.process_frame(&mut clean, &loud);
            self.learn(level, chance);
        }
    }

    fn learn(&mut self, level: f32, chance: f32) {
        if chance > LIKELY {
            let speech = self.speech.get_or_insert(level);
            // Vale o volume das sílabas fortes: as fracas quase não o baixam.
            *speech += (level - *speech) * if level > *speech { 0.1 } else { 0.004 };
        }
    }
}

/// Ajustes da pessoa, mudados a qualquer momento.
#[derive(Debug, Clone, Default)]
pub(crate) struct Switches {
    pub echo: Arc<AtomicBool>,
    pub noise: Arc<AtomicBool>,
}

pub(crate) struct Cleaner {
    switches: Switches,
    /// O que sai no fone, e quando.
    played: Consumer<Block>,
    echo: Option<Box<AudioProcessing>>,
    lift: Lift,
    noise: Option<Box<DenoiseState<'static>>>,
    /// Quadros desde a última fala.
    quiet: u32,
    /// Volume no fim do quadro anterior.
    opened: f32,
}

fn canceller() -> AudioProcessing {
    let mono = StreamConfig::new(48_000, 1);
    let config = Config { echo_canceller: Some(EchoCanceller::default()), ..Config::default() };
    AudioProcessing::builder().config(config).capture_config(mono).render_config(mono).build()
}

impl Cleaner {
    pub fn new(switches: Switches, played: Consumer<Block>) -> Self {
        Self {
            switches,
            played,
            echo: None,
            lift: Lift::default(),
            noise: None,
            quiet: 0,
            opened: 1.0,
        }
    }

    /// Limpa um quadro de 10 ms do microfone.
    pub fn process(&mut self, block: &mut Block) {
        if block.len != FRAME {
            return;
        }
        let mut clean = [0.0; FRAME];
        if self.switches.echo.load(Ordering::Relaxed) {
            let echo = self.echo.get_or_insert_with(|| Box::new(canceller()));
            let captured = i64::try_from(block.captured_at).unwrap_or(0);
            while let Ok(played) = self.played.pop() {
                let _ = echo.process_render_f32(&[played.samples()], &mut [&mut clean]);
                // Quanto o microfone está atrás do que vai tocar. É só um palpite inicial: o
                // cancelador acha o resto sozinho.
                let plays = i64::try_from(played.captured_at).unwrap_or(0);
                let delay = (plays - captured) / 1_000_000;
                let _ = echo.set_stream_delay_ms(i32::try_from(delay.clamp(0, 500)).unwrap_or(0));
            }
            let lift = self.lift.factor(block.samples());
            let raised = std::array::from_fn::<f32, FRAME, _>(|index| block.samples[index] * lift);
            if echo.process_capture_f32(&[&raised], &mut [&mut clean]).is_ok() {
                clean.iter_mut().for_each(|sample| *sample /= lift);
                self.lift.hear(&clean);
                block.samples[..FRAME].copy_from_slice(&clean);
                block.captured_at = block.captured_at.saturating_sub(ECHO_DELAY);
            }
        } else {
            (self.echo, self.lift) = (None, Lift::default());
            while self.played.pop().is_ok() {}
        }
        if self.switches.noise.load(Ordering::Relaxed) {
            let noise = self.noise.get_or_insert_with(DenoiseState::new);
            let loud = std::array::from_fn::<f32, FRAME, _>(|index| block.samples[index] * SCALE);
            let chance = noise.process_frame(&mut clean, &loud);
            self.quiet = if chance > VOICE { 0 } else { self.quiet.saturating_add(1) };
            let target = if self.quiet <= HOLD {
                1.0
            } else {
                (self.opened - HUSHED).mul_add(CLOSING, HUSHED)
            };
            #[allow(clippy::cast_precision_loss)]
            let step = (target - self.opened) / FRAME as f32;
            for (sample, clean) in block.samples.iter_mut().zip(clean) {
                self.opened += step;
                *sample = clean / SCALE * self.opened;
            }
            self.opened = target;
            block.captured_at = block.captured_at.saturating_sub(NOISE_DELAY);
        } else {
            (self.noise, self.opened) = (None, 1.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use rtrb::RingBuffer;

    use super::*;

    /// Só a voz ensina quanto subir. Uma voz normal não sobe, e um grito não passa do máximo.
    #[test]
    fn only_a_faint_voice_is_lifted() {
        let lifted = |level: f32, chance: f32| {
            let (mut lift, sample) = (Lift::default(), 10.0_f32.powf(level / 20.0));
            for _ in 0..1000 {
                lift.learn(level, chance);
                lift.factor(&[sample; FRAME]);
            }
            lift
        };
        assert!((lifted(-48.0, 1.0).decibels - 23.0).abs() < 0.5);
        assert!(lifted(-48.0, 0.3).decibels.abs() < 0.01, "ruído não é voz");
        assert!(lifted(-25.0, 1.0).decibels < 0.5);
        let mut faint = lifted(-48.0, 1.0);
        assert!(faint.factor(&[0.5; FRAME]) * 0.5 <= 1.0);
    }

    /// Chiado que sobe e desce como uma fala.
    struct Speech(u64, f32);

    impl Speech {
        fn next(&mut self, index: usize) -> f32 {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            #[allow(clippy::cast_precision_loss)]
            let (noise, time) =
                ((self.0 >> 40) as f32 / 8_388_608.0 - 1.0, index as f32 / 48_000.0);
            self.1 = self.1.mul_add(0.8, noise * 0.2);
            self.1 * (time * 9.0).sin().max(0.0)
        }
    }

    fn power(samples: &[f32]) -> f32 {
        samples.iter().map(|sample| sample * sample).sum()
    }

    /// Quanto sobra do que o microfone ouviu, em decibéis, depois de uns segundos.
    fn left(echo: bool, noise: bool, mic: impl Fn(&[f32], usize) -> f32) -> (f32, u64) {
        let switches = Switches::default();
        switches.echo.store(echo, Ordering::Relaxed);
        switches.noise.store(noise, Ordering::Relaxed);
        let (mut playing, played) = RingBuffer::new(64);
        let mut cleaner = Cleaner::new(switches, played);
        let (mut far, mut speech) = (Vec::new(), Speech(3, 0.0));
        let (mut before, mut after, mut shift) = (0.0, 0.0, 0);
        for frame in 0..500 {
            let at = 1_000_000_000 + frame as u64 * 10_000_000;
            let mut out = Block { captured_at: at + 20_000_000, len: FRAME, ..Block::empty() };
            for sample in &mut out.samples[..FRAME] {
                *sample = speech.next(far.len());
                far.push(*sample);
            }
            playing.push(out).unwrap();
            let mut block = Block { captured_at: at, len: FRAME, ..Block::empty() };
            for (index, sample) in block.samples[..FRAME].iter_mut().enumerate() {
                *sample = mic(&far, frame * FRAME + index);
            }
            if frame >= 300 {
                before += power(block.samples());
            }
            cleaner.process(&mut block);
            if frame >= 300 {
                after += power(block.samples());
            }
            shift = at - block.captured_at;
        }
        (10.0 * (after / before).max(1e-9).log10(), shift)
    }

    /// O que tocou há 60 ms, mais fraco, com uma reflexão.
    fn from_speaker(far: &[f32], index: usize) -> f32 {
        let at = |delay: usize| index.checked_sub(delay).map_or(0.0, |index| far[index]);
        0.5f32.mul_add(at(2_880), 0.2 * at(3_700))
    }

    #[test]
    fn echo_goes_away_and_the_own_voice_stays() {
        let (echo, shift) = left(true, false, from_speaker);
        assert!(echo < -20.0, "sobrou {echo} dB do eco");
        assert_eq!(shift, ECHO_DELAY);
        // Alguém falando aqui, sem nada voltando da caixa.
        let mine = std::cell::RefCell::new(Speech(99, 0.0));
        let (voice, _) = left(true, false, |_, index| mine.borrow_mut().next(index + 9_000));
        assert!(voice > -3.0, "a própria voz perdeu {voice} dB");
    }

    #[test]
    fn steady_noise_goes_away() {
        // Um ventilador some. Um chiado branco é o mais difícil para a rede: só diminui.
        for (smooth, most) in [(0.95, -30.0), (0.0, -6.0)] {
            let state = std::cell::Cell::new((5_u64, 0.0_f32));
            let hiss = |_: &[f32], _: usize| {
                let (seed, last) = state.get();
                let seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                #[allow(clippy::cast_precision_loss)]
                let noise = (seed >> 40) as f32 / 8_388_608.0 - 1.0;
                let next = last.mul_add(smooth, noise * (1.0 - smooth));
                state.set((seed, next));
                next * 0.004
            };
            let (noise, shift) = left(false, true, hiss);
            assert!(noise < most, "sobrou {noise} dB do ruído {smooth}");
            assert_eq!(shift, NOISE_DELAY);
        }
    }

    #[test]
    fn switched_off_nothing_changes() {
        let (same, shift) = left(false, false, from_speaker);
        assert!(same.abs() < 0.01 && shift == 0);
    }
}
