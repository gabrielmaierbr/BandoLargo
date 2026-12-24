//! Um amigo chamando: quem é, para onde, e atender ou recusar.

use bandolargo_i18n::Texts;
use bandolargo_network::PublicKey;
use bandolargo_storage::Friend;
use iced::widget::image::Handle;
use iced::widget::{column, container, opaque, row, text};
use iced::{Center, Element, Fill, Padding, Size};

use super::fonts;
use super::motion::unfold;
use super::theme::{self, Kind, Voice};
use super::widgets::{action, avatar, caption, shorten};
use crate::app::{Called, Message};

const WIDTH: f32 = 340.0;
const PADDING: f32 = 14.0;
const FACE: f32 = 52.0;
const GAP: f32 = 14.0;

const HOUR: u64 = 3600;

/// Por quanto tempo dá para silenciar alguém.
pub fn times(t: &Texts) -> [(&'static str, u64); 5] {
    let f = &t.friends;
    [
        (f.quiet_minutes, HOUR / 4),
        (f.quiet_hour, HOUR),
        (f.quiet_night, 8 * HOUR),
        (f.quiet_day, 24 * HOUR),
        (f.quiet_forever, Friend::FOREVER),
    ]
}

/// Quanto a janela precisa ter.
pub const SIZE: Size = Size::new(WIDTH, 2.0 * PADDING + FACE + GAP + theme::CONTROL);

pub struct Ring<'a> {
    pub t: &'a Texts,
    pub called: &'a Called,
    pub index: usize,
    pub photo: Option<&'a Handle>,
}

impl<'a> Ring<'a> {
    fn content(self) -> Element<'a, Message> {
        let f = &self.t.friends;
        let key: PublicKey = self.called.key;
        let words = column![
            text(shorten(&self.called.name, 22)).size(16).font(fonts::BOLD),
            caption((f.calling_you)(&shorten(&self.called.room, 26))),
        ];
        let head = row![
            avatar(&self.called.name, self.index, FACE, Voice::Speaking, self.photo),
            words.spacing(3).width(Fill),
        ];
        let answer = |label, kind, yes| {
            action(label, kind, 0.0).width(Fill).on_press(Message::AnswerCall(key, yes))
        };
        let buttons =
            row![answer(f.refuse, Kind::Danger, false), answer(f.answer, Kind::Open, true)];
        let content = column![head.spacing(12).align_y(Center), buttons.spacing(8)];
        container(content.spacing(GAP)).padding(PADDING).width(WIDTH).into()
    }

    /// Por cima da nossa janela. O resto da tela continua valendo cliques.
    pub fn over(self) -> Element<'a, Message> {
        let card = container(self.content()).style(theme::panel);
        let place = container(opaque(unfold(0.0, card))).center_x(Fill);
        place.padding(Padding::ZERO.top(62)).into()
    }

    /// Em uma janela só dele.
    pub fn alone(self) -> Element<'a, Message> {
        let back = container(self.content()).width(Fill).height(Fill);
        unfold(1.0, back.style(theme::plain(|c| c.surface)))
    }
}
