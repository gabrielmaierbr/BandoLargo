//! Retrato da sala para a tela, e o que aconteceu para os sons.

use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bandolargo_protocol::{Invite, PeerId, Refusal};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Entering,
    InRoom,
    Over,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub id: PeerId,
    pub name: String,
    pub is_host: bool,
    /// A conexão direta com esta pessoa está pronta.
    pub connected: bool,
    pub mic_muted: bool,
    pub deafened: bool,
    /// Ida e volta até ela.
    pub round_trip: Duration,
    pub voice_received: u32,
    pub voice_lost: u32,
}

/// As outras pessoas ficam em `people`, na ordem de chegada.
#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub phase: Phase,
    pub room: String,
    pub is_host: bool,
    pub invite: Option<Invite>,
    pub people: Vec<Person>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Eu entrei.
    Entered,
    Joined(PeerId),
    Left(PeerId),
    Over(End),
}

/// Por que a chamada acabou ou nem começou.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// Por vontade própria.
    Mine,
    /// O anfitrião encerrou a sala.
    Closed,
    /// A conexão com o anfitrião caiu.
    Lost,
    Refused(Refusal),
    /// Ninguém respondeu no endereço do convite.
    Unreachable,
    /// O anfitrião respondeu, mas a conexão direta não se formou.
    NoDirectPath,
    Failed(String),
}

/// Lado da rede: atualiza o retrato e avisa.
#[derive(Clone)]
pub(crate) struct Board {
    snapshot: Arc<Mutex<Snapshot>>,
    events: Sender<Event>,
}

/// Lado da tela.
pub(crate) struct View {
    snapshot: Arc<Mutex<Snapshot>>,
    events: Receiver<Event>,
}

pub(crate) fn board() -> (Board, View) {
    let snapshot = Arc::new(Mutex::new(Snapshot::default()));
    let (sender, events) = channel();
    (Board { snapshot: snapshot.clone(), events: sender }, View { snapshot, events })
}

impl Board {
    pub fn update(&self, change: impl FnOnce(&mut Snapshot)) {
        change(&mut self.snapshot.lock().unwrap_or_else(PoisonError::into_inner));
    }

    pub fn tell(&self, event: Event) {
        let _ = self.events.send(event);
    }

    pub fn finish(&self, end: End) {
        self.update(|snapshot| snapshot.phase = Phase::Over);
        self.tell(Event::Over(end));
    }
}

impl View {
    pub fn snapshot(&self) -> Snapshot {
        self.snapshot.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn poll(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }
}
