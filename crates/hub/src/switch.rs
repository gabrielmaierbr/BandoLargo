//! A central do repasse: leva pacotes entre quem está no mesmo canal de voz, e só entre eles.

use std::collections::HashMap;
use std::hash::Hash;
use std::time::{Duration, Instant};

use bandolargo_protocol::{
    Number, PublicKey, READY_WORD, Relayed, Ticket, read_relayed, wrap_relayed,
};

/// Sem sinal por este tempo, nada mais é repassado a este programa.
const SILENCE: Duration = Duration::from_secs(45);
/// E depois deste, o bilhete é esquecido.
/// Depois de sair, para a despedida chegar aos outros.
const FAREWELL: Duration = Duration::from_secs(2);
const FORGET: Duration = Duration::from_secs(3600);
/// De uma pessoa para outra, em bytes por segundo: voz de sobra, e uma tela mais simples.
const RATE: f64 = 500_000.0;
/// O mesmo quando ela é o único caminho: 16 Mb/s.
const ONLY_WAY: f64 = 2_000_000.0;
/// Os pacotes de voz são pequenos. Passam mesmo quando a tela já gastou a cota.
const SMALL: usize = 400;
/// Bilhetes de uma mesma pessoa.
const MOST_EACH: usize = 4;

struct Seat<P> {
    ticket: Ticket,
    who: PublicKey,
    room: i64,
    place: Option<P>,
    heard: Instant,
    /// Saiu do canal, e só falta se despedir.
    until: Option<Instant>,
    /// Quanto ainda cabe para cada um.
    left: HashMap<Number, (f64, Instant)>,
}

/// `P` é de onde vem um pacote.
pub struct Switch<P> {
    seats: HashMap<Number, Seat<P>>,
    places: HashMap<P, Number>,
    rate: f64,
}

impl<P> Default for Switch<P> {
    fn default() -> Self {
        Self { seats: HashMap::new(), places: HashMap::new(), rate: RATE }
    }
}

impl<P: Copy + Eq + Hash> Switch<P> {
    /// Se todos falam só por aqui, cabe mais de cada um.
    pub const fn set_only_way(&mut self, on: bool) {
        self.rate = if on { ONLY_WAY } else { RATE };
    }

    /// Aceita quem mostrar este bilhete, para falar com os do mesmo canal.
    pub fn admit(&mut self, ticket: Ticket, who: PublicKey, room: i64, now: Instant) {
        self.keep(|seat| {
            now.duration_since(seat.heard) < FORGET && seat.until.is_none_or(|until| now < until)
        });
        let number = ticket.number();
        if let Some(seat) = self.seats.get_mut(&number) {
            if seat.ticket == ticket && seat.who == who {
                (seat.room, seat.heard, seat.until) = (room, now, None);
            }
            return;
        }
        let mine = || self.seats.iter().filter(|(_, seat)| seat.who == who);
        if mine().count() >= MOST_EACH {
            let oldest = mine().min_by_key(|(_, seat)| seat.heard).map(|(number, _)| *number);
            self.keep(|seat| Some(seat.ticket.number()) != oldest);
        }
        let seat =
            Seat { ticket, who, room, place: None, heard: now, until: None, left: HashMap::new() };
        self.seats.insert(number, seat);
    }

    /// Saiu por vontade própria: ainda dá tempo de dizer tchau.
    pub fn dismiss(&mut self, ticket: Ticket, now: Instant) {
        if let Some(seat) = self.seats.values_mut().find(|seat| seat.ticket == ticket) {
            seat.until = Some(now + FAREWELL);
        }
    }

    /// Os desta pessoa em um canal.
    pub fn dismiss_from(&mut self, who: PublicKey, room: i64) {
        self.keep(|seat| seat.who != who || seat.room != room);
    }

    /// Tudo desta pessoa.
    pub fn dismiss_all(&mut self, who: PublicKey) {
        self.keep(|seat| seat.who != who);
    }

    fn keep(&mut self, wants: impl Fn(&Seat<P>) -> bool) {
        self.seats.retain(|_, seat| wants(seat));
        let seats = &self.seats;
        self.places.retain(|_, number| seats.contains_key(number));
    }

    /// O que fazer com um pacote: para onde mandar, e o quê.
    pub fn pass(&mut self, from: P, data: &[u8], now: Instant) -> Option<(P, Vec<u8>)> {
        match read_relayed(data)? {
            Relayed::Hello(ticket) => {
                let number = ticket.number();
                let seat = self.seats.get_mut(&number).filter(|seat| seat.ticket == ticket)?;
                seat.heard = now;
                // A rede pode ter trocado a porta desta pessoa no meio da conversa.
                if seat.place != Some(from) {
                    if let Some(old) = seat.place.replace(from) {
                        self.places.remove(&old);
                    }
                    self.places.insert(from, number);
                }
                Some((from, READY_WORD.to_vec()))
            }
            Relayed::Data(to, content) => {
                let (rate, burst) = (self.rate, self.rate / 2.0);
                let me = *self.places.get(&from)?;
                let is_here = |seat: &Seat<P>| {
                    now.duration_since(seat.heard) < SILENCE
                        && seat.until.is_none_or(|until| now < until)
                };
                let other = self.seats.get(&to).filter(|it| is_here(it))?;
                let (room, place) = (other.room, other.place?);
                let seat = self.seats.get_mut(&me).filter(|it| is_here(it) && it.room == room)?;
                let (left, at) = seat.left.entry(to).or_insert((burst, now));
                *left = (*left + now.duration_since(*at).as_secs_f64() * rate).min(burst);
                *at = now;
                #[allow(clippy::cast_precision_loss)]
                let after = *left - data.len() as f64;
                if after < if data.len() <= SMALL { -burst } else { 0.0 } {
                    return None;
                }
                *left = after;
                Some((place, wrap_relayed(me, content)))
            }
            Relayed::Ready => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_people_of_the_same_channel_reach_each_other() {
        let now = Instant::now();
        let mut switch = Switch::<u8>::default();
        let tickets: Vec<_> = (0..4).map(|_| Ticket::random().unwrap()).collect();
        for (at, room) in [1, 1, 2].into_iter().enumerate() {
            switch.admit(tickets[at], PublicKey([at as u8; 32]), room, now);
        }
        for (at, ticket) in tickets.iter().enumerate() {
            let known = switch.pass(at as u8, &ticket.hello(), now);
            assert_eq!(known.is_some(), at < 3, "sem bilhete aceito não há resposta");
        }
        let to = |at: usize| wrap_relayed(tickets[at].number(), b"oi");
        let from_first = wrap_relayed(tickets[0].number(), b"oi");
        assert_eq!(switch.pass(0, &to(1), now), Some((1, from_first.clone())));
        assert_eq!(switch.pass(0, &to(2), now), None, "outro canal");
        assert_eq!(switch.pass(3, &to(1), now), None, "ninguém conhece quem manda");
        // Trocou de porta: vale a nova.
        switch.pass(9, &tickets[1].hello(), now).unwrap();
        assert_eq!(switch.pass(0, &to(1), now), Some((9, from_first)));
        assert_eq!(switch.pass(1, &to(0), now), None);
        // Quem sumiu não recebe, e quem foi tirado também não.
        let later = now + SILENCE + Duration::from_secs(1);
        switch.pass(0, &tickets[0].hello(), later).unwrap();
        assert_eq!(switch.pass(0, &to(1), later), None);
        switch.pass(9, &tickets[1].hello(), later).unwrap();
        assert!(switch.pass(0, &to(1), later).is_some());
        // Quem sai ainda se despede. Quem é tirado, não.
        switch.dismiss(tickets[0], later);
        assert!(switch.pass(0, &to(1), later + Duration::from_secs(1)).is_some());
        assert_eq!(switch.pass(0, &to(1), later + FAREWELL), None);
        switch.admit(tickets[0], PublicKey([0; 32]), 1, later);
        assert!(switch.pass(0, &to(1), later).is_some());
        switch.dismiss_all(PublicKey([1; 32]));
        assert_eq!(switch.pass(0, &to(1), later), None);
        assert_eq!(switch.pass(9, &tickets[1].hello(), later), None);
    }

    #[test]
    fn a_screen_never_takes_the_place_of_the_voice() {
        let start = Instant::now();
        let mut switch = Switch::<u8>::default();
        let tickets = [Ticket::random().unwrap(), Ticket::random().unwrap()];
        for (at, ticket) in tickets.iter().enumerate() {
            switch.admit(*ticket, PublicKey([at as u8; 32]), 1, start);
            switch.pass(at as u8, &ticket.hello(), start).unwrap();
        }
        let number = tickets[1].number();
        let (screen, voice) = (wrap_relayed(number, &[0; 1100]), wrap_relayed(number, &[0; 160]));
        let (mut screens, mut voices) = (0, 0);
        // Dez segundos com quase 9 Mb/s de tela, e a voz de sempre.
        for step in 0..10_000_u64 {
            let now = start + Duration::from_millis(step);
            screens += u32::from(switch.pass(0, &screen, now).is_some());
            if step % 20 == 0 {
                voices += u32::from(switch.pass(0, &voice, now).is_some());
            }
        }
        assert_eq!(voices, 500);
        assert!((3_500..5_200).contains(&screens), "{screens}");
    }
}
