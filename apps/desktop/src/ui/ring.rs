//! Um amigo chamando: quem é, para onde, e atender ou recusar.

use bandolargo_i18n::Texts;
use bandolargo_network::PublicKey;
use bandolargo_storage::Friend;
use iced::widget::image::Handle;
use iced::widget::{column, container, opaque, row, text};
use iced::{Center, Element, Fill, Padding, Size};

use super::button::{button, mark};
use super::fonts;
use super::friends::FriendsMessage;
use super::hint::{self, hint};
use super::icons::Icon;
use super::motion::unfold;
use super::theme::{self, Kind, Voice};
use super::widgets::{action, avatar, caption, shorten};
use crate::app::{Called, Message};

const WIDTH: f32 = 340.0;
const PADDING: f32 = 14.0;
const FACE: f32 = 52.0;
const ITEM: f32 = 34.0;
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
pub fn size(choosing: bool) -> Size {
    let list = if choosing { 5.0 * ITEM + GAP } else { 0.0 };
    Size::new(WIDTH, 2.0 * PADDING + FACE + GAP + theme::CONTROL + list)
}

pub struct Ring<'a> {
    pub t: &'a Texts,
    pub called: &'a Called,
    pub index: usize,
    pub photo: Option<&'a Handle>,
    pub choosing: bool,
}

impl<'a> Ring<'a> {
    fn content(self) -> Element<'a, Message> {
        let f = &self.t.friends;
        let key: PublicKey = self.called.key;
        let words = column![
            text(shorten(&self.called.name, 22)).size(16).font(fonts::BOLD),
            caption((f.calling_you)(&shorten(&self.called.room, 26))),
        ];
        let kind = if self.choosing { Kind::Selected } else { Kind::Quiet };
        let quiet = button(iced::widget::center(mark(Icon::BellOff, 16.0)))
            .kind(kind)
            .padding(0)
            .width(theme::CONTROL_SMALL)
            .height(theme::CONTROL_SMALL)
            .on_press(Message::RingOptions);
        let head = row![
            avatar(&self.called.name, self.index, FACE, Voice::Speaking, self.photo),
            words.spacing(3).width(Fill),
            hint(quiet, f.quiet, hint::Side::Below),
        ];
        let list = self.choosing.then(|| {
            let items = times(self.t).map(|(label, time)| {
                let label = text(label).size(13).font(fonts::SEMIBOLD);
                button(container(label).center_y(Fill))
                    .kind(Kind::Quiet)
                    .padding([0, 10])
                    .width(Fill)
                    .height(ITEM)
                    .on_press(Message::Friends(FriendsMessage::Quiet(key, Some(time))))
                    .into()
            });
            column(items)
        });
        let answer = |label, kind, yes| {
            action(label, kind, 0.0).width(Fill).on_press(Message::AnswerCall(key, yes))
        };
        let buttons =
            row![answer(f.refuse, Kind::Danger, false), answer(f.answer, Kind::Open, true)];
        let content = column![head.spacing(12).align_y(Center)].push(list).push(buttons.spacing(8));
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
