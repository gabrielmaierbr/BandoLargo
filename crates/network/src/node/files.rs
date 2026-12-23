//! Arquivos. Cada pessoa aceita ou não o seu, e recebe direto de quem mandou.
//!
//! Quem recebe confirma o que já gravou. Isso limita o que fica no caminho, mostra o andamento
//! e diz de onde retomar depois de uma queda.

use std::path::PathBuf;
use std::thread;
use std::time::Instant;

use bandolargo_protocol::{Block, Control, FileNote, PeerId, Signed};
use bandolargo_transfer::{
    BLOCK, Digest, FileTrouble, Progress, Reader, Writer, clean_file_name, digest,
};

use super::{Command, Node, PING_WHILE_SENDING};
use crate::snapshot::{Event, FileId, Transfer, TransferState};
use crate::{Content, Proof};

/// Quanto pode sair sem confirmação.
const WINDOW: u64 = 4 * 1024 * 1024;
/// Intervalo entre as confirmações, em bytes.
const CONFIRM: u64 = 256 * 1024;
/// Ofertas de uma pessoa guardadas ao mesmo tempo. Passando disto, as novas são ignoradas.
const MOST_OFFERS: usize = 100;

/// Arquivo que eu ofereço.
pub struct Outgoing {
    pub number: u32,
    /// `None` é para todos.
    pub to: Option<PeerId>,
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    /// A mensagem de que faz parte, ou zero.
    pub group: u32,
}

struct Offer {
    file: Outgoing,
    digest: Option<Digest>,
    /// Do nome, tamanho e resumo.
    signed: Option<Signed>,
    is_hashing: bool,
    to: Vec<Delivery>,
}

/// O envio para uma pessoa.
struct Delivery {
    peer: PeerId,
    state: State,
    sent: u64,
    confirmed: u64,
    /// Existe só enquanto ela está ligada e já aceitou.
    reader: Option<Reader>,
}

struct Arrival {
    from: PeerId,
    number: u32,
    name: String,
    private: bool,
    size: u64,
    state: State,
    writer: Option<Writer>,
    /// Entregue à gravação.
    received: u64,
    written: u64,
    /// Última confirmação mandada. `None` até a gravação estar pronta.
    confirmed: Option<u64>,
    digest: Option<Digest>,
    partial: Option<PathBuf>,
    path: Option<PathBuf>,
}

/// O que as duas pontas têm em comum.
struct State {
    now: TransferState,
    held_by_me: bool,
    held_by_them: bool,
}

impl State {
    const fn new() -> Self {
        Self { now: TransferState::Offered, held_by_me: false, held_by_them: false }
    }

    const fn is_open(&self) -> bool {
        matches!(self.now, TransferState::Offered | TransferState::Running)
    }

    const fn is_running(&self) -> bool {
        matches!(self.now, TransferState::Running)
    }

    const fn is_held(&self) -> bool {
        self.held_by_me || self.held_by_them
    }

    fn shown(&self) -> TransferState {
        if self.is_running() && self.is_held() {
            TransferState::Paused { by_me: self.held_by_me }
        } else {
            self.now.clone()
        }
    }
}

#[derive(Default)]
pub struct Files {
    offers: Vec<Offer>,
    arrivals: Vec<Arrival>,
}

const fn note(note: FileNote) -> Control {
    Control::File(note)
}

impl Files {
    fn delivery(&mut self, number: u32, peer: PeerId) -> Option<&mut Delivery> {
        let offer = self.offers.iter_mut().find(|offer| offer.file.number == number)?;
        offer.to.iter_mut().find(|delivery| delivery.peer == peer)
    }

    fn arrival(&mut self, from: PeerId, number: u32) -> Option<&mut Arrival> {
        self.arrivals.iter_mut().find(|it| it.from == from && it.number == number)
    }

    pub fn shown(&self) -> Vec<Transfer> {
        let mine = self.offers.iter().flat_map(|offer| {
            let id = FileId { owner: None, number: offer.file.number };
            offer.to.iter().map(move |delivery| Transfer {
                id,
                peer: delivery.peer,
                done: delivery.confirmed,
                state: delivery.state.shown(),
                partial: None,
                path: None,
            })
        });
        let theirs = self.arrivals.iter().map(|arrival| Transfer {
            id: FileId { owner: Some(arrival.from), number: arrival.number },
            peer: arrival.from,
            done: arrival.written,
            state: arrival.state.shown(),
            partial: arrival.partial.clone().filter(|_| arrival.state.is_running()),
            path: arrival.path.clone(),
        });
        mine.chain(theirs).collect()
    }

    /// A pessoa saiu de vez.
    pub fn forget(&mut self, id: PeerId) {
        for delivery in self.offers.iter_mut().flat_map(|offer| &mut offer.to) {
            if delivery.peer == id && delivery.state.is_open() {
                delivery.state.now = TransferState::Cancelled;
                delivery.reader = None;
            }
        }
        for arrival in self.arrivals.iter_mut().filter(|arrival| arrival.from == id) {
            if arrival.state.is_open() {
                arrival.state.now = TransferState::Cancelled;
                arrival.writer = None;
            }
        }
    }

    /// A conexão caiu. O que estava em andamento espera a volta.
    pub fn suspend(&mut self, id: PeerId) {
        let all = self.offers.iter_mut().flat_map(|offer| &mut offer.to);
        for delivery in all.filter(|delivery| delivery.peer == id) {
            delivery.reader = None;
        }
    }

    pub fn is_sending(&self) -> bool {
        let all = self.offers.iter().flat_map(|offer| &offer.to);
        all.into_iter()
            .any(|it| it.reader.is_some() && it.state.is_running() && !it.state.is_held())
    }
}

impl Node {
    pub(super) fn offer_file(&mut self, file: Outgoing) {
        let me = self.me.id;
        let to = self.members.iter().map(|member| member.id);
        let to = to.filter(|id| *id != me && file.to.is_none_or(|only| only == *id));
        let new =
            |peer| Delivery { peer, state: State::new(), sent: 0, confirmed: 0, reader: None };
        let to: Vec<_> = to.map(new).collect();
        let people: Vec<_> = to.iter().map(|delivery| delivery.peer).collect();
        self.files.offers.push(Offer { file, digest: None, signed: None, is_hashing: false, to });
        for id in people {
            self.repeat_offers(id);
        }
        self.publish();
    }

    /// Ofertas ainda sem resposta desta pessoa.
    fn repeat_offers(&mut self, id: PeerId) {
        let open = |offer: &&Offer| {
            let mut to = offer.to.iter();
            to.any(|it| it.peer == id && it.state.now == TransferState::Offered)
        };
        let offers = self.files.offers.iter().filter(open);
        let offers: Vec<_> = offers
            .map(|Offer { file, .. }| FileNote::Offer {
                number: file.number,
                name: file.name.clone(),
                size: file.size,
                private: file.to.is_some(),
                group: file.group,
            })
            .collect();
        for offer in offers {
            self.send(id, &note(offer));
        }
    }

    /// Ligou de novo: cada lado conta onde parou.
    pub(super) fn resume_files(&mut self, id: PeerId) {
        self.repeat_offers(id);
        let mut notes = Vec::new();
        for offer in &self.files.offers {
            let number = offer.file.number;
            for delivery in offer.to.iter().filter(|delivery| delivery.peer == id) {
                match delivery.state.now {
                    TransferState::Running if delivery.state.held_by_me => {
                        notes.push(FileNote::Hold { number, on: true });
                    }
                    TransferState::Cancelled => notes.push(FileNote::Withdraw { number }),
                    _ => {}
                }
            }
        }
        for arrival in self.files.arrivals.iter().filter(|arrival| arrival.from == id) {
            let number = arrival.number;
            match arrival.state.now {
                TransferState::Running if arrival.confirmed.is_some() => {
                    notes.push(FileNote::Take { number, from: arrival.received });
                    notes.push(FileNote::Wait { number, on: arrival.state.held_by_me });
                }
                TransferState::Refused | TransferState::Cancelled => {
                    notes.push(FileNote::Refuse { number });
                }
                TransferState::Kept => notes.push(FileNote::Kept { number }),
                TransferState::Failed(_) => notes.push(FileNote::Broken { number }),
                _ => {}
            }
        }
        for one in notes {
            self.send(id, &note(one));
        }
    }

    /// Aceita e grava em `target`, escolhido pela pessoa.
    pub(super) fn take_file(&mut self, id: FileId, target: PathBuf, replaces: bool) {
        let FileId { owner: Some(from), number } = id else { return };
        let commands = self.commands.clone();
        let Some(arrival) = self.files.arrival(from, number) else { return };
        if arrival.state.now != TransferState::Offered {
            return;
        }
        arrival.state.now = TransferState::Running;
        arrival.writer = Some(Writer::start(target, replaces, arrival.size, move |progress| {
            let _ = commands.send(Command::Stored(from, number, progress));
        }));
        self.publish();
    }

    /// Recusa, desiste de receber ou desiste de mandar.
    pub(super) fn stop_file(&mut self, id: FileId) {
        let number = id.number;
        if let Some(from) = id.owner {
            let Some(arrival) = self.files.arrival(from, number) else { return };
            if arrival.state.is_open() {
                arrival.state.now = if arrival.state.is_running() {
                    TransferState::Cancelled
                } else {
                    TransferState::Refused
                };
                arrival.writer = None;
                self.send(from, &note(FileNote::Refuse { number }));
            }
        } else {
            self.withdraw(number, &TransferState::Cancelled);
        }
        self.publish();
    }

    fn withdraw(&mut self, number: u32, why: &TransferState) {
        let Some(offer) = self.files.offers.iter_mut().find(|it| it.file.number == number) else {
            return;
        };
        let mut people = Vec::new();
        for delivery in offer.to.iter_mut().filter(|delivery| delivery.state.is_open()) {
            delivery.state.now = why.clone();
            delivery.reader = None;
            people.push(delivery.peer);
        }
        for id in people {
            self.send(id, &note(FileNote::Withdraw { number }));
        }
    }

    pub(super) fn hold_file(&mut self, id: FileId, on: bool) {
        let number = id.number;
        if let Some(from) = id.owner {
            if let Some(arrival) = self.files.arrival(from, number) {
                arrival.state.held_by_me = on;
                self.send(from, &note(FileNote::Wait { number, on }));
            }
        } else if let Some(offer) =
            self.files.offers.iter_mut().find(|offer| offer.file.number == number)
        {
            let mut people = Vec::new();
            for delivery in &mut offer.to {
                delivery.state.held_by_me = on;
                people.push(delivery.peer);
            }
            for id in people {
                self.send(id, &note(FileNote::Hold { number, on }));
            }
        }
        self.publish();
    }

    pub(super) fn they_noted(&mut self, from: PeerId, said: FileNote) {
        match said {
            FileNote::Offer { number, name, size, private, group } => {
                self.they_offer(from, number, (&name, size), private, group);
            }
            FileNote::Digest { number, digest, signed } => {
                let Some(arrival) = self.files.arrival(from, number) else { return };
                let is_first = arrival.digest.replace(digest).is_none();
                let content = Content::file(&arrival.name, arrival.size, &digest);
                let private = arrival.private;
                arrival.finish();
                if is_first && let Some(proof) = self.check(from, number, private, signed, content)
                {
                    let id = FileId { owner: Some(from), number };
                    self.board.tell(Event::FileProven { id, proof: Box::new(proof) });
                }
            }
            FileNote::Withdraw { number } => {
                if let Some(arrival) = self.files.arrival(from, number)
                    && arrival.state.is_open()
                {
                    arrival.state.now = TransferState::Cancelled;
                    arrival.writer = None;
                }
            }
            FileNote::Hold { number, on } => {
                if let Some(arrival) = self.files.arrival(from, number) {
                    arrival.state.held_by_them = on;
                }
            }
            FileNote::Take { number, from: start } => self.they_take(from, number, start),
            FileNote::Got { number, upto } => {
                if let Some(delivery) = self.files.delivery(number, from) {
                    delivery.confirmed = delivery.confirmed.max(upto.min(delivery.sent));
                }
            }
            FileNote::Refuse { number } => self.they_end(from, number, |was| match was {
                TransferState::Offered => TransferState::Refused,
                _ => TransferState::Cancelled,
            }),
            FileNote::Wait { number, on } => {
                if let Some(delivery) = self.files.delivery(number, from) {
                    delivery.state.held_by_them = on;
                }
            }
            FileNote::Kept { number } => self.they_end(from, number, |_| TransferState::Kept),
            FileNote::Broken { number } => self.they_end(from, number, |_| {
                TransferState::Failed(FileTrouble::Unwritable(String::new()))
            }),
        }
    }

    fn they_end(
        &mut self,
        from: PeerId,
        number: u32,
        end: impl FnOnce(&TransferState) -> TransferState,
    ) {
        let Some(delivery) = self.files.delivery(number, from) else { return };
        if delivery.state.is_open() {
            delivery.state.now = end(&delivery.state.now);
            delivery.reader = None;
            if delivery.state.now == TransferState::Kept {
                delivery.confirmed = delivery.sent;
            }
        }
    }

    fn they_offer(
        &mut self,
        from: PeerId,
        number: u32,
        (name, size): (&str, u64),
        private: bool,
        group: u32,
    ) {
        let mut same = self.files.arrivals.iter().filter(|arrival| arrival.from == from);
        // Repetida depois de uma queda, ou insistente demais.
        let open = same.clone().filter(|arrival| arrival.state.is_open()).count();
        if same.any(|arrival| arrival.number == number) || open >= MOST_OFFERS {
            return;
        }
        self.files.arrivals.push(Arrival {
            from,
            number,
            name: clean_file_name(name),
            private,
            size,
            state: State::new(),
            writer: None,
            received: 0,
            written: 0,
            confirmed: None,
            digest: None,
            partial: None,
            path: None,
        });
        let id = FileId { owner: Some(from), number };
        let name = clean_file_name(name);
        self.board.tell(Event::FileOffered { id, name, size, private, group });
    }

    fn they_take(&mut self, from: PeerId, number: u32, start: u64) {
        let Some(offer) = self.files.offers.iter_mut().find(|it| it.file.number == number) else {
            return;
        };
        let (size, path, known) = (offer.file.size, offer.file.path.clone(), offer.digest);
        let signed = offer.signed.clone();
        let Some(delivery) = offer.to.iter_mut().find(|delivery| delivery.peer == from) else {
            return;
        };
        if !delivery.state.is_open() || start > size {
            return;
        }
        delivery.state.now = TransferState::Running;
        (delivery.sent, delivery.confirmed) = (start, start);
        delivery.reader = Some(Reader::start(path.clone(), start, size));
        if known.is_none() && !std::mem::replace(&mut offer.is_hashing, true) {
            let commands = self.commands.clone();
            thread::spawn(move || {
                let _ = commands.send(Command::Hashed(number, digest(&path, size)));
            });
        }
        if let Some(peer) = self.peer(from) {
            peer.open_files();
        }
        if let Some(digest) = known {
            self.send(from, &note(FileNote::Digest { number, digest, signed }));
        }
    }

    pub(super) fn hashed(&mut self, number: u32, result: Result<Digest, FileTrouble>) {
        let digest = match result {
            Ok(digest) => digest,
            Err(trouble) => {
                self.withdraw(number, &TransferState::Failed(trouble));
                return self.publish();
            }
        };
        let Some(offer) = self.files.offers.iter().find(|it| it.file.number == number) else {
            return;
        };
        let (only, content) =
            (offer.file.to, Content::file(&offer.file.name, offer.file.size, &digest));
        let proof = self.sign(number, only, content);
        let signed = proof.as_ref().map(Proof::signed);
        if let Some(proof) = proof {
            let id = FileId { owner: None, number };
            self.board.tell(Event::FileProven { id, proof: Box::new(proof) });
        }
        let Some(offer) = self.files.offers.iter_mut().find(|it| it.file.number == number) else {
            return;
        };
        (offer.digest, offer.signed) = (Some(digest), signed.clone());
        let running = offer.to.iter().filter(|delivery| delivery.state.is_running());
        let people: Vec<_> = running.map(|delivery| delivery.peer).collect();
        for id in people {
            let signed = signed.clone();
            self.send(id, &note(FileNote::Digest { number, digest, signed }));
        }
    }

    pub(super) fn receive_block(&mut self, from: PeerId, block: Block) {
        let Some(arrival) = self.files.arrival(from, block.number) else { return };
        let end = arrival.received.saturating_add(block.data.len() as u64);
        if block.offset != arrival.received || end > arrival.size {
            return;
        }
        if let Some(writer) = &arrival.writer {
            arrival.received = end;
            writer.write(block.data);
        }
    }

    pub(super) fn stored(&mut self, from: PeerId, number: u32, progress: Progress) {
        let Some(arrival) = self.files.arrival(from, number) else { return };
        // Desistiram enquanto o disco terminava.
        if !arrival.state.is_running() {
            return;
        }
        let answer = match progress {
            Progress::Opened(path) => {
                arrival.partial = Some(path);
                return;
            }
            Progress::Written(written) => {
                arrival.written = written;
                arrival.finish();
                match arrival.confirmed {
                    None => {
                        arrival.confirmed = Some(0);
                        FileNote::Take { number, from: 0 }
                    }
                    Some(before) if written - before >= CONFIRM || written == arrival.size => {
                        arrival.confirmed = Some(written);
                        FileNote::Got { number, upto: written }
                    }
                    Some(_) => return,
                }
            }
            Progress::Kept(path) => {
                arrival.state.now = TransferState::Kept;
                (arrival.path, arrival.writer) = (Some(path), None);
                self.board.tell(Event::FileKept(FileId { owner: Some(from), number }));
                FileNote::Kept { number }
            }
            Progress::Failed(trouble) => {
                arrival.state.now = TransferState::Failed(trouble);
                arrival.writer = None;
                FileNote::Broken { number }
            }
        };
        let is_over = matches!(answer, FileNote::Kept { .. } | FileNote::Broken { .. });
        self.send(from, &note(answer));
        if is_over {
            self.publish();
        }
    }

    /// Manda o que couber agora, um bloco de cada arquivo por vez.
    pub(super) fn send_blocks(&mut self, now: Instant) {
        let sending = self.files.offers.iter().flat_map(|offer| &offer.to);
        let sending = sending.filter(|delivery| delivery.reader.is_some());
        for delivery in sending {
            if let Some(peer) = self.peers.iter_mut().find(|it| it.member.id == delivery.peer) {
                peer.ping_every(PING_WHILE_SENDING);
            }
        }
        let mut broken = Vec::new();
        let mut is_moving = true;
        while std::mem::take(&mut is_moving) {
            for offer in &mut self.files.offers {
                let number = offer.file.number;
                for delivery in &mut offer.to {
                    let is_stopped = !delivery.state.is_running() || delivery.state.is_held();
                    let ahead = delivery.sent - delivery.confirmed;
                    let Some(reader) = delivery.reader.as_mut() else { continue };
                    let peer = self.peers.iter_mut().find(|it| it.member.id == delivery.peer);
                    let Some(peer) = peer else { continue };
                    if is_stopped || ahead + BLOCK as u64 > WINDOW || !peer.has_room(now) {
                        continue;
                    }
                    match reader.take() {
                        Ok(Some(data)) => {
                            let len = data.len() as u64;
                            if peer.send_block(&Block::encode(number, delivery.sent, &data)) {
                                delivery.sent += len;
                                is_moving = true;
                            } else {
                                // Não coube apesar da conta: retoma daqui.
                                let (path, size) = (offer.file.path.clone(), offer.file.size);
                                *reader = Reader::start(path, delivery.sent, size);
                            }
                        }
                        Ok(None) => {}
                        Err(trouble) => broken.push((number, trouble)),
                    }
                }
            }
        }
        for (number, trouble) in broken {
            self.withdraw(number, &TransferState::Failed(trouble));
            self.publish();
        }
    }
}

impl Arrival {
    /// Tudo gravado e o resumo já chegou: confere.
    fn finish(&mut self) {
        if self.written == self.size
            && let (Some(writer), Some(digest)) = (&self.writer, self.digest)
        {
            writer.finish(digest);
        }
    }
}
