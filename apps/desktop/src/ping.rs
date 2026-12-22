//! Latência até cada pessoa, em um ritmo que dá para ler.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use bandolargo_network::{PeerId, Person};

/// De quanto em quanto tempo o número muda.
const EVERY: Duration = Duration::from_secs(5);

#[derive(Debug, Default)]
struct Measures {
    sum: Duration,
    count: u32,
    /// O número à vista, em milissegundos.
    shown: Option<u32>,
}

/// O número à vista é a média das medidas dos últimos segundos.
#[derive(Debug, Default)]
pub struct Pings {
    people: HashMap<PeerId, Measures>,
    renewed: Option<Instant>,
}

impl Pings {
    /// Chamar várias vezes por segundo.
    pub fn follow(&mut self, people: &[Person], now: Instant) {
        let is_measured = |person: &&Person| person.connected && !person.round_trip.is_zero();
        let measured: Vec<_> = people.iter().filter(is_measured).collect();
        // Quem caiu volta a ser medido do zero.
        self.people.retain(|id, _| measured.iter().any(|person| person.id == *id));
        let renews = self.renewed.is_none_or(|at| now.duration_since(at) >= EVERY);
        if renews {
            self.renewed = Some(now);
        }
        for person in measured {
            let measures = self.people.entry(person.id).or_default();
            measures.sum += person.round_trip;
            measures.count += 1;
            // Quem acabou de chegar não espera a próxima volta.
            if renews || measures.shown.is_none() {
                let mean = (measures.sum / measures.count).as_micros();
                // Na mesma rede é menos de um. Zero pareceria defeito.
                let shown = u32::try_from((mean + 500) / 1000).unwrap_or(u32::MAX).max(1);
                *measures = Measures { shown: Some(shown), ..Measures::default() };
            }
        }
    }

    /// Ida e volta, em milissegundos. `None` enquanto não se sabe.
    pub fn of(&self, id: PeerId) -> Option<u32> {
        self.people.get(&id)?.shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_changes_every_five_seconds_with_the_mean() {
        let person = |round_trip: u64, connected| Person {
            round_trip: Duration::from_millis(round_trip),
            connected,
            ..crate::ui::tests::person(PeerId(1), "Leo")
        };
        let (mut pings, start) = (Pings::default(), Instant::now());
        let at = |millis| start + Duration::from_millis(millis);
        pings.follow(&[person(0, true)], at(0));
        assert_eq!(pings.of(PeerId(1)), None);
        // A primeira medida aparece na hora.
        pings.follow(&[person(40, true)], at(100));
        assert_eq!(pings.of(PeerId(1)), Some(40));
        pings.follow(&[person(100, true)], at(2000));
        pings.follow(&[person(50, true)], at(4900));
        assert_eq!(pings.of(PeerId(1)), Some(40));
        pings.follow(&[person(60, true)], at(5000));
        assert_eq!(pings.of(PeerId(1)), Some(70));
        pings.follow(&[person(60, false)], at(5100));
        assert_eq!(pings.of(PeerId(1)), None);
    }
}
