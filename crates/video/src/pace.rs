//! Ritmo da captura.
//!
//! O Windows só entrega quadros nas atualizações do monitor. Pedir “um a cada 16,7 ms” a ele
//! rende 60 FPS em 60, 120 e 180 Hz, mas só 48 em 144 Hz. Aqui pedimos um pouco mais que o
//! necessário e escolhemos.

use std::time::{Duration, Instant};

/// Variação normal entre a hora marcada e a chegada do quadro.
const TOLERANCE: Duration = Duration::from_millis(1);

/// Intervalo a pedir ao Windows para receber pelo menos `fps`, com o mínimo de sobra.
///
/// Cada quadro recebido é convertido na placa. Receber os 144 de um laptop para usar 60
/// atrasava o codificador dele.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn capture_interval(hertz: u32, fps: u32) -> Duration {
    if hertz == 0 {
        return Duration::ZERO;
    }
    // O Windows informa 59 ou 143 para monitores de 59,94 e 143,9 Hz.
    let updates = ((hertz + 1) / fps).max(1);
    // Meia atualização de folga, para a variação da chegada não custar uma inteira.
    Duration::from_secs(1) * (updates * 2 - 1) / (hertz * 2)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Send,
    /// Cedo demais. Só vale se nada mais novo aparecer até este instante, para a imagem final
    /// de um movimento não se perder.
    HoldUntil(Instant),
}

pub struct Pacer {
    period: Duration,
    due: Option<Instant>,
}

impl Pacer {
    pub fn new(fps: u32) -> Self {
        Self { period: Duration::from_secs(1) / fps, due: None }
    }

    pub fn decide(&mut self, now: Instant) -> Decision {
        let due = self.due.unwrap_or(now);
        if now + TOLERANCE < due {
            return Decision::HoldUntil(due + self.period);
        }
        // Contar a partir da hora marcada, e não da chegada, mantém a média. Depois de uma
        // pausa, recomeça do zero em vez de soltar uma rajada.
        let next = due + self.period;
        self.due = Some(if next <= now { now + self.period } else { next });
        Decision::Send
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Quadros por segundo que o Windows entrega com o intervalo pedido: a primeira
    /// atualização do monitor depois dele.
    fn delivered(hertz: u32) -> u32 {
        let interval = capture_interval(hertz, 60).as_secs_f64();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let updates = (interval * f64::from(hertz)).ceil() as u32;
        hertz / updates
    }

    #[test]
    fn windows_delivers_enough_but_not_everything() {
        for (hertz, expected) in [
            (59, 59),
            (60, 60),
            (75, 75),
            (119, 59),
            (120, 60),
            (144, 72),
            (165, 82),
            (180, 60),
            (240, 60),
        ] {
            assert_eq!(delivered(hertz), expected, "{hertz} Hz");
        }
        assert_eq!(capture_interval(0, 60), Duration::ZERO);
    }

    /// Quadros enviados em dez segundos em um monitor com esta taxa.
    fn sent(hertz: u32) -> usize {
        let start = Instant::now();
        let mut pacer = Pacer::new(60);
        (0..hertz * 10)
            .filter(|index| {
                pacer.decide(start + Duration::from_secs(1) * *index / hertz) == Decision::Send
            })
            .count()
    }

    #[test]
    fn every_monitor_gives_sixty() {
        for hertz in [60, 72, 75, 82, 120, 144, 165, 180, 240, 360] {
            let sent = sent(hertz);
            assert!((595..=601).contains(&sent), "{hertz} Hz: {sent}");
        }
        assert_eq!(sent(30), 300);
    }

    #[test]
    fn last_image_waits_and_pause_does_not_burst() {
        let start = Instant::now();
        let ms = Duration::from_millis;
        let mut pacer = Pacer::new(50);
        assert_eq!(pacer.decide(start), Decision::Send);
        assert_eq!(pacer.decide(start + ms(5)), Decision::HoldUntil(start + ms(40)));
        assert_eq!(pacer.decide(start + ms(1_000)), Decision::Send);
        assert!(matches!(pacer.decide(start + ms(1_005)), Decision::HoldUntil(_)));
    }
}
