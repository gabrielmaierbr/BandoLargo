//! A central do repasse: leva pacotes entre quem está no mesmo canal de voz, e só entre eles.

use std::collections::HashMap;
use std::hash::Hash;
use std::time::{Duration, Instant};

use bandolargo_protocol::{
    LentPass, Number, PublicKey, READY_WORD, Relayed, Ticket, read_relayed, wrap_relayed,
};

/// Sem sinal por este tempo, nada mais é repassado a este programa.
const SILENCE: Duration = Duration::from_secs(45);
/// E depois deste, o bilhete é esquecido.
/// Depois de sair, para a despedida chegar aos outros.
const FAREWELL: Duration = Duration::from_secs(2);
const FORGET: Duration = Duration::from_secs(3600);
/// De uma pessoa para outra, em bytes por segundo: voz de sobra, e uma tela mais simples.
const RATE: f64 = 500_000.0;
/// O mesmo quando ela é o único caminho: 30 Mb/s. A maior tela tem 20, e há a câmera e a folga dos
/// pacotes.
const ONLY_WAY: f64 = 3_750_000.0;
/// Os pacotes de voz são pequenos. Passam mesmo quando a tela já gastou a cota.
const SMALL: usize = 400;
/// Bilhetes de uma mesma pessoa.
const MOST_EACH: usize = 4;
/// Pessoas de uma vez em uma sala emprestada.
const MOST_GUESTS: usize = 16;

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
    /// As salas de fora que passam por aqui, com o número de cada uma. É sempre negativo, para não
    /// se confundir com um canal.
    lent: HashMap<LentPass, i64>,
}

impl<P> Default for Switch<P> {
    fn default() -> Self {
        Self { seats: HashMap::new(), places: HashMap::new(), rate: RATE, lent: HashMap::new() }
    }
}

impl<P: Copy + Eq + Hash> Switch<P> {
    /// Se todos falam só por aqui, cabe mais de cada um.
    pub const fn set_only_way(&mut self, on: bool) {
        self.rate = if on { ONLY_WAY } else { RATE };
    }

    /// Aceita, em cada uma destas salas, quem tiver a senha dela.
    pub fn lend(&mut self, rooms: impl IntoIterator<Item = (LentPass, i64)>) {
        self.lent = rooms.into_iter().map(|(pass, id)| (pass, -id.abs().max(1))).collect();
        let rooms: Vec<_> = self.lent.values().copied().collect();
        self.keep(|seat| seat.room >= 0 || rooms.contains(&seat.room));
    }

    /// Quem chega com a senha de uma sala emprestada.
    fn visit(&mut self, pass: &LentPass, ticket: Ticket, now: Instant) {
        let number = ticket.number();
        let Some(room) = self.lent.get(pass).copied() else { return };
        if self.seats.contains_key(&number) {
            return;
        }
        self.keep(|seat| seat.room >= 0 || now.duration_since(seat.heard) < SILENCE);
        if self.seats.values().filter(|seat| seat.room == room).count() < MOST_GUESTS {
            // Quem ela é não importa aqui, nem se sabe. O número serve para não a confundir.
            let mut who = [0; 32];
            who[..8].copy_from_slice(&number);
            self.admit(ticket, PublicKey(who), room, now);
        }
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
        let relayed = read_relayed(data)?;
        if let Relayed::Visit(pass, ticket) = &relayed {
            self.visit(pass, *ticket, now);
        }
        match relayed {
            Relayed::Hello(ticket) | Relayed::Visit(_, ticket) => {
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
                let me = *self.places.get(&from)?;
                let is_here = |seat: &Seat<P>| {
                    now.duration_since(seat.heard) < SILENCE
                        && seat.until.is_none_or(|until| now < until)
                };
                let other = self.seats.get(&to).filter(|it| is_here(it))?;
                let (room, place) = (other.room, other.place?);
                // Em uma sala emprestada, este é sempre o único caminho.
                let rate = if room < 0 { ONLY_WAY } else { self.rate };
                let burst = rate / 2.0;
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

    /// Com a senha do convite se fala com os da sala, e com mais ninguém.
    #[test]
    fn a_lent_room_is_apart_from_everything_else() {
        let (now, mut switch) = (Instant::now(), Switch::<usize>::default());
        let tickets = [(); 4].map(|()| Ticket::random().unwrap());
        switch.lend([([1; 12], 1), ([2; 12], 2)]);
        switch.admit(tickets[3], PublicKey([9; 32]), 1, now);
        let _ = switch.pass(3, &tickets[3].hello(), now);
        let passes = [[1; 12], [1; 12], [2; 12]];
        for (at, pass) in passes.iter().enumerate() {
            assert_eq!(
                switch.pass(at, &tickets[at].visit(pass), now),
                Some((at, READY_WORD.into()))
            );
        }
        assert!(switch.pass(7, &Ticket::random().unwrap().visit(&[3; 12]), now).is_none());
        let mut reaches =
            |to: usize| switch.pass(0, &wrap_relayed(tickets[to].number(), b"oi"), now).is_some();
        assert_eq!([1, 2, 3].map(&mut reaches), [true, false, false]);
        // Cheia, ninguém mais entra. Esquecida, todos saem.
        let more = (0..20).filter(|at| {
            let ticket = Ticket::random().unwrap();
            switch.pass(100 + at, &ticket.visit(&[1; 12]), now).is_some()
        });
        assert_eq!(more.count(), MOST_GUESTS - 2);
        switch.lend([([2; 12], 2)]);
        assert!(switch.pass(0, &wrap_relayed(tickets[1].number(), b"oi"), now).is_none());
    }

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

        // Quando é o único caminho, a maior tela passa inteira: 27 Mb/s com a folga.
        switch.set_only_way(true);
        let all = (10_000..20_000)
            .flat_map(|step| [step; 3])
            .all(|step| switch.pass(0, &screen, start + Duration::from_millis(step)).is_some());
        assert!(all);
    }
}
