//! A sala continua quando alguém cai, inclusive o anfitrião.
//!
//! - Quem caiu guarda o lugar por um minuto e volta sozinho.
//! - O anfitrião que sai passa a sala antes. O que cai é substituído se a maioria concordar que
//!   ele sumiu, para nunca haver dois ao mesmo tempo.

use std::collections::{HashMap, HashSet};
use std::thread;
use std::time::{Duration, Instant};

use nekoyobu_domain::has_majority;
use nekoyobu_protocol::{Control, Member, PeerId, Reply, Request, Response};

use super::{Command, Hosting, Node};
use crate::peer::Peer;
use crate::snapshot::{About, End, Event, Why};

/// Quanto tempo o lugar de quem caiu fica guardado.
const KEEP_PLACE: Duration = Duration::from_secs(60);
/// Quanto um amigo tem para se ligar depois de bater.
const FIRST_WAIT: Duration = Duration::from_secs(30);
/// Intervalo entre as tentativas de voltar.
const RETRY: Duration = Duration::from_secs(3);
/// Espera pelo novo anfitrião antes de sair assim mesmo.
const HANDOVER_LIMIT: Duration = Duration::from_secs(3);

/// Resposta a uma tentativa de voltar.
pub struct Returned(Option<Reply>);

#[derive(Default)]
pub struct Continuity {
    /// Quem caiu, e quando.
    missing: HashMap<PeerId, Instant>,
    /// Desde quando estou sem anfitrião.
    orphan: Option<Instant>,
    /// Quem mais diz que perdeu o anfitrião.
    witnesses: HashSet<PeerId>,
    /// Tentativa de voltar em andamento.
    returning: Option<Peer>,
    next_try: Option<Instant>,
    /// Para quem a sala está sendo passada.
    successor: Option<PeerId>,
    /// Novo anfitrião que se anunciou antes de eu saber da troca.
    early: Option<(PeerId, u64)>,
    /// Saio assim que a sala tiver outro anfitrião, ou neste prazo.
    leaving: Option<Instant>,
    /// Conexões de quem foi tirado, até o aviso chegar.
    dismissed: Vec<(Peer, Instant)>,
}

impl Continuity {
    pub fn is_missing(&self, id: PeerId) -> bool {
        self.missing.contains_key(&id)
    }

    pub const fn is_orphan(&self) -> bool {
        self.orphan.is_some()
    }

    /// A sala está sendo passada a outra pessoa.
    pub const fn is_handing_over(&self) -> bool {
        self.successor.is_some() || self.leaving.is_some()
    }

    pub fn forget(&mut self, id: PeerId) {
        self.missing.remove(&id);
        self.witnesses.remove(&id);
    }

    pub fn dismiss(&mut self, peer: Peer) {
        self.dismissed.push((peer, Instant::now() + super::FAREWELL));
    }
}

impl Node {
    pub(super) fn keep_alive(&mut self, now: Instant) -> Option<End> {
        self.finish_dismissals(now);
        if self.continuity.leaving.is_some_and(|limit| now > limit) {
            return Some(End::Mine);
        }
        if self.is_host() {
            let gone: Vec<_> = self
                .continuity
                .missing
                .iter()
                .filter(|(_, since)| now.duration_since(**since) > KEEP_PLACE)
                .map(|(id, _)| *id)
                .collect();
            for id in &gone {
                self.remove_member(*id);
            }
            if self.network.pair {
                // Não há quem mais esperar.
                let is_alone = self.members.len() == 1;
                let is_late = now.duration_since(self.born) > FIRST_WAIT;
                let end = if gone.is_empty() { End::NoDirectPath(Why::Unknown) } else { End::Lost };
                return (is_alone && (is_late || !gone.is_empty())).then_some(end);
            }
            if !gone.is_empty() {
                self.announce();
            }
            // Longe da maioria, a sala pode ter seguido com outro anfitrião.
            if !has_majority(self.present(), self.members.len()) {
                self.try_to_return(now);
            }
            return None;
        }
        let since = self.continuity.orphan?;
        self.broadcast(&Control::HostLost { epoch: self.epoch });
        self.elect();
        if self.is_host() {
            return None;
        }
        // Com mais alguém na linha a conversa segue, e as tentativas também.
        if self.present() == 1 && now.duration_since(since) > KEEP_PLACE {
            return Some(End::Lost);
        }
        self.try_to_return(now);
        None
    }

    /// Eu e quem está ligado a mim.
    pub(super) fn present(&self) -> usize {
        1 + self.members.iter().filter(|member| self.is_connected(member.id)).count()
    }

    fn finish_dismissals(&mut self, now: Instant) {
        for (mut peer, until) in std::mem::take(&mut self.continuity.dismissed) {
            peer.poll(&mut self.sockets, now, &mut Vec::new());
            if now < until {
                self.continuity.dismissed.push((peer, until));
            } else {
                peer.close(&mut self.sockets);
            }
        }
    }

    /// Como anfitrião, a conexão com `id` caiu.
    pub(super) fn missed(&mut self, id: PeerId) {
        // Quem nem chegou a entrar não tem lugar para guardar.
        if self.members.iter().any(|member| member.id == id) {
            self.continuity.missing.insert(id, Instant::now());
        }
        self.review_heir(id);
    }

    pub(super) fn said_goodbye(&mut self, id: PeerId) {
        if self.is_host() {
            if self.remove_member(id) {
                self.announce();
            }
            self.review_heir(id);
        } else if id == self.host {
            // Saiu sem passar a sala: os que ficaram decidem.
            self.peers.retain(|peer| peer.member.id != id);
            self.lost_host();
        } else {
            self.peers.retain(|peer| peer.member.id != id);
        }
    }

    pub(super) fn lost_host(&mut self) {
        let now = Instant::now();
        self.continuity.missing.insert(self.host, now);
        self.continuity.orphan.get_or_insert(now);
        self.continuity.next_try = Some(now);
    }

    pub(super) fn heard_host_lost(&mut self, from: PeerId, epoch: u64) {
        if epoch == self.epoch && self.members.iter().any(|member| member.id == from) {
            self.continuity.witnesses.insert(from);
            self.elect();
        }
    }

    /// Com a maioria de acordo, assume o mais antigo entre os que ficaram.
    fn elect(&mut self) {
        if self.continuity.orphan.is_none() {
            return;
        }
        let agrees = |id: PeerId| {
            id == self.me.id || (self.continuity.witnesses.contains(&id) && self.is_connected(id))
        };
        let mut present = self.members.iter().map(|member| member.id).filter(|id| agrees(*id));
        let (first, others) = (present.next(), present.count());
        if first == Some(self.me.id) && has_majority(1 + others, self.members.len()) {
            self.take_over();
        }
    }

    /// Passo a ser o anfitrião.
    fn take_over(&mut self) {
        // O convite continua o mesmo, para quem o guardou.
        self.hosting = Some(Hosting::open(&self.network, self.secret.clone()));
        self.epoch += 1;
        self.settle(self.me.id);
        self.meet();
        let now = Instant::now();
        for member in &self.members {
            if member.id != self.me.id && !self.is_connected(member.id) {
                self.continuity.missing.entry(member.id).or_insert(now);
            }
        }
        self.broadcast(&Control::NewHost { epoch: self.epoch, addresses: Vec::new() });
        self.announce();
        self.publish();
    }

    /// Fecha a porta e esquece quem ainda estava entrando por ela.
    pub(super) fn stop_hosting(&mut self) {
        if let Some(hosting) = self.hosting.take() {
            self.peers.retain(|peer| peer.connected);
            drop(hosting);
        }
    }

    /// A sala tem anfitrião certo de novo.
    fn settle(&mut self, host: PeerId) {
        let changed = self.host != host;
        self.host = host;
        self.continuity.orphan = None;
        self.continuity.witnesses.clear();
        self.continuity.returning = None;
        self.continuity.successor = None;
        self.continuity.early = None;
        self.continuity.missing.remove(&host);
        if changed {
            self.board.tell(Event::HostChanged(host));
        }
    }

    /// Alguém diz que assumiu. Só vale se eu também estou sem anfitrião, ou se ele avisou.
    pub(super) fn new_host(&mut self, from: PeerId, epoch: u64) {
        if epoch <= self.epoch || self.members.iter().all(|member| member.id != from) {
            return;
        }
        let expected = self.continuity.successor == Some(from);
        if !expected && self.continuity.orphan.is_none() {
            self.continuity.early = Some((from, epoch));
            return;
        }
        self.epoch = epoch;
        self.stop_hosting();
        self.settle(from);
        if self.continuity.leaving.is_some() {
            // Tarefa cumprida: sai na próxima volta.
            self.continuity.leaving = Some(Instant::now());
        }
        self.publish();
    }

    /// O anfitrião escolheu quem o substitui.
    pub(super) fn handed_over(&mut self, to: PeerId) {
        if to == self.me.id {
            self.take_over();
            return;
        }
        self.continuity.successor = Some(to);
        if let Some((from, epoch)) = self.continuity.early.take()
            && from == to
        {
            self.new_host(from, epoch);
        }
    }

    pub(super) fn hand_over(&mut self, to: PeerId) {
        if to != self.me.id && self.is_connected(to) {
            self.continuity.successor = Some(to);
            self.broadcast(&Control::Handover { to });
        }
    }

    /// Estou saindo, e quem ia ficar com a sala também foi embora. Passa a outra pessoa ou, sem
    /// ninguém, sai já: ficar atendendo prenderia aqui quem voltasse nesse meio tempo.
    fn review_heir(&mut self, gone: PeerId) {
        if self.continuity.leaving.is_none() || self.continuity.successor != Some(gone) {
            return;
        }
        self.continuity.successor = None;
        match self.members.iter().map(|m| m.id).find(|id| self.is_connected(*id)) {
            Some(heir) => self.hand_over(heir),
            None => {
                self.stop_hosting();
                self.continuity.leaving = Some(Instant::now());
            }
        }
    }

    /// Devolve se ainda há algo a esperar antes de sair.
    pub(super) fn start_leaving(&mut self) -> bool {
        if self.continuity.leaving.is_some() {
            return true;
        }
        if self.network.pair {
            return false;
        }
        let heir = self.members.iter().map(|m| m.id).find(|id| self.is_connected(*id));
        let Some(heir) = heir.filter(|_| self.is_host()) else { return false };
        self.hand_over(heir);
        self.continuity.leaving = Some(Instant::now() + HANDOVER_LIMIT);
        true
    }

    /// Procura o anfitrião do momento nos pontos de encontro.
    fn try_to_return(&mut self, now: Instant) {
        if self.continuity.returning.is_some()
            || self.continuity.next_try.is_some_and(|at| now < at)
            || self.sockets.unplugged
        {
            return;
        }
        self.continuity.next_try = Some(now + RETRY);
        let host = Member { id: PeerId(0), name: String::new(), addresses: Vec::new() };
        let sink = Box::new(crate::room::LateSink);
        let Ok((offer, peer)) = Peer::offer(host, sink, &self.sockets) else { return };
        self.continuity.returning = Some(peer);
        let request = Request {
            secret: self.pass.clone(),
            returning: Some(self.me.id),
            name: self.me.name.clone(),
            addresses: Vec::new(),
            offer,
            key: self.network.identity.as_ref().map(|identity| identity.key()),
            proof: None,
            approach: None,
        };
        let (commands, network) = (self.commands.clone(), self.network.clone());
        thread::spawn(move || {
            // Quem atender pode ser de outra sala. Só serve quem reconhecer a senha.
            let reply = match network.knock(&request.secret, &request, || {}) {
                Ok(Response::Accepted(reply)) => Some(*reply),
                _ => None,
            };
            let _ = commands.send(Command::Returned(Box::new(Returned(reply))));
        });
    }

    pub(super) fn returned(&mut self, Returned(reply): Returned) {
        let Some(mut peer) = self.continuity.returning.take() else { return };
        let Some(reply) = reply else { return };
        // Uma sala mais antiga que a minha é a que ficou para trás.
        let useful = self.continuity.orphan.is_some() || self.is_host();
        if !useful || reply.epoch < self.epoch || (self.is_host() && reply.epoch == self.epoch) {
            return;
        }
        if peer.accept(&reply.answer, &self.sockets.public()).is_err() {
            return;
        }
        let host = reply.host.id;
        if self.is_host() {
            // Quem ainda estava comigo vai junto.
            self.broadcast(&Control::Handover { to: host });
            self.stop_hosting();
            self.continuity.missing.clear();
        }
        peer.member = reply.host.clone();
        peer.replace_sink((self.sinks)(host));
        self.peers.retain(|peer| peer.member.id != host);
        self.peers.push(peer);
        if self.members.iter().all(|member| member.id != host) {
            self.members.push(reply.host);
        }
        self.pass = reply.pass;
        self.about = About { name: reply.room, owner: reply.owner, keeping: reply.keeping };
        self.epoch = reply.epoch;
        if self.host != host {
            self.settle(host);
        }
        // Continua sem anfitrião até a conexão nova ficar pronta.
        self.continuity.orphan.get_or_insert_with(Instant::now);
        self.continuity.next_try = Some(Instant::now() + 5 * RETRY);
    }

    pub(super) fn back_with_host(&mut self) {
        if self.continuity.orphan.is_some() {
            self.settle(self.host);
        }
    }
}
