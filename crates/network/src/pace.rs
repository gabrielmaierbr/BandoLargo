//! Ritmo do envio de arquivos: usa o que sobra, e recua antes de a voz sentir.
//!
//! Quando a conexão enche, os pacotes esperam na fila do roteador e o eco demora mais. O ritmo
//! procura manter essa espera pequena: sobe quando há folga e desce quando ela passa do alvo.

use std::time::{Duration, Instant};

/// Espera que ainda não atrapalha uma conversa.
const TARGET: f64 = 0.04;
/// Em bytes por segundo. Começa devagar, para não entupir uma internet lenta.
const START: f64 = 60_000.0;
const LEAST: f64 = 16_000.0;
const MOST: f64 = 80_000_000.0;
/// Quanto cresce a cada eco sem espera nenhuma: até achar o limite, e depois dele.
const EXPLORING: f64 = 0.2;
const CAREFUL: f64 = 0.05;
/// Ao achar o limite, já passou dele: esvazia a fila que criou.
const OVERSHOT: f64 = -0.5;
/// Maior queda de uma vez.
const RETREAT: f64 = 0.2;
/// Quanto pode sair de uma vez, em segundos de envio.
const BURST: f64 = 0.05;
/// Quanto pode esperar na fila daqui, em segundos de envio. Os avisos passam pela mesma fila.
const QUEUE: f64 = 0.03;
const QUEUE_LIMITS: (f64, f64) = (12_000.0, 512_000.0);

pub struct Pace {
    rate: f64,
    /// Ainda não encontrou o limite da conexão.
    is_exploring: bool,
    tokens: f64,
    refilled: Instant,
    /// Menor eco visto, com a conexão livre.
    floor: Option<Duration>,
    /// Eco anterior. Um só atrasado é variação da rede, e não fila.
    previous: Duration,
    /// Enviado desde o último eco.
    sent: f64,
    reviewed: Instant,
}

#[allow(clippy::cast_precision_loss)]
impl Pace {
    pub const fn new(now: Instant) -> Self {
        Self {
            rate: START,
            is_exploring: true,
            tokens: 0.0,
            refilled: now,
            floor: None,
            previous: Duration::ZERO,
            sent: 0.0,
            reviewed: now,
        }
    }

    /// Um eco voltou.
    pub fn heard(&mut self, echo: Duration, now: Instant) {
        // Sobe um pouco com o tempo, para o caso de o caminho ter mudado.
        let floor = self.floor.map_or(echo, |floor| (floor + floor / 1000).min(echo));
        self.floor = Some(floor);
        let previous = std::mem::replace(&mut self.previous, echo);
        // Procurando o limite, o primeiro sinal já vale.
        let steady = if self.is_exploring { echo } else { echo.min(previous) };
        let elapsed = now.duration_since(self.reviewed).as_secs_f64().max(0.05);
        let used = self.sent / elapsed;
        (self.sent, self.reviewed) = (0.0, now);
        let slack = (TARGET - steady.saturating_sub(floor).as_secs_f64()) / TARGET;
        let found_limit = self.is_exploring && slack < 0.0;
        self.is_exploring &= !found_limit;
        let change = if found_limit {
            OVERSHOT
        } else if slack < 0.0 {
            (CAREFUL * slack).max(-RETREAT)
        } else if used * 2.0 < self.rate {
            // Quem limita é o disco ou a outra ponta: crescer não provaria nada.
            0.0
        } else {
            slack * if self.is_exploring { EXPLORING } else { CAREFUL }
        };
        self.rate = (self.rate * (1.0 + change)).clamp(LEAST, MOST);
    }

    /// Se cabe mais um bloco agora, com `queued` bytes ainda na fila.
    pub fn allows(&mut self, queued: usize, now: Instant) -> bool {
        let elapsed = now.duration_since(self.refilled).as_secs_f64();
        self.refilled = now;
        self.tokens = elapsed.mul_add(self.rate, self.tokens).min(self.rate * BURST);
        let queue = (self.rate * QUEUE).clamp(QUEUE_LIMITS.0, QUEUE_LIMITS.1);
        self.tokens > 0.0 && (queued as f64) < queue
    }

    pub fn spend(&mut self, bytes: usize) {
        self.tokens -= bytes as f64;
        self.sent += bytes as f64;
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;

    /// Conexão com esta capacidade, em bytes por segundo, e uma fila que atrasa o eco. Devolve a
    /// parte usada, a pior espera e a média depois de descobrir o limite.
    fn simulate(capacity: f64) -> (f64, f64, f64) {
        const SECONDS: u32 = 30;
        let start = Instant::now();
        let mut pace = Pace::new(start);
        let (mut queue, mut sent, mut worst, mut total) = (0.0_f64, 0.0, 0.0_f64, 0.0);
        let base = Duration::from_millis(20);
        let mut echoes = VecDeque::from([base; 2]);
        for step in 1..=SECONDS * 1000 {
            let now = start + Duration::from_millis(step.into());
            while pace.allows(0, now) {
                pace.spend(8_000);
                queue += 8_000.0;
            }
            let leaves = queue.min(capacity / 1000.0);
            queue -= leaves;
            sent += leaves;
            let wait = queue / capacity;
            worst = worst.max(wait);
            if step > 10_000 {
                total += wait;
            }
            if step % 100 == 0 {
                // O eco conta como a fila estava há pouco.
                echoes.push_back(base + Duration::from_secs_f64(wait));
                pace.heard(echoes.pop_front().unwrap(), now);
            }
        }
        let seconds = f64::from(SECONDS);
        (sent / capacity / seconds, worst, total / (seconds - 10.0) / 1000.0)
    }

    #[test]
    fn uses_the_connection_without_filling_the_queue() {
        for capacity in [125_000.0, 250_000.0, 2_000_000.0, 12_000_000.0] {
            let (used, worst, usual) = simulate(capacity);
            println!("{capacity}: usou {used:.2}, espera {usual:.3} s, pior {worst:.3} s");
            assert!(used > 0.55, "{capacity}: usou {used:.2}");
            assert!(usual < 0.06 && worst < 0.4, "{capacity}: esperou {usual:.3}, {worst:.3}");
        }
    }
}
