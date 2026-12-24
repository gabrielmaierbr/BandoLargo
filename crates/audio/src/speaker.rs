//! Voz de uma pessoa, ou som da tela dela, da rede até a fila de reprodução.

use rtrb::Producer;

use crate::Result;
use crate::block::{Block, samples_to_nanos};
use crate::codec::VoiceDecoder;
use crate::engine::FRAME;
use crate::level::Level;
use crate::microphone::{Leveler, Settings};
use crate::player::Volume;

/// Perdas maiores que isto viram silêncio, em vez de voz inventada.
const MAX_CONCEALED: u64 = 5;

pub struct Speaker {
    decoder: VoiceDecoder,
    ready: Producer<Block>,
    next: Option<u64>,
    level: Level,
    /// Traz a voz ao volume das outras. O som de uma tela fica como veio.
    leveler: Option<Leveler>,
    /// Quanto a pessoa deixou do próprio áudio. Ela já o manda reduzido.
    kept: Volume,
}

impl Speaker {
    /// `channels` é 1 para voz e 2 para o som da tela.
    pub(crate) fn new(ready: Producer<Block>, level: Level, channels: usize) -> Result<Self> {
        let decoder = VoiceDecoder::new(channels)?;
        Ok(Self { decoder, ready, next: None, level, leveler: None, kept: Volume::default() })
    }

    /// Com o ganho automático de quem ouve, que pode ser desligado a qualquer momento.
    pub(crate) fn leveled(mut self, settings: Settings) -> Self {
        self.leveler = Some(Leveler::new(settings));
        self
    }

    /// Com a redução que a própria pessoa escolheu, e que o ganho automático não pode desfazer.
    pub(crate) fn reduced(mut self, kept: Volume) -> Self {
        self.kept = kept;
        self
    }

    /// Toca um pacote e disfarça os que faltaram antes dele. Devolve quantos faltaram.
    pub fn play(&mut self, sequence: u64, packet: &[u8], captured_at: u64) -> u32 {
        let missing = self.next.map_or(0, |next| sequence.saturating_sub(next));
        self.next = Some(sequence + 1);
        if missing <= MAX_CONCEALED {
            for back in (1..=missing).rev() {
                let at = captured_at.saturating_sub(samples_to_nanos(FRAME) * back);
                let block = self.decoder.conceal(FRAME, at);
                self.push(block);
            }
        }
        let block = self.decoder.decode(packet, captured_at);
        self.push(block);
        u32::try_from(missing).unwrap_or(u32::MAX)
    }

    fn push(&mut self, block: opus::Result<Block>) {
        // Um pacote estragado não pode derrubar a chamada.
        if let Ok(mut block) = block
            && block.len > 0
        {
            // Para o medidor e o ganho, vale a voz como ela seria sem a redução.
            let kept = self.kept.get().max(0.01);
            block.scale(1.0 / kept);
            self.level.measure(block.samples());
            if let Some(leveler) = &mut self.leveler {
                leveler.process(&mut block);
            }
            block.scale(kept);
            let _ = self.ready.push(block);
        }
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.level.silence();
    }
}

#[cfg(test)]
mod tests {
    use rtrb::RingBuffer;

    use super::*;
    use crate::codec::VoiceEncoder;

    /// Vogais: cordas vocais a 130 Hz, com as ressonâncias da boca e sílabas.
    fn voice(peak: f32, from: usize, samples: &mut [f32]) {
        use std::f32::consts::TAU;
        #[allow(clippy::cast_precision_loss)]
        for (index, sample) in samples.iter_mut().enumerate() {
            let time = (from + index) as f32 / 48_000.0;
            let pitch = 130.0 * time + 1.2 * (TAU * 2.1 * time).sin();
            let open = |center: f32, width: f32, tone: f32| {
                (-((tone * 130.0 - center) / width).powi(2)).exp()
            };
            let tones = (1..30_u8).map(f32::from).map(|tone| {
                let shape = open(600.0, 180.0, tone)
                    + 0.6 * open(1_300.0, 200.0, tone)
                    + 0.3 * open(2_600.0, 300.0, tone);
                shape * (TAU * tone * pitch).sin()
            });
            let syllable = (TAU * 3.5 * time).sin().mul_add(0.5, 0.6).clamp(0.0, 1.0);
            *sample = peak * 0.25 * syllable * tones.sum::<f32>();
        }
    }

    /// Quem fala baixo e quem fala alto chegam parecidos ao ouvido. Desligado, cada um como veio.
    #[test]
    fn everyone_sounds_alike() {
        let heard = |peak: f32, automatic: bool, kept: f32| {
            let (ready, mut played) = RingBuffer::new(64);
            let settings = Settings::default();
            settings.automatic.store(automatic, std::sync::atomic::Ordering::Relaxed);
            let speaker = Speaker::new(ready, Level::default(), 1).unwrap();
            let volume = Volume::default();
            volume.set(kept);
            let mut speaker = speaker.leveled(settings).reduced(volume);
            let mut encoder = VoiceEncoder::new(64_000).unwrap();
            let mut last = 0.0;
            for sequence in 0..400_u16 {
                let mut block = Block { len: FRAME, ..Block::empty() };
                voice(peak * kept, usize::from(sequence) * FRAME, &mut block.samples[..FRAME]);
                let packet = encoder.encode(&block).unwrap().to_vec();
                speaker.play(sequence.into(), &packet, 0);
                let block = played.pop().unwrap();
                let most = block.samples().iter().fold(0.0_f32, |most, one| most.max(one.abs()));
                last = if sequence < 350 { 0.0 } else { most.max(last) };
            }
            last
        };
        let (quiet, loud) = (heard(0.02, true, 1.0), heard(0.5, true, 1.0));
        assert!(quiet > 0.12 && loud / quiet < 1.5, "{quiet} e {loud}");
        assert!(heard(0.02, false, 1.0) < 0.04);
        // Quem reduziu o próprio áudio continua reduzido, mesmo com o ganho ligado.
        let reduced = heard(0.5, true, 0.25);
        assert!((0.18..0.32).contains(&(reduced / loud)), "{reduced} de {loud}");
    }

    #[test]
    fn fills_small_gaps_only() {
        let (ready, mut played) = RingBuffer::new(64);
        let mut speaker = Speaker::new(ready, Level::default(), 1).unwrap();
        let mut encoder = VoiceEncoder::new(64_000).unwrap();
        let packet = encoder.encode(&Block { len: FRAME, ..Block::empty() }).unwrap().to_vec();
        let step = samples_to_nanos(FRAME);

        assert_eq!(speaker.play(100, &packet, 50 * step), 0);
        assert_eq!(speaker.play(103, &packet, 53 * step), 2);
        let times: Vec<u64> =
            std::iter::from_fn(|| played.pop().ok()).map(|b| b.captured_at / step).collect();
        assert_eq!(times, [50, 51, 52, 53]);

        assert_eq!(speaker.play(200, &packet, 150 * step), 96);
        assert_eq!(std::iter::from_fn(|| played.pop().ok()).count(), 1);
        speaker.play(201, &[], 151 * step);
    }
}
