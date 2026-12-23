//! Mensagens escritas. Vão direto a cada pessoa, sem passar pelo anfitrião.
//!
//! O canal não perde nada enquanto a conexão existe. Uma queda pode levar o que estava a
//! caminho, por isso cada mensagem espera a confirmação, e volta a ser mandada na reconexão.

use std::collections::HashMap;
use std::sync::Arc;

use bandolargo_protocol::{Control, PeerId, clean_text};

use super::Node;
use crate::snapshot::Event;
use crate::{MOST_PREVIEW, Preview, photo};

/// Confirmações esperadas ao mesmo tempo. Passando disto, as mais antigas são esquecidas.
const MOST_WAITING: usize = 500;

struct Waiting {
    to: PeerId,
    number: u32,
    private: bool,
    text: Arc<str>,
}

#[derive(Default)]
pub struct Chat {
    waiting: Vec<Waiting>,
    /// Última mensagem recebida de cada pessoa.
    heard: HashMap<PeerId, u32>,
}

impl Chat {
    /// As que ainda não chegaram, e a quem.
    pub fn undelivered(&self) -> Vec<(u32, PeerId)> {
        self.waiting.iter().map(|waiting| (waiting.number, waiting.to)).collect()
    }

    pub fn forget(&mut self, id: PeerId) {
        self.waiting.retain(|waiting| waiting.to != id);
        self.heard.remove(&id);
    }
}

impl Node {
    /// `only` recebe em particular. Sem ele, todos.
    pub(super) fn say(&mut self, number: u32, only: Option<PeerId>, text: &str) {
        let text: Arc<str> = clean_text(text).into();
        let me = self.me.id;
        let to: Vec<_> = self
            .members
            .iter()
            .map(|member| member.id)
            .filter(|id| *id != me && only.is_none_or(|only| only == *id))
            .collect();
        for to in to {
            let waiting = Waiting { to, number, private: only.is_some(), text: text.clone() };
            self.send(to, &message(&waiting));
            self.chat.waiting.push(waiting);
        }
        let extra = self.chat.waiting.len().saturating_sub(MOST_WAITING);
        self.chat.waiting.drain(..extra);
        self.publish();
    }

    /// Vai depois da mensagem, só a quem a recebeu. Se uma queda a levar, fica só o link.
    pub(super) fn show_preview(&mut self, number: u32, only: Option<PeerId>, preview: &Preview) {
        let message = Control::Preview {
            number,
            link: preview.link.clone(),
            title: title(&preview.title),
            picture: photo::write(&preview.picture, MOST_PREVIEW),
        };
        let to = self.members.iter().map(|member| member.id);
        let to = to.filter(|id| *id != self.me.id && only.is_none_or(|only| only == *id));
        for id in to.collect::<Vec<_>>() {
            self.send(id, &message);
        }
    }

    pub(super) fn they_previewed(
        &mut self,
        from: PeerId,
        number: u32,
        link: String,
        about: &str,
        picture: &str,
    ) {
        let (title, picture) = (title(about), photo::read(picture, MOST_PREVIEW));
        if !title.is_empty() {
            self.board.tell(Event::Previewed {
                from,
                number,
                preview: Preview { link, title, picture },
            });
        }
    }

    /// Ligou de novo: manda o que ficou pelo caminho.
    pub(super) fn repeat_messages(&mut self, to: PeerId) {
        let late: Vec<_> =
            self.chat.waiting.iter().filter(|waiting| waiting.to == to).map(message).collect();
        for message in late {
            self.send(to, &message);
        }
    }

    pub(super) fn they_said(&mut self, from: PeerId, number: u32, text: &str, private: bool) {
        self.send(from, &Control::Heard(number));
        let last = self.chat.heard.entry(from).or_default();
        // Repetida: a confirmação anterior é que se perdeu.
        if number <= *last {
            return;
        }
        *last = number;
        let text = clean_text(text);
        if !text.is_empty() {
            self.board.tell(Event::Said { from, number, text, private });
        }
    }

    /// O canal mantém a ordem: chegando esta, as anteriores também chegaram.
    pub(super) fn they_heard(&mut self, from: PeerId, number: u32) {
        self.chat.waiting.retain(|waiting| waiting.to != from || waiting.number > number);
    }
}

/// Uma linha, sem o que não se vê, e curta.
fn title(text: &str) -> String {
    clean_text(text).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(160).collect()
}

fn message(waiting: &Waiting) -> Control {
    Control::Say {
        number: waiting.number,
        text: waiting.text.to_string(),
        private: waiting.private,
    }
}
