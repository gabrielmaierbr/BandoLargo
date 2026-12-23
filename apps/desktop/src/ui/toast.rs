//! Avisos pequenos, por cima da tela, que não empurram nada.

use iced::widget::{column, container, opaque, row, space, text};
use iced::{Center, Element, Fill, Padding};

use super::button::{button, mark};
use super::fonts;
use super::icons::{self, Icon};
use super::theme::{self, Kind, Pick};
use super::widgets::small;
use crate::app::Message;

const WIDTH: f32 = 400.0;
/// Logo abaixo da barra da janela.
const TOP: f32 = 62.0;
/// Mais que isto tomaria a tela. Os outros esperam.
const MOST: usize = 3;

pub struct Toast<'a> {
    pub color: Pick,
    pub icon: Icon,
    pub text: String,
    /// O que dá para fazer, do menos ao mais provável.
    pub actions: Vec<(&'a str, Kind, Message)>,
    /// Fechar sem fazer nada. Sem isto, o aviso fica enquanto valer.
    pub close: Option<Message>,
}

impl<'a> Toast<'a> {
    pub fn new(color: Pick, text: impl Into<String>) -> Self {
        Self { color, icon: Icon::Warning, text: text.into(), actions: Vec::new(), close: None }
    }

    pub const fn icon(mut self, icon: Icon) -> Self {
        self.icon = icon;
        self
    }

    pub fn action(mut self, label: &'a str, kind: Kind, message: Message) -> Self {
        self.actions.push((label, kind, message));
        self
    }

    pub fn close(mut self, message: Message) -> Self {
        self.close = Some(message);
        self
    }

    fn view(self) -> Element<'a, Message> {
        let close = self.close.map(|message| {
            button(iced::widget::center(mark(Icon::Close, 10.0)))
                .kind(Kind::Quiet)
                .padding(0)
                .width(24)
                .height(24)
                .on_press(message)
        });
        let words = text(self.text).size(13).font(fonts::MEDIUM).width(Fill);
        let head = row![icons::icon(self.icon, 16.0, self.color), words].push(close);
        let actions = (!self.actions.is_empty()).then(|| {
            let buttons = self.actions.into_iter().map(|(label, kind, message)| {
                small(label, kind, theme::MEDIUM).on_press(message).into()
            });
            row![space::horizontal()].extend(buttons).spacing(8)
        });
        let content = column![head.spacing(10).align_y(Center)].push(actions).spacing(10);
        let toast = container(content).padding([10, 12]).width(Fill);
        opaque(toast.max_width(WIDTH).style(theme::toast(self.color)))
    }
}

/// Os primeiros, no alto e no meio. O resto da tela continua valendo cliques.
pub fn view(toasts: Vec<Toast<'_>>) -> Option<Element<'_, Message>> {
    if toasts.is_empty() {
        return None;
    }
    let list = column(toasts.into_iter().take(MOST).map(Toast::view)).spacing(8);
    let place = container(list.align_x(Center)).center_x(Fill);
    Some(place.padding(Padding::from([0, 16]).top(TOP)).into())
}
