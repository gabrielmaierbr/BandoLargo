//! O que só o anfitrião faz: receber, apresentar, aprovar e tirar pessoas.

use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use bandolargo_domain::{MAX_PEOPLE, has_majority};
use bandolargo_protocol::{
    Control, Invite, Member, PeerId, PublicKey, Refusal, Reply, Request, clean_name, random_secret,
    same_secret,
};

use super::{Command, Node};
use crate::Network;
use crate::entrance::{DECISION, Knock};
use crate::identity::is_knock_of;
use crate::meeting::{Meeting, Status};
use crate::peer::Peer;
use crate::snapshot::{About, Event, Reach};

/// Tempo para uma troca de anfitrião em andamento terminar.
const CONFLICT_LIMIT: Duration = Duration::from_secs(5);

/// Existe enquanto esta pessoa for a anfitriã.
pub struct Hosting {
    pub invite: Invite,
    /// Pontos de encontro, e a situação de cada um.
    servers: Vec<String>,
    status: Vec<Status>,
    /// Algum já atendeu.
    met: bool,
    /// Desde quando outra pessoa atende por este convite.
    conflict: Option<Instant>,
    /// Em cada servidor, para quem tem o convite, e para quem caiu e volta com a senha da sala.
    meetings: Vec<[Option<Meeting>; 2]>,
    /// Quem chega precisa ser aceito.
    pub approval: bool,
    waiting: Vec<(PeerId, Knock, Instant)>,
}

/// A chave de quem bate, se a prova confere.
pub fn proven_key(request: &Request) -> Option<PublicKey> {
    let (key, proof) = (request.key?, request.proof.as_deref()?);
    is_knock_of(key, proof, &request.secret, &request.offer).then_some(key)
}

impl Hosting {
    pub fn open(network: &Network, secret: String) -> Self {
        let servers = network.meeting.clone();
        Self {
            // As versões até a 0.8.0 só procuram a sala no servidor que está no convite.
            invite: Invite {
                addresses: Vec::new(),
                secret,
                server: servers.first().cloned(),
                lent: network.lent.clone(),
            },
            status: vec![Status::Connecting; servers.len()],
            meetings: servers.iter().map(|_| [None, None]).collect(),
            servers,
            met: false,
            conflict: None,
            approval: network.approval,
            waiting: Vec::new(),
        }
    }

    /// Atende em todos os pontos de encontro com as senhas atuais.
    pub fn meet(&mut self, pass: &str, epoch: u64, commands: &Sender<Command>) {
        let secrets = [self.invite.secret.as_str(), pass];
        for (place, (server, meetings)) in self.servers.iter().zip(&mut self.meetings).enumerate() {
            for (index, (meeting, secret)) in meetings.iter_mut().zip(secrets).enumerate() {
                if meeting.as_ref().is_some_and(|meeting| meeting.secret == secret) {
                    continue;
                }
                let shared = index == 1;
                if !shared {
                    // O convite novo só vale quando a sala dele abrir.
                    self.status[place] = Status::Connecting;
                    self.conflict = None;
                }
                let (server, secret) = ((place, server.clone()), secret.to_owned());
                *meeting = Meeting::open(server, secret, pass, shared, epoch, commands.clone());
            }
        }
    }

    pub fn reach(&self) -> Reach {
        let has = |wanted| self.status.contains(&wanted);
        if has(Status::Online) {
            Reach::Meeting
        } else if self.met {
            Reach::MeetingLost
        } else if has(Status::Connecting) {
            Reach::Checking
        } else {
            Reach::MeetingDown
        }
    }

    /// Convite pronto para mandar. Espera um servidor responder, ou todos falharem.
    pub fn ready_invite(&self) -> Option<Invite> {
        (self.reach() != Reach::Checking).then(|| self.invite.clone())
    }

    pub fn waiting(&self) -> impl Iterator<Item = (PeerId, &Knock)> {
        self.waiting.iter().map(|(id, knock, _)| (*id, knock))
    }
}

impl Node {
    pub(super) fn manage(&mut self, command: Command) {
        match command {
            Command::Knock(knock) => self.greet(*knock),
            Command::NewInvite => {
                self.renew_invite();
                self.publish();
            }
            Command::SetApproval(on) => {
                if let Some(hosting) = &mut self.hosting {
                    hosting.approval = on;
                }
                self.network.approval = on;
                self.publish();
            }
            Command::Decide(id, yes) => self.decide(id, yes),
            Command::Remove(id) => self.expel(id),
            Command::MakeHost(id) => self.hand_over(id),
            Command::Rename(name) => self.rename(&name),
            Command::Meeting(place, status) => self.met(place, status),
            _ => {}
        }
    }

    fn met(&mut self, place: usize, status: Status) {
        let Some(hosting) = &mut self.hosting else { return };
        let Some(known) = hosting.status.get_mut(place) else { return };
        *known = status;
        if status == Status::Online {
            hosting.met = true;
        }
        // Basta outra pessoa atender em um deles para haver duas salas com o mesmo convite.
        if hosting.status.contains(&Status::Taken) {
            hosting.conflict.get_or_insert_with(Instant::now);
            // Logo se resolve: nada a contar aos outros ainda.
            return;
        }
        if status == Status::Online {
            hosting.conflict = None;
            self.conflicts = 0;
        }
        self.share_invite();
        self.publish();
    }

    /// Outra pessoa atende por este convite. Sem ninguém aqui, a sala é a dela: devolve que é
    /// hora de ir para lá. Com gente, a conversa segue com um convite novo.
    pub(super) fn review_conflict(&mut self, now: Instant) -> bool {
        let Some(since) = self.hosting.as_ref().and_then(|hosting| hosting.conflict) else {
            return false;
        };
        if self.members.len() == 1 {
            return true;
        }
        // Um anfitrião isolado também vê isto, até perceber que ficou sozinho.
        let settled =
            now.duration_since(since) > CONFLICT_LIMIT && !self.continuity.is_handing_over();
        // Um canal tem uma conversa só: vai todo mundo para a outra, um de cada vez.
        if self.network.only.is_some() {
            return settled;
        }
        let settled = settled && has_majority(self.present(), self.members.len());
        if settled {
            self.renew_invite();
            self.publish();
        }
        false
    }

    /// Atende no ponto de encontro com o convite e a senha de agora.
    pub fn meet(&mut self) {
        if let Some(hosting) = &mut self.hosting {
            hosting.meet(&self.pass, self.epoch, &self.commands);
        }
    }

    /// A senha que o servidor deu a este canal. Os que estão aqui ficam.
    pub(super) fn use_secret(&mut self, secret: String) {
        if self.secret == secret {
            return;
        }
        let Some(hosting) = &mut self.hosting else { return };
        hosting.invite.secret.clone_from(&secret);
        self.secret = secret;
        self.meet();
        self.share_invite();
    }

    fn renew_invite(&mut self) {
        if let Some(hosting) = &mut self.hosting
            && let Ok(secret) = random_secret()
        {
            hosting.invite.secret.clone_from(&secret);
            self.secret = secret;
        }
        self.meet();
        self.share_invite();
    }

    pub(super) fn share_invite(&mut self) {
        if let Some(invite) = self.hosting.as_ref().and_then(Hosting::ready_invite) {
            let message = Control::Invite(invite.in_old_words());
            self.broadcast(&message);
        }
    }

    fn greet(&mut self, knock: Knock) {
        let request = &knock.request;
        // Quem caiu volta com a senha da sala, sem depender do convite nem de aprovação.
        let known = |id: PeerId| id != self.me.id && self.members.iter().any(|m| m.id == id);
        let returning =
            request.returning.filter(|id| known(*id) && same_secret(&self.pass, &request.secret));
        // O ponto de encontro leva ao anfitrião do momento, que pode já ser o certo. Trocar uma
        // ligação que funciona a derrubaria. Se ela caiu mesmo, logo se percebe.
        if returning.is_some_and(|id| self.is_connected(id)) {
            let _ = knock.answer(Err(Refusal::Denied));
            return;
        }
        let is_known = proven_key(request).is_some_and(|key| self.network.known.contains(&key));
        // Em um canal, quem decide é o servidor. A dois, a porta já é só do amigo.
        let is_open = is_known || self.network.only.is_some() || self.network.pair;
        let Some(hosting) = &mut self.hosting else { return };
        let invited = request.returning.is_none() && hosting.invite.accepts(&request.secret);
        let is_blocked = match request.key {
            Some(key) => self.network.refuses(key),
            None => self.network.only.is_some(),
        };
        if !invited && returning.is_none() {
            let _ = knock.answer(Err(Refusal::WrongInvite));
        } else if is_blocked {
            let _ = knock.answer(Err(Refusal::Denied));
        } else if returning.is_none() && self.members.len() + hosting.waiting.len() >= MAX_PEOPLE {
            let _ = knock.answer(Err(Refusal::Full));
        } else if returning.is_none() && hosting.approval && !is_open {
            if let Ok(id) = PeerId::random()
                && knock.ask_to_wait().is_ok()
            {
                hosting.waiting.push((id, knock, Instant::now()));
                self.board.tell(Event::Arrived);
                self.publish();
            }
        } else if let Some(id) = returning.or_else(|| PeerId::random().ok()) {
            self.admit(id, knock);
        }
    }

    fn decide(&mut self, id: PeerId, yes: bool) {
        let Some(hosting) = &mut self.hosting else { return };
        let Some(index) = hosting.waiting.iter().position(|(waiting, ..)| *waiting == id) else {
            return;
        };
        let (_, knock, _) = hosting.waiting.remove(index);
        if yes {
            self.admit(id, knock);
        } else {
            let _ = knock.answer(Err(Refusal::Denied));
        }
        self.publish();
    }

    /// Esquece quem desistiu e recusa quem esperou demais.
    pub(super) fn review_arrivals(&mut self, now: Instant) {
        let Some(hosting) = &mut self.hosting else { return };
        hosting.waiting.retain(|(_, knock, _)| !knock.is_gone());
        let expired = |(_, _, since): &mut (_, _, Instant)| now.duration_since(*since) > DECISION;
        for (_, knock, _) in hosting.waiting.extract_if(.., expired) {
            let _ = knock.answer(Err(Refusal::Denied));
        }
    }

    /// Responde com uma conexão. A pessoa só aparece na sala quando ela se formar.
    fn admit(&mut self, id: PeerId, knock: Knock) {
        let request = &knock.request;
        let member =
            Member { id, name: request.name.clone(), addresses: request.addresses.clone() };
        let answer = Peer::answer(member, (self.sinks)(id), &self.sockets, &request.offer);
        // Proposta que não dá para entender: some sem resposta.
        let Ok((answer, peer)) = answer else { return };
        self.peers.retain(|peer| peer.member.id != id);
        self.peers.push(peer);
        let _ = knock.answer(Ok(Reply {
            room: self.about.name.clone(),
            owner: self.about.owner,
            keeping: self.about.keeping,
            host: self.me.clone(),
            you: id,
            epoch: self.epoch,
            pass: self.pass.clone(),
            answer,
        }));
    }

    /// A conexão com `id` ficou pronta.
    pub(super) fn welcome(&mut self, id: PeerId) {
        let Some(member) = self.peer(id).map(|peer| peer.member.clone()) else { return };
        self.continuity.forget(id);
        if let Some(known) = self.members.iter_mut().find(|known| known.id == id) {
            *known = member;
        } else {
            self.members.push(member);
            self.board.tell(Event::Joined(id));
        }
        self.announce();
    }

    /// Manda a todos quem está na sala e como voltar ou chamar mais gente.
    pub(super) fn announce(&mut self) {
        self.broadcast(&Control::Members(self.members.clone()));
        self.broadcast(&Control::Pass(self.pass.clone()));
        self.share_about();
        self.share_invite();
    }

    fn share_about(&mut self) {
        let About { name, owner, keeping } = self.about.clone();
        self.broadcast(&Control::Room { name, owner, keeping });
    }

    fn rename(&mut self, name: &str) {
        let name = clean_name(name);
        if !name.is_empty() {
            self.about.name = name;
            self.share_about();
            self.publish();
        }
    }

    /// O dono quer a sala de volta. Só vale para quem provou ter a chave de quem a criou.
    pub(super) fn claimed(&mut self, from: PeerId) {
        let proven = self.peer(from).and_then(|peer| peer.identity);
        if self.is_host() && proven.is_some() && proven == self.about.owner {
            self.hand_over(from);
        }
    }

    /// Tira alguém bloqueado, sem trocar o convite: quem o guardou continua podendo voltar.
    pub(super) fn turn_away(&mut self, id: PeerId) {
        self.dismiss(id);
        if self.remove_member(id) {
            self.announce();
        }
        self.publish();
    }

    /// Tira a pessoa e troca as senhas, para ela não voltar com as que conhece.
    fn expel(&mut self, id: PeerId) {
        if id == self.me.id {
            return;
        }
        self.dismiss(id);
        if self.remove_member(id) {
            if let Ok(pass) = random_secret() {
                self.pass = pass;
            }
            self.renew_invite();
            self.announce();
            self.publish();
        }
    }

    /// Avisa que ela foi tirada, e desliga.
    fn dismiss(&mut self, id: PeerId) {
        if let Some(position) = self.peers.iter().position(|peer| peer.member.id == id) {
            let mut peer = self.peers.remove(position);
            peer.send(&Control::Removed);
            // Dá tempo de o aviso sair antes de a conexão sumir.
            self.continuity.dismiss(peer);
        }
    }
}
