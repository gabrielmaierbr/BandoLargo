//! Liga duas pessoas quando a rede de uma delas troca de porta para cada destino.
//!
//! O endereço que o servidor de fora viu não serve para mais ninguém, e adivinhar a porta certa
//! entre 64 mil demoraria demais. Então quem está nessa rede abre muitas portas ao mesmo tempo, e
//! o outro lado procura até acertar uma qualquer. Com 256 abertas, mil e duzentas tentativas
//! acertam 99 de cada 100 vezes. Se as duas redes forem assim, não há o que fazer.
//!
//! Há redes que respondem igual aos servidores e trocam a porta para as pessoas. Quando as duas
//! parecem comuns e a ligação não se forma, cada lado faz as duas partes.
//!
//! Só começa quando a ligação comum não se formou.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use crate::Result;
use crate::sockets::Sockets;

/// Portas abertas de uma vez. Algumas operadoras não dão muito mais que isto a cada cliente.
pub const HOLES: usize = 256;
/// O conteúdo não importa. Quem prova de quem é o caminho é a conexão, depois.
pub const KNOCK: &[u8] = b"bando";
/// Sem uso por este tempo, as portas se fecham.
pub const KEEP: Duration = Duration::from_secs(8);
/// Quantas tentativas, e o intervalo entre elas. Roteadores simples guardam poucos milhares de
/// caminhos, e muitos de uma vez parecem ataque.
const TRIES: usize = 1200;
const EVERY: Duration = Duration::from_micros(6500);
/// A cada tantas, uma perto das portas já vistas: há redes que as dão em sequência.
const NEAR: usize = 3;
/// A ligação comum costuma levar menos que isto. Quem abre começa antes de quem procura.
const OPEN_AFTER: Duration = Duration::from_millis(1200);
const SEEK_AFTER: Duration = Duration::from_millis(2200);
/// Um pacote pode se perder, e o caminho também se fecha sem uso.
const OPEN_AGAIN: Duration = Duration::from_secs(3);
/// As duas redes parecem comuns: dá mais tempo à ligação de sempre.
const BOTH_AFTER: Duration = Duration::from_millis(2500);
const TURN: Duration = Duration::from_millis(15);
/// Caminhos achados que contam. Os outros só dariam trabalho.
const ENOUGH: usize = 4;

/// O que cabe a este lado.
#[derive(Debug, PartialEq, Eq)]
enum Part {
    Open(SocketAddr),
    Seek(Vec<SocketAddr>),
    /// Não se sabe qual das duas redes atrapalha.
    Both(SocketAddr, Vec<SocketAddr>),
}

/// Compara como cada lado é visto de fora. `None` se a ligação comum é o que há.
fn part(mine: &[SocketAddr], theirs: &[SocketAddr]) -> Option<Part> {
    let theirs: Vec<_> = theirs.iter().copied().filter(SocketAddr::is_ipv4).collect();
    let (my, their) = (mine.first()?, theirs.first()?);
    // Atrás do mesmo roteador, muitos nem devolvem o que sai para o próprio endereço.
    if my.ip() == their.ip() {
        return None;
    }
    match (mine.len() > 1, theirs.len() > 1) {
        (true, false) => Some(Part::Open(*their)),
        (false, true) => Some(Part::Seek(theirs)),
        (false, false) => Some(Part::Both(*their, theirs)),
        (true, true) => None,
    }
}

pub struct Dig {
    part: Part,
    since: Instant,
    opened: Option<Instant>,
    ports: Vec<u16>,
    tried: usize,
    found: usize,
}

impl Dig {
    pub fn new(mine: &[SocketAddr], theirs: &[SocketAddr], now: Instant) -> Option<Self> {
        let part = part(mine, theirs)?;
        let ports = match &part {
            Part::Open(_) => Vec::new(),
            Part::Seek(seen) | Part::Both(_, seen) => ports(seen, random_ports().ok()?),
        };
        Some(Self { part, since: now, opened: None, ports, tried: 0, found: 0 })
    }

    /// Faz a sua parte. Devolve quando voltar, e as portas daqui que o outro lado acertou.
    pub fn work(&mut self, sockets: &mut Sockets, now: Instant) -> (Instant, Vec<SocketAddr>) {
        let late = if matches!(self.part, Part::Both(..)) { BOTH_AFTER } else { Duration::ZERO };
        let start = self.since + late;
        let mut hits = Vec::new();
        let mut wake = now + TURN;
        if let Part::Open(them) | Part::Both(them, _) = &self.part {
            if now < start + OPEN_AFTER {
                return (start + OPEN_AFTER, Vec::new());
            }
            if self.opened.is_none_or(|at| now.duration_since(at) > OPEN_AGAIN) {
                self.opened = Some(now);
                sockets.open_holes(*them);
            }
            hits = sockets.hits(them.ip());
            hits.truncate(ENOUGH - self.found);
            self.found += hits.len();
        }
        if let Part::Seek(seen) | Part::Both(_, seen) = &self.part {
            let Some(elapsed) = now.checked_duration_since(start + SEEK_AFTER) else {
                wake = if hits.is_empty() && self.opened.is_none() {
                    start + SEEK_AFTER
                } else {
                    wake
                };
                return (wake, hits);
            };
            let due = (elapsed.as_micros() / EVERY.as_micros()) as usize;
            // Algumas operadoras também trocam o endereço: a vez é de um de cada vez.
            let mut places: Vec<_> = seen.iter().map(SocketAddr::ip).collect();
            places.dedup();
            for (at, port) in self.ports.iter().enumerate().take(due).skip(self.tried) {
                sockets.seek(SocketAddr::new(places[at % places.len()], *port));
            }
            self.tried = self.tried.max(due.min(self.ports.len()));
        }
        (wake, hits)
    }
}

/// Portas que um roteador pode dar.
const FIRST: u16 = 1024;

fn random_ports() -> Result<Vec<u16>> {
    let mut bytes = vec![0; TRIES * 4];
    aws_lc_rs::rand::fill(&mut bytes).map_err(|_| "sem números aleatórios")?;
    let (pairs, _) = bytes.as_chunks::<2>();
    Ok(pairs.iter().map(|pair| u16::from_be_bytes(*pair)).filter(|port| *port >= FIRST).collect())
}

/// Em que ordem tentar, sem repetir: as sorteadas, e entre elas as vizinhas das já vistas.
fn ports(seen: &[SocketAddr], random: Vec<u16>) -> Vec<u16> {
    let mut near = (1..=u16::MAX).flat_map(|step| {
        seen.iter().flat_map(move |address| {
            [address.port().checked_add(step), address.port().checked_sub(step)]
        })
    });
    let mut random = random.into_iter();
    let mut is_new = vec![true; usize::from(u16::MAX) + 1];
    let mut order = Vec::with_capacity(TRIES);
    while order.len() < TRIES {
        let next = if order.len() % NEAR == NEAR - 1 {
            near.by_ref().flatten().find(|port| *port >= FIRST && is_new[usize::from(*port)])
        } else {
            random.find(|port| is_new[usize::from(*port)])
        };
        let Some(port) = next else { break };
        is_new[usize::from(port)] = false;
        order.push(port);
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> SocketAddr {
        text.parse().unwrap()
    }

    #[test]
    fn each_side_knows_its_part() {
        let steady = [at("200.1.2.3:41000")];
        let shifty = [at("201.4.5.6:50000"), at("201.4.5.6:50007")];
        assert_eq!(part(&steady, &shifty), Some(Part::Seek(shifty.to_vec())));
        assert_eq!(part(&shifty, &steady), Some(Part::Open(steady[0])));
        // As duas parecem comuns: se nada se formar, cada lado faz as duas partes.
        let other = at("9.9.9.9:1");
        assert_eq!(part(&steady, &[other]), Some(Part::Both(other, vec![other])));
        // As duas trocam de porta, uma sem resposta de fora, e as duas atrás do mesmo roteador.
        assert_eq!(part(&shifty, &[at("9.9.9.9:1"), at("9.9.9.9:2")]), None);
        assert_eq!(part(&shifty, &[]), None);
        assert_eq!(part(&shifty, &[at("201.4.5.6:700")]), None);
    }

    #[test]
    fn tries_many_ports_and_none_twice() {
        let seen = [at("201.4.5.6:65530"), at("201.4.5.6:1030")];
        let order = ports(&seen, random_ports().unwrap());
        assert_eq!(order.len(), TRIES);
        assert!(order.iter().all(|port| *port >= FIRST));
        assert!(order.contains(&65531) && order.contains(&1031) && order.contains(&1029));
        let mut unique = order.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), TRIES);
    }
}
