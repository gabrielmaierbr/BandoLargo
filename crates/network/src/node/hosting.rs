//! O que só o anfitrião faz: receber, apresentar, aprovar e tirar pessoas.

use std::net::SocketAddr;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use bandolargo_domain::{MAX_PEOPLE, has_majority};
use bandolargo_protocol::{
    Control, Invite, Member, PeerId, Refusal, Reply, clean_name, random_secret, same_secret,
};

use super::{Command, Node};
use crate::entrance::{Attempts, DECISION, Entrance, Knock};
use crate::mapper::Mapper;
use crate::meeting::{Meeting, Status};
use crate::peer::Peer;
use crate::snapshot::{About, Event, Reach};
use crate::sockets::Sockets;
use crate::{Network, Result};

/// Tempo para uma troca de anfitrião em andamento terminar.
const CONFLICT_LIMIT: Duration = Duration::from_secs(5);

/// Existe enquanto esta pessoa for a anfitriã.
pub struct Hosting {
    pub invite: Invite,
    /// O que o roteador respondeu.
    mapping: Reach,
    server: Option<String>,
    only_meeting: bool,
    status: Status,
    /// O ponto de encontro já atendeu. Daí em diante o convite é por ele.
    met: bool,
    /// Desde quando outra pessoa atende por este convite.
    conflict: Option<Instant>,
    /// Para quem tem o convite, e para quem caiu e volta com a senha da sala.
    meetings: [Option<Meeting>; 2],
    /// Quem chega precisa ser aceito.
    pub approval: bool,
    waiting: Vec<(PeerId, Knock, Instant)>,
    attempts: Attempts,
    entrance: Entrance,
    /// Porta no roteador, só com permissão.
    _mapper: Option<Mapper>,
}

impl Hosting {
    /// Abre a porta de entrada, e a do roteador se a pessoa permitiu.
    pub fn open(
        sockets: &Sockets,
        network: &Network,
        server: Option<String>,
        secret: String,
        commands: &Sender<Command>,
    ) -> Result<Self> {
        let entrance = Entrance::open(sockets.main().port(), commands)?;
        let main = sockets.main();
        let mut hosting = Self {
            invite: Invite { addresses: Vec::new(), secret, server: None },
            mapping: if network.internet { Reach::Checking } else { Reach::LocalOnly },
            server,
            only_meeting: network.only_meeting,
            status: Status::Connecting,
            met: false,
            conflict: None,
            meetings: [None, None],
            approval: false,
            waiting: Vec::new(),
            attempts: Attempts::default(),
            _mapper: network.internet.then(|| {
                let door = SocketAddr::new(main.ip(), entrance.port);
                Mapper::start(door, main, commands.clone())
            }),
            entrance,
        };
        hosting.invite.addresses = hosting.doors(sockets, network.internet);
        Ok(hosting)
    }

    /// Onde a entrada atende. Os endereços públicos só saem com permissão.
    fn doors(&self, sockets: &Sockets, internet: bool) -> Vec<SocketAddr> {
        if self.only_meeting {
            return Vec::new();
        }
        let port = self.entrance.port;
        let mut doors = vec![SocketAddr::new(sockets.main().ip(), port)];
        if internet {
            doors.extend(sockets.global_v6().take(1).map(|ip| SocketAddr::new(ip, port)));
            if let Reach::Open(outside) = self.mapping {
                doors.push(outside);
            }
        }
        doors
    }

    /// Atende no ponto de encontro com as senhas atuais.
    pub fn meet(&mut self, pass: &str, epoch: u64, commands: &Sender<Command>) {
        let Some(server) = &self.server else { return };
        let secrets = [self.invite.secret.as_str(), pass];
        for (index, (meeting, secret)) in self.meetings.iter_mut().zip(secrets).enumerate() {
            if meeting.as_ref().is_none_or(|meeting| meeting.secret != secret) {
                let shared = index == 1;
                if !shared {
                    // O convite novo só vale quando a sala dele abrir.
                    self.status = Status::Connecting;
                    self.conflict = None;
                }
                let (server, secret) = (server.clone(), secret.to_owned());
                *meeting = Meeting::open(server, secret, pass, shared, epoch, commands.clone());
            }
        }
    }

    pub fn reach(&self) -> Reach {
        match (&self.server, self.status) {
            (None, _) => self.mapping,
            (_, Status::Connecting) => Reach::Checking,
            (_, Status::Online) => Reach::Meeting,
            (_, Status::Down | Status::Taken) if self.met => Reach::MeetingLost,
            (_, Status::Down | Status::Taken) => Reach::MeetingDown,
        }
    }

    /// Convite pronto para mandar. Espera o ponto de encontro responder, para não mostrar um com
    /// o endereço que logo deixaria de ser preciso.
    pub fn ready_invite(&self) -> Option<Invite> {
        if self.server.is_some() && self.status == Status::Connecting {
            return None;
        }
        let mut invite = self.invite.clone();
        if self.met {
            invite.server.clone_from(&self.server);
            invite.addresses.clear();
        }
        Some(invite)
    }

    pub fn waiting(&self) -> impl Iterator<Item = (PeerId, &Knock)> {
        self.waiting.iter().map(|(id, knock, _)| (*id, knock))
    }
}

impl Node {
    pub(super) fn manage(&mut self, command: Command) {
        match command {
            Command::Knock(knock) => self.greet(knock),
            Command::NewInvite => {
                self.renew_invite();
                self.publish();
            }
            Command::SetApproval(on) => {
                if let Some(hosting) = &mut self.hosting {
                    hosting.approval = on;
                }
                self.publish();
            }
            Command::Decide(id, yes) => self.decide(id, yes),
            Command::Remove(id) => self.expel(id),
            Command::MakeHost(id) => self.hand_over(id),
            Command::Rename(name) => self.rename(&name),
            Command::Mapped(result) => self.mapped(result),
            Command::Meeting(status) => self.met(status),
            _ => {}
        }
    }

    fn met(&mut self, status: Status) {
        let Some(hosting) = &mut self.hosting else { return };
        hosting.status = status;
        match status {
            Status::Online => {
                (hosting.met, hosting.conflict) = (true, None);
                self.conflicts = 0;
            }
            Status::Taken => {
                hosting.conflict.get_or_insert_with(Instant::now);
                // Logo se resolve: nada a contar aos outros ainda.
                return;
            }
            Status::Connecting | Status::Down => {}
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
        let settled = now.duration_since(since) > CONFLICT_LIMIT
            && !self.continuity.is_handing_over()
            && has_majority(self.present(), self.members.len());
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

    fn mapped(&mut self, result: std::result::Result<[SocketAddr; 2], crate::Blocked>) {
        if let Ok([_, voice]) = result {
            self.sockets.set_mapped(voice);
        }
        let Some(hosting) = &mut self.hosting else { return };
        hosting.mapping = match result {
            Ok([door, _]) => Reach::Open(door),
            Err(blocked) => Reach::Blocked(blocked),
        };
        hosting.invite.addresses = hosting.doors(&self.sockets, true);
        self.share_invite();
        self.publish();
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
            let message = Control::Invite(invite.to_string());
            self.broadcast(&message);
        }
    }

    fn greet(&mut self, mut knock: Knock) {
        let request = &knock.request;
        // Quem caiu volta com a senha da sala, sem depender do convite nem de aprovação.
        let known = |id: PeerId| id != self.me.id && self.members.iter().any(|m| m.id == id);
        let returning =
            request.returning.filter(|id| known(*id) && same_secret(&self.pass, &request.secret));
        // O ponto de encontro leva ao anfitrião do momento, que pode já ser o certo. Trocar uma
        // ligação que funciona a derrubaria. Se ela caiu mesmo, logo se percebe.
        if knock.from.is_none() && returning.is_some_and(|id| self.is_connected(id)) {
            let _ = knock.answer(Err(Refusal::Denied));
            return;
        }
        let Some(hosting) = &mut self.hosting else { return };
        let invited = request.returning.is_none() && hosting.invite.accepts(&request.secret);
        let is_right = invited || returning.is_some();
        let allowed = match knock.from {
            Some(from) => hosting.attempts.check(from, is_right, Instant::now()),
            None => is_right,
        };
        if !allowed {
            let _ = knock.answer(Err(Refusal::WrongInvite));
        } else if returning.is_none() && self.members.len() + hosting.waiting.len() >= MAX_PEOPLE {
            let _ = knock.answer(Err(Refusal::Full));
        } else if returning.is_none() && hosting.approval {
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

    /// Tira a pessoa e troca as senhas, para ela não voltar com as que conhece.
    fn expel(&mut self, id: PeerId) {
        if id == self.me.id {
            return;
        }
        if let Some(position) = self.peers.iter().position(|peer| peer.member.id == id) {
            let mut peer = self.peers.remove(position);
            peer.send(&Control::Removed);
            // Dá tempo de o aviso sair antes de a conexão sumir.
            self.continuity.dismiss(peer);
        }
        if self.remove_member(id) {
            if let Ok(pass) = random_secret() {
                self.pass = pass;
            }
            self.renew_invite();
            self.announce();
            self.publish();
        }
    }
}
