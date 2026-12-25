//! Por cima do jogo: quem está falando agora, e mais nada.

use bandolargo_network::PeerId;
use bandolargo_window::Corner;
use iced::gradient::Linear;
use iced::widget::{column, container, row, space, text};
use iced::{Center, Degrees, Element, Fill, Size, border};

use super::fonts;
use super::theme::{self, Voice};
use super::widgets::{avatar, shorten};
use crate::app::Message;
use crate::portraits::Portraits;

const WIDTH: f32 = 176.0;
const FACE: f32 = 24.0;
const GAP: f32 = 6.0;
const PADDING: f32 = 8.0;
/// Com todos falando juntos, os primeiros bastam.
pub const MOST: usize = 5;

/// Quem aparece: o lugar, que dá a cor das iniciais, quem é e o nome.
pub type Talker<'a> = (usize, Option<PeerId>, &'a str);

/// O tamanho da janela com tantas pessoas.
#[allow(clippy::cast_precision_loss)]
pub fn size(people: usize) -> Size {
    let people = people.clamp(1, MOST) as f32;
    Size::new(WIDTH, 2.0 * PADDING + people * FACE + (people - 1.0) * GAP)
}

pub fn view<'a>(people: Vec<Talker<'a>>, portraits: &'a Portraits) -> Element<'a, Message> {
    let rows = people.into_iter().take(MOST).map(|(index, id, name)| {
        let face = avatar(name, index, FACE, Voice::Speaking, portraits.of(id));
        let name = text(shorten(name, 16)).size(13).font(fonts::SEMIBOLD);
        let name = name.wrapping(text::Wrapping::None);
        row![face, name].spacing(8).align_y(Center).into()
    });
    container(column(rows).spacing(GAP))
        .padding(PADDING)
        .width(Fill)
        .height(Fill)
        .style(theme::plain(|c| c.background))
        .into()
}

/// Uma amostra nas preferências: dois nomes neste canto de um jogo de mentira.
pub fn sample<'a>(people: [&'a str; 2], corner: Corner, opacity: f32) -> Element<'a, Message> {
    const FACE: f32 = 18.0;
    const TALL: f32 = 200.0;
    let faded = move |pick: theme::Pick| {
        move |theme: &iced::Theme| pick(theme::colors(theme)).scale_alpha(opacity)
    };
    let rows = people.into_iter().map(|name| {
        let (edge, back) = (faded(|c| c.success), faded(|c| c.accent));
        let face = container(space()).width(FACE).height(FACE).style(move |theme| {
            let border = border::rounded(theme::SMALL_RADIUS).color(edge(theme)).width(2);
            container::Style { border, ..container::background(back(theme)) }
        });
        let color = faded(|c| c.text);
        let name = text(shorten(name, 16)).size(12).font(fonts::SEMIBOLD);
        let name = name.style(move |theme| text::Style { color: Some(color(theme)) });
        row![face, name.wrapping(text::Wrapping::None)].spacing(6).align_y(Center).into()
    });
    let back = faded(|c| c.background);
    let panel = container(column(rows).spacing(5)).padding(7).width(132).style(move |theme| {
        let border = border::rounded(theme::RADIUS);
        container::Style { border, ..container::background(back(theme)) }
    });
    let place = container(panel).padding(12).width(Fill).height(Fill);
    let place = match corner {
        Corner::TopLeft => place,
        Corner::TopRight => place.align_right(Fill),
        Corner::BottomLeft => place.align_bottom(Fill),
        Corner::BottomRight => place.align_right(Fill).align_bottom(Fill),
    };
    // Cores claras e escuras, para se ver o quanto passa.
    let game = |theme: &iced::Theme| {
        let c = theme::colors(theme);
        let colors = Linear::new(Degrees(115.0))
            .add_stop(0.0, c.info)
            .add_stop(0.45, c.success)
            .add_stop(1.0, c.warning);
        container::Style {
            background: Some(colors.into()),
            border: border::rounded(theme::RADIUS),
            ..container::Style::default()
        }
    };
    container(place).width(Fill).height(TALL).style(game).into()
}
