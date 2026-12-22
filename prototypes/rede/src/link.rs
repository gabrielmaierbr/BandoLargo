//! Rede simulada: atraso, perda e banda, sempre iguais para a mesma semente.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy)]
pub struct Conditions {
    pub mbps: f64,
    /// Ida, em cada sentido.
    pub delay: Duration,
    /// De 0 a 1.
    pub loss: f64,
}

/// Espera máxima na fila do roteador antes de descartar.
const MAX_QUEUE: Duration = Duration::from_millis(200);
/// Cabeçalhos IP e UDP.
const OVERHEAD: usize = 28;

pub struct Link {
    pub conditions: Conditions,
    free_at: Option<Instant>,
    in_flight: VecDeque<(Instant, Vec<u8>)>,
    random: u64,
    pub sent_bytes: usize,
}

impl Link {
    pub fn new(conditions: Conditions, seed: u64) -> Self {
        let in_flight = VecDeque::new();
        Self { conditions, free_at: None, in_flight, random: seed | 1, sent_bytes: 0 }
    }

    pub fn send(&mut self, now: Instant, packet: Vec<u8>) {
        let size = packet.len() + OVERHEAD;
        self.sent_bytes += size;
        let starts = self.free_at.map_or(now, |free| free.max(now));
        if starts.duration_since(now) > MAX_QUEUE {
            return;
        }
        #[allow(clippy::cast_precision_loss)]
        let seconds = size as f64 * 8.0 / (self.conditions.mbps * 1e6);
        let leaves = starts + Duration::from_secs_f64(seconds);
        self.free_at = Some(leaves);
        if self.next_random() >= self.conditions.loss {
            // Mudar o atraso no meio não pode trocar a ordem dos pacotes.
            let previous = self.in_flight.back().map_or(now, |(at, _)| *at);
            self.in_flight.push_back(((leaves + self.conditions.delay).max(previous), packet));
        }
    }

    pub fn next_arrival(&self) -> Option<Instant> {
        self.in_flight.front().map(|(at, _)| *at)
    }

    pub fn arrived(&mut self, now: Instant) -> Option<Vec<u8>> {
        self.in_flight.pop_front_if(|(at, _)| *at <= now).map(|(_, packet)| packet)
    }

    /// Xorshift: simples e repetível.
    fn next_random(&mut self) -> f64 {
        self.random ^= self.random << 13;
        self.random ^= self.random >> 7;
        self.random ^= self.random << 17;
        #[allow(clippy::cast_precision_loss)]
        let value = (self.random >> 11) as f64 / (1_u64 << 53) as f64;
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(mbps: f64, loss: f64) -> Link {
        Link::new(Conditions { mbps, delay: Duration::from_millis(25), loss }, 7)
    }

    #[test]
    fn serializes_packets_then_adds_delay() {
        let start = Instant::now();
        let mut link = link(1.0, 0.0);
        // 1000 bytes no total, a 1 Mbps, levam 8 ms para sair.
        link.send(start, vec![0; 972]);
        link.send(start, vec![0; 972]);
        assert!(link.arrived(start + Duration::from_micros(32_900)).is_none());
        assert!(link.arrived(start + Duration::from_micros(33_100)).is_some());
        assert_eq!(link.next_arrival(), Some(start + Duration::from_millis(41)));
    }

    #[test]
    fn drops_when_queue_is_full() {
        let start = Instant::now();
        let mut link = link(1.0, 0.0);
        for _ in 0..100 {
            link.send(start, vec![0; 972]);
        }
        // 200 ms de fila comportam 25 pacotes de 8 ms, mais o que cruza o limite.
        assert_eq!(link.in_flight.len(), 26);
    }

    #[test]
    fn loses_the_requested_share() {
        let mut link = link(1000.0, 0.02);
        let start = Instant::now();
        for index in 0..10_000 {
            link.send(start + Duration::from_millis(index), vec![0; 100]);
        }
        let lost = 10_000 - link.in_flight.len();
        assert!((150..250).contains(&lost), "{lost}");
    }
}
