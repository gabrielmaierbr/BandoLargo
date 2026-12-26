//! Avisos pequenos, por cima da tela, que não empurram nada.

use iced::widget::{column, container, opaque, row, space, text};
use iced::{Center, Element, Fill, Padding};

use super::button::{button, mark};
use super::fonts;
use super::icons::{self, Icon};
use super::loader::loader;
use super::motion::{passing, unfold};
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
    /// Algo está sendo tentado: o gato no lugar do ícone.
    pub is_busy: bool,
    pub text: String,
    /// O que dá para fazer, do menos ao mais provável.
    pub actions: Vec<(&'a str, Kind, Message)>,
    /// Clicar no próprio aviso. Sem isto, com um botão só, é o mesmo que clicar nele.
    pub press: Option<Message>,
    /// Fechar sem fazer nada. Sem isto, o aviso fica enquanto valer.
    pub close: Option<Message>,
}

/// O que se lembra de um aviso, para ele sumir com calma.
#[derive(Debug, Clone)]
pub struct Echo {
    color: Pick,
    icon: Icon,
    is_busy: bool,
    pub text: String,
}

impl Echo {
    pub fn of(toast: &Toast<'_>) -> Self {
        let Toast { color, icon, is_busy, text, .. } = toast;
        Self { color: *color, icon: *icon, is_busy: *is_busy, text: text.clone() }
    }

    fn view<'a>(&self) -> Element<'a, Message> {
        let toast = Toast::new(self.color, self.text.clone()).icon(self.icon);
        let toast = Toast { is_busy: self.is_busy, ..toast };
        passing(true, unfold(0.0, toast.view()))
    }
}

impl<'a> Toast<'a> {
    pub fn new(color: Pick, text: impl Into<String>) -> Self {
        let (icon, actions) = (Icon::Warning, Vec::new());
        Self { color, icon, is_busy: false, text: text.into(), actions, press: None, close: None }
    }

    pub const fn icon(mut self, icon: Icon) -> Self {
        self.icon = icon;
        self
    }

    pub const fn busy(mut self) -> Self {
        self.is_busy = true;
        self
    }

    pub fn action(mut self, label: &'a str, kind: Kind, message: Message) -> Self {
        self.actions.push((label, kind, message));
        self
    }

    pub fn press(mut self, message: Message) -> Self {
        self.press = Some(message);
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
        let icon = if self.is_busy {
            loader(36.0)
        } else {
            icons::icon(self.icon, 16.0, self.color).into()
        };
        let has_arrow = self.press.is_some() && self.actions.is_empty();
        // Com um botão só, clicar no aviso é o mesmo que clicar nele.
        let only = match &self.actions[..] {
            [(_, _, message)] => Some(message.clone()),
            _ => None,
        };
        let press = self.press.or(only);
        let is_link = press.is_some();
        let words = row![icon, words]
            .push(has_arrow.then(|| icons::icon(Icon::Forward, 14.0, |c| c.secondary)))
            .spacing(10)
            .align_y(Center);
        let words: Element<'_, _> = match press {
            Some(message) => {
                let link = button(words).kind(Kind::Quiet).padding([8, 8]).width(Fill);
                link.on_press(message).into()
            }
            None => words.into(),
        };
        let head = row![words].push(close);
        let actions = (!self.actions.is_empty()).then(|| {
            let buttons = self.actions.into_iter().map(|(label, kind, message)| {
                small(label, kind, theme::MEDIUM).on_press(message).into()
            });
            row![space::horizontal()].extend(buttons).spacing(8)
        });
        let content = column![head.spacing(10).align_y(Center)].push(actions).spacing(10);
        let padding = if is_link { [4, 6] } else { [10, 12] };
        let toast = container(content).padding(padding).width(Fill);
        opaque(toast.max_width(WIDTH).style(theme::toast(self.color)))
    }
}

/// Os primeiros, no alto e no meio. O resto da tela continua valendo cliques. `gone`: os que acabaram
/// de sair.
pub fn view<'a>(toasts: Vec<Toast<'a>>, gone: &[Echo]) -> Option<Element<'a, Message>> {
    if toasts.is_empty() && gone.is_empty() {
        return None;
    }
    let list = toasts.into_iter().take(MOST);
    let list = list.map(|toast| passing(false, unfold(0.0, toast.view())));
    let list = column(list.chain(gone.iter().take(MOST).map(Echo::view))).spacing(8);
    let place = container(list.align_x(Center)).center_x(Fill);
    Some(place.padding(Padding::from([0, 16]).top(TOP)).into())
}
