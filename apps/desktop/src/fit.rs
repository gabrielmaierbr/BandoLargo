//! Qualidade da minha tela conforme a conexão.
//!
//! Com pouca banda, uma imagem menor e nítida é melhor que uma grande e borrada. Desce logo, para
//! não travar, e só volta a subir quando a folga dura.

use std::time::{Duration, Instant};

use bandolargo_network::Codec;
use bandolargo_video::Quality;

/// Tamanhos por que passa, em linhas.
const HEIGHTS: [u32; 5] = [2160, 1440, 1080, 720, 480];
/// Ritmo da última saída, já no menor tamanho.
const USUAL: u32 = 60;
const SLOWEST: u32 = 30;
/// Da taxa ideal, em porcentagem. Abaixo da primeira, desce. Para subir, ou para escolher onde
/// parar, exige mais, senão ficaria indo e voltando.
const TOO_LITTLE: u64 = 50;
const ENOUGH: u64 = 65;
const PLENTY: u64 = 85;
/// Quanto a falta e a sobra precisam durar.
const PATIENCE_DOWN: Duration = Duration::from_secs(2);
const PATIENCE_UP: Duration = Duration::from_secs(10);
/// Quando alguém começa a assistir, a conexão com ela ainda está sendo medida.
const MEASURING: Duration = Duration::from_secs(8);
/// Cair logo depois de subir quer dizer que a folga era engano. A próxima espera é maior.
const REGRET: Duration = Duration::from_secs(30);
const MOST_CAUTION: u32 = 4;

/// Quantos degraus abaixo da qualidade escolhida.
#[derive(Debug, Default)]
pub struct Fit {
    step: usize,
    /// Desde quando a banda pede outro degrau, e se é para baixo.
    wants: Option<(bool, Instant)>,
    watching: usize,
    measuring_until: Option<Instant>,
    raised: Option<Instant>,
    /// Quantas vezes a espera para subir dobrou.
    caution: u32,
}

/// Da escolhida à menor.
fn steps(chosen: Quality, source: (u32, u32)) -> Vec<Quality> {
    let top = chosen.output(source).1;
    let smaller = HEIGHTS.into_iter().filter(|height| *height < top);
    let mut steps = vec![chosen];
    // Acima do usual, os quadros a mais são os primeiros a sair: a nitidez faz mais falta.
    let fps = chosen.fps.min(USUAL);
    if chosen.fps > USUAL {
        steps.push(Quality { fps, ..chosen });
    }
    steps.extend(smaller.map(|height| Quality { height: Some(height), fps }));
    if chosen.fps > SLOWEST {
        let height = steps.last().and_then(|last| last.height);
        steps.push(Quality { height, fps: SLOWEST });
    }
    steps
}

impl Fit {
    /// A qualidade que cabe agora.
    pub fn quality(&self, chosen: Quality, source: (u32, u32)) -> Quality {
        let steps = steps(chosen, source);
        steps[self.step.min(steps.len() - 1)]
    }

    pub const fn is_reduced(&self) -> bool {
        self.step > 0
    }

    /// Acompanha a taxa disponível, em bits por segundo.
    pub fn follow(
        &mut self,
        chosen: Quality,
        source: (u32, u32),
        codec: Codec,
        (available, watching): (u32, usize),
        now: Instant,
    ) {
        if watching > self.watching {
            self.measuring_until = Some(now + MEASURING);
        }
        self.watching = watching;
        let steps = steps(chosen, source);
        self.step = self.step.min(steps.len() - 1);
        let covers = |quality: &Quality, percent: u64| {
            u64::from(available) * 100 >= u64::from(quality.bitrate(source, codec)) * percent
        };
        let down = !covers(&steps[self.step], TOO_LITTLE) && self.step + 1 < steps.len();
        let up = self.step > 0 && covers(&steps[self.step - 1], PLENTY);
        if !down && !up {
            self.wants = None;
            return;
        }
        let since = match self.wants {
            Some((before, since)) if before == down => since,
            _ => now,
        };
        self.wants = Some((down, since));
        let patience = if down { PATIENCE_DOWN } else { PATIENCE_UP * 2_u32.pow(self.caution) };
        let is_measuring = down && self.measuring_until.is_some_and(|until| now < until);
        if is_measuring || now.duration_since(since) < patience {
            return;
        }
        self.wants = None;
        if down {
            // Vai direto ao que cabe: cada troca pisca.
            let fitting = steps.iter().skip(self.step + 1).position(|it| covers(it, ENOUGH));
            self.step = fitting.map_or(steps.len() - 1, |skipped| self.step + 1 + skipped);
            let regrets = self.raised.is_some_and(|at| now.duration_since(at) < REGRET);
            self.caution = if regrets { (self.caution + 1).min(MOST_CAUTION) } else { 0 };
        } else {
            let fitting = steps.iter().take(self.step).position(|it| covers(it, PLENTY));
            self.step = fitting.unwrap_or(self.step - 1);
            self.raised = Some(now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: (u32, u32) = (3840, 2160);
    const CHOSEN: Quality = Quality { height: None, fps: 60 };

    /// Deixa a taxa valer por este tempo.
    fn hold(fit: &mut Fit, now: &mut Instant, available: u32, seconds: u64) -> Quality {
        for _ in 0..seconds * 10 {
            *now += Duration::from_millis(100);
            fit.follow(CHOSEN, SOURCE, Codec::Av1, (available, 1), *now);
        }
        fit.quality(CHOSEN, SOURCE)
    }

    #[test]
    fn shrinks_quickly_and_grows_with_care() {
        let (mut fit, mut now) = (Fit::default(), Instant::now());
        assert_eq!(hold(&mut fit, &mut now, 16_000_000, 30), CHOSEN);
        // Uma falta passageira não muda nada.
        assert_eq!(hold(&mut fit, &mut now, 3_000_000, 1), CHOSEN);
        assert_eq!(hold(&mut fit, &mut now, 16_000_000, 1), CHOSEN);
        // Pula direto para a que cabe.
        let small = Quality { height: Some(720), fps: 60 };
        assert_eq!(hold(&mut fit, &mut now, 2_000_000, 3), small);
        assert!(fit.is_reduced());
        // Com a mesma taxa, fica onde está, sem ir e voltar.
        assert_eq!(hold(&mut fit, &mut now, 2_000_000, 60), small);
        assert_eq!(hold(&mut fit, &mut now, 16_000_000, 8), small);
        // Com folga de sobra, volta de uma vez.
        assert_eq!(hold(&mut fit, &mut now, 16_000_000, 4), CHOSEN);
        // Quase nada: menor tamanho e metade dos quadros.
        assert_eq!(hold(&mut fit, &mut now, 300_000, 3), Quality { height: Some(480), fps: 30 });
    }

    #[test]
    fn no_rate_makes_it_go_back_and_forth() {
        for available in (300_000..20_000_000).step_by(100_000) {
            let (mut fit, mut now) = (Fit::default(), Instant::now());
            hold(&mut fit, &mut now, available, 5);
            let settled = hold(&mut fit, &mut now, available, 120);
            for _ in 0..30 {
                assert_eq!(hold(&mut fit, &mut now, available, 1), settled, "{available}");
            }
        }
    }

    #[test]
    fn measuring_is_not_lack_and_mistakes_teach_patience() {
        let (mut fit, mut now) = (Fit::default(), Instant::now());
        // Começa sem saber a banda, e logo descobre que há.
        assert_eq!(hold(&mut fit, &mut now, 2_000_000, 6), CHOSEN);
        assert_eq!(hold(&mut fit, &mut now, 16_000_000, 20), CHOSEN);
        // Uma conexão que só parece folgada quando pouco é enviado.
        // Erra algumas vezes, e depois quase não tenta mais: no máximo sobe e desce a cada três
        // minutos.
        let (mut changes, mut last) = ([0; 2], CHOSEN);
        for second in 0..1200 {
            let available = if fit.is_reduced() { 16_000_000 } else { 2_000_000 };
            let quality = hold(&mut fit, &mut now, available, 1);
            changes[second / 600] += usize::from(quality != last);
            last = quality;
        }
        assert!(changes[0] > 4 && changes[1] <= 8, "{changes:?} trocas a cada dez minutos");
    }

    #[test]
    fn small_and_slow_choices_have_fewer_steps() {
        let chosen = Quality { height: Some(720), fps: 30 };
        assert_eq!(steps(chosen, SOURCE), [chosen, Quality { height: Some(480), fps: 30 }]);
        let fast = Quality { height: Some(720), fps: 90 };
        let [usual, small] = [Some(720), Some(480)].map(|height| Quality { height, fps: 60 });
        let last = Quality { height: Some(480), fps: 30 };
        assert_eq!(steps(fast, SOURCE), [fast, usual, small, last]);
        let tiny = Quality { height: None, fps: 15 };
        assert_eq!(steps(tiny, (640, 400)), [tiny]);
    }
}
