//! O PIN de um canal, e os canais que só algumas pessoas veem.

use std::time::Instant;

use bandolargo_hub::{Ask, Sign};
use bandolargo_network::PublicKey;
use iced::Task;
use iced::widget::{Id, operation};

use super::{App, HubDialog, HubMessage, Message};
use crate::ui::doors::PIN;

#[derive(Debug, Clone)]
pub enum DoorMessage {
    /// O que se digita.
    Pin(String),
    /// Entra neste canal deste servidor da lista com o PIN escrito.
    Unlock(usize, Sign),
    /// Põe ou troca o PIN pelo escrito.
    Lock(Sign),
    /// Tira o PIN.
    Unlocked(Sign),
    /// Abre a escolha de quem vai ver o canal.
    Choose(Sign),
    Pick(PublicKey, bool),
    /// Pede o aval da administração para isso.
    Ask(Sign),
    /// Desiste do pedido, ou volta a ser de todos.
    Open(Sign),
    /// A minha resposta a um pedido.
    Answer(i64, bool),
}

impl App {
    pub(super) fn door(&mut self, message: DoorMessage) -> Task<Message> {
        let index = self.shown();
        let ask = |app: &Self, ask| {
            if let Some(live) = index.and_then(|index| app.hubs.lives.get(index)) {
                live.ask(ask);
            }
        };
        match message {
            DoorMessage::Pin(pin) => self.hubs.pin = pin,
            DoorMessage::Unlock(index, of) => {
                let pin = std::mem::take(&mut self.hubs.pin);
                if let Some(live) = self.hubs.lives.get(index) {
                    live.ask(Ask::Unlock { of, pin });
                }
                if let Sign::Voice(id) = of {
                    self.hubs.entering = Some((index, id));
                }
                return operation::focus(Id::new(PIN));
            }
            DoorMessage::Lock(of) => {
                let pin = Some(std::mem::take(&mut self.hubs.pin));
                ask(self, Ask::Lock { of, pin });
                self.hubs.editing = None;
                self.news = Some((self.t().profiles.pin_saved.to_owned(), Instant::now()));
            }
            DoorMessage::Unlocked(of) => ask(self, Ask::Lock { of, pin: None }),
            DoorMessage::Choose(of) => {
                let live = index.and_then(|index| self.hubs.lives.get(index));
                let now = live.and_then(|live| match of {
                    Sign::Server => None,
                    Sign::Text(id) => {
                        live.state.channels.iter().find(|it| it.id == id)?.circle.clone()
                    }
                    Sign::Voice(id) => {
                        live.state.voices.iter().find(|it| it.id == id)?.circle.clone()
                    }
                });
                let me = self.identity.as_ref().map(|identity| identity.key());
                self.hubs.some = now.unwrap_or_else(|| me.into_iter().collect());
                return self.hub(HubMessage::Open(Some(HubDialog::Circle(of))));
            }
            DoorMessage::Pick(key, on) => {
                self.hubs.some.retain(|it| *it != key);
                if on {
                    self.hubs.some.push(key);
                }
            }
            DoorMessage::Ask(of) => {
                let people = std::mem::take(&mut self.hubs.some);
                ask(self, Ask::Circle { of, people });
                return self.hub(HubMessage::Open(None));
            }
            DoorMessage::Open(of) => ask(self, Ask::Circle { of, people: Vec::new() }),
            DoorMessage::Answer(id, yes) => ask(self, Ask::Agree { id, yes }),
        }
        Task::none()
    }

    /// Clicaram em um canal de voz trancado: pergunta o PIN antes. Falso se ele está aberto.
    pub(super) fn is_voice_locked(&self, index: usize, id: i64) -> bool {
        let live = self.hubs.lives.get(index);
        let voice = live.and_then(|live| live.state.voices.iter().find(|voice| voice.id == id));
        voice.is_some_and(|voice| voice.locked == Some(true))
    }

    pub(super) fn ask_pin(&mut self, index: usize, id: i64) -> Task<Message> {
        self.hubs.pin.clear();
        let dialog = HubDialog::Pin(index, Sign::Voice(id));
        let open = self.hub(HubMessage::Open(Some(dialog)));
        Task::batch([open, operation::focus(Id::new(PIN))])
    }

    /// O PIN abriu o canal de voz: entra nele, que era o que a pessoa queria.
    pub(super) fn follow_doors(&mut self) {
        let Some((index, id)) = self.hubs.entering else { return };
        if !matches!(self.hubs.dialog, Some(HubDialog::Pin(..))) {
            self.hubs.entering = None;
        } else if !self.is_voice_locked(index, id) {
            self.hubs.entering = None;
            let _ = self.hub(HubMessage::Open(None));
            self.enter_voice(index, id);
        }
    }
}
