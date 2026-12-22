//! O que só o anfitrião faz: receber, apresentar, aprovar e tirar pessoas.

use std::net::SocketAddr;
use std::sync::mpsc::Sender;
use std::time::Instant;

use bandolargo_domain::MAX_PEOPLE;
use bandolargo_protocol::{
    Control, Invite, Member, PeerId, Refusal, Reply, random_secret, same_secret,
};

use super::{Command, Node};
use crate::entrance::{Attempts, DECISION, Entrance, Knock};
use crate::mapper::Mapper;
use crate::peer::Peer;
use crate::snapshot::{Event, Reach};
use crate::sockets::Sockets;
use crate::{Network, Result};

/// Existe enquanto esta pessoa for a anfitriã.
pub struct Hosting {
    pub invite: Invite,
    pub reach: Reach,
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
    pub fn open(sockets: &Sockets, network: &Network, commands: &Sender<Command>) -> Result<Self> {
        let entrance = Entrance::open(sockets.main().port(), commands)?;
        let main = sockets.main();
        let mut hosting = Self {
            invite: Invite::new(Vec::new())?,
            reach: if network.internet { Reach::Checking } else { Reach::LocalOnly },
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
        let port = self.entrance.port;
        let mut doors = vec![SocketAddr::new(sockets.main().ip(), port)];
        if internet {
            doors.extend(sockets.global_v6().take(1).map(|ip| SocketAddr::new(ip, port)));
            if let Reach::Open(outside) = self.reach {
                doors.push(outside);
            }
        }
        doors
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
            Command::Mapped(result) => self.mapped(result),
            _ => {}
        }
    }

    fn mapped(&mut self, result: std::result::Result<[SocketAddr; 2], crate::Blocked>) {
        if let Ok([_, voice]) = result {
            self.sockets.set_mapped(voice);
        }
        let Some(hosting) = &mut self.hosting else { return };
        hosting.reach = match result {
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
            hosting.invite.secret = secret;
        }
        self.share_invite();
    }

    pub(super) fn share_invite(&mut self) {
        if let Some(hosting) = &self.hosting {
            let message = Control::Invite(hosting.invite.to_string());
            self.broadcast(&message);
        }
    }

    fn greet(&mut self, mut knock: Knock) {
        let request = &knock.request;
        // Quem caiu volta com a senha da sala, sem depender do convite nem de aprovação.
        let known = |id: PeerId| id != self.me.id && self.members.iter().any(|m| m.id == id);
        let returning =
            request.returning.filter(|id| known(*id) && same_secret(&self.pass, &request.secret));
        let Some(hosting) = &mut self.hosting else { return };
        let invited = request.returning.is_none() && hosting.invite.accepts(&request.secret);
        let allowed =
            hosting.attempts.check(knock.from, invited || returning.is_some(), Instant::now());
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
            room: self.room.clone(),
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
        self.share_invite();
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
