//! Peças que se repetem nas telas, já no padrão da interface.

use iced::widget::image::{self, Handle};
use iced::widget::text::Wrapping;
use iced::widget::{Column, Text, center, column, container, pick_list, row, space, text};
use iced::{Center, Element, Fill, Theme};

use super::button::{Button, button, mark};
use super::fonts;
use super::icons::{self, Icon};
use super::reach::{Press, reach, step, toggle};
use super::switch::switch;
use super::theme::{self, Kind, Pick, Voice};

/// Deixa os campos com a mesma altura dos botões.
pub const FIELD: [f32; 2] = [9.9, 12.0];

/// Botão de texto. Sem `on_press` ele aparece apagado.
pub fn action<'a, Message: 'a>(label: &'a str, kind: Kind, width: f32) -> Button<'a, Message> {
    face(text(label).size(14).font(fonts::BOLD), kind, width, theme::CONTROL)
}

/// O mesmo, na altura menor.
pub fn small<'a, Message: 'a>(label: &'a str, kind: Kind, width: f32) -> Button<'a, Message> {
    face(text(label).size(12).font(fonts::BOLD), kind, width, theme::CONTROL_SMALL)
}

fn face<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    kind: Kind,
    width: f32,
    height: f32,
) -> Button<'a, Message> {
    button(center(content))
        .kind(kind)
        .padding([0, theme::BUTTON_PADDING])
        .width(width)
        .height(height)
}

/// Desce o texto o bastante para as letras ficarem no centro do ícone ao lado. A linha da fonte
/// reserva espaço para acentos e pernas, e sem isto o texto parece alto.
pub fn level<'a, Message: 'a>(label: Text<'a, Theme>) -> Element<'a, Message> {
    container(label).padding(iced::Padding::ZERO.top(1.5)).into()
}

/// Botão com ícone. A cor do ícone acompanha a do texto.
pub fn with_icon<'a, Message: 'a>(
    icon: Icon,
    label: impl text::IntoFragment<'a>,
    (size, gap): (f32, f32),
    kind: Kind,
    (width, height): (f32, f32),
) -> Button<'a, Message> {
    let label = text(label).size(size).font(fonts::SEMIBOLD).wrapping(Wrapping::None);
    let content = row![mark(icon, size + 4.0), level(label)].spacing(gap).align_y(Center);
    face(content, kind, width, height)
}

/// Quantas coisas há por ler, em amarelo, até 999. `None` se não há nenhuma.
pub fn count<'a, Message: 'a>(unread: usize) -> Option<Element<'a, Message>> {
    let words = if unread > 999 { "999+".to_owned() } else { unread.to_string() };
    (unread > 0).then(|| tally(words))
}

/// Um aviso curto, no mesmo amarelo.
pub fn tally<'a, Message: 'a>(words: String) -> Element<'a, Message> {
    let words = text(words).size(11).font(fonts::BOLD).wrapping(Wrapping::None);
    container(words).padding([1, 6]).style(theme::count).into()
}

/// Botão com ícone e, depois do nome, quantas coisas há por ler.
pub fn with_count<'a, Message: 'a>(
    icon: Icon,
    label: &'a str,
    count: Option<Element<'a, Message>>,
    kind: Kind,
    (width, height): (f32, f32),
) -> Button<'a, Message> {
    let label = text(label).size(12).font(fonts::SEMIBOLD).wrapping(Wrapping::None);
    let content = row![mark(icon, 16.0), level(label)].push(count).spacing(6).align_y(Center);
    face(content, kind, width, height)
}

/// Item de uma lista lateral, alinhado à esquerda.
pub fn tab<'a, Message: 'a>(
    icon: Icon,
    label: &'a str,
    selected: bool,
    height: f32,
) -> Button<'a, Message> {
    let kind = if selected { Kind::Selected } else { Kind::Quiet };
    let label = text(label).size(13).font(fonts::SEMIBOLD).wrapping(Wrapping::None);
    let content = row![mark(icon, 17.0), level(label)].spacing(10).align_y(Center);
    button(container(content).center_y(Fill)).kind(kind).padding([0, 12]).width(206).height(height)
}

pub fn title(label: &str) -> Text<'_, Theme> {
    text(label).size(18).font(fonts::BOLD)
}

pub fn caption<'a>(label: impl text::IntoFragment<'a>) -> Text<'a, Theme> {
    text(label).size(12).font(fonts::MEDIUM).style(theme::tinted(|c| c.secondary))
}

pub fn quiet(label: &str) -> Text<'_, Theme> {
    text(label).size(14).style(theme::tinted(|c| c.secondary))
}

/// Nome em cima, controle embaixo.
pub fn field<'a, Message: 'a>(
    label: &'a str,
    control: impl Into<Element<'a, Message>>,
) -> Column<'a, Message, Theme> {
    column![caption(label), control.into()].spacing(6)
}

pub fn input<'a, Message: Clone + 'a>(
    hint: &str,
    value: &str,
    on_input: impl Fn(String) -> Message + 'a,
) -> iced::widget::TextInput<'a, Message, Theme> {
    iced::widget::text_input(hint, value)
        .on_input(on_input)
        .style(theme::input)
        .size(14)
        .padding(FIELD)
}

pub fn select<'a, T, Message>(
    options: Vec<T>,
    selected: Option<T>,
    on_select: impl Fn(T) -> Message + 'a,
) -> Element<'a, Message>
where
    T: ToString + PartialEq + Clone + 'a,
    Message: Clone + 'a,
{
    let now = options.iter().position(|option| Some(option) == selected.as_ref());
    let all = options.clone();
    let on_select = std::rc::Rc::new(on_select);
    let pick = on_select.clone();
    let list = pick_list(options, selected, move |option| pick(option))
        .style(theme::select)
        .menu_style(theme::menu)
        .text_size(14)
        .padding(FIELD)
        .width(Fill);
    // As setas trocam a opção sem abrir a lista.
    let choose = move |press| {
        let next = match (press, now) {
            (Press::Use | Press::Menu, _) => return None,
            (_, None) => 0,
            // Na lista, a seguinte fica embaixo.
            (Press::Less, Some(now)) => now + 1,
            (Press::More, Some(now)) => now.checked_sub(1)?,
        };
        all.get(next).cloned().map(|option| on_select(option))
    };
    reach(list, choose).into()
}

/// Barra de arrastar, com o desenho da de volume. Só grava ao soltar.
pub fn slide<'a, T>(
    limits: std::ops::RangeInclusive<T>,
    value: T,
    by: u8,
    on_change: impl Fn(T) -> crate::app::Message + 'a,
) -> Element<'a, crate::app::Message>
where
    T: Copy + From<u8> + PartialOrd + Into<f64> + num_traits::FromPrimitive + 'a,
{
    slider(limits, value, by, None, on_change)
}

/// A mesma, com uma cor de cada lado da peça, de um em um.
pub fn slide_between<'a>(
    limits: std::ops::RangeInclusive<i16>,
    value: i16,
    sides: (theme::Pick, theme::Pick),
    on_change: impl Fn(i16) -> crate::app::Message + 'a,
) -> Element<'a, crate::app::Message> {
    slider(limits, value, 1, Some(sides), on_change)
}

fn slider<'a, T>(
    limits: std::ops::RangeInclusive<T>,
    value: T,
    by: u8,
    sides: Option<(theme::Pick, theme::Pick)>,
    on_change: impl Fn(T) -> crate::app::Message + 'a,
) -> Element<'a, crate::app::Message>
where
    T: Copy + From<u8> + PartialOrd + Into<f64> + num_traits::FromPrimitive + 'a,
{
    let ends = (*limits.start(), *limits.end());
    let (first, last): (f64, f64) = (ends.0.into(), ends.1.into());
    #[allow(clippy::cast_possible_truncation)]
    let part = ((value.into() - first) / (last - first).max(1.0)) as f32;
    let on_change = std::rc::Rc::new(on_change);
    let drag = on_change.clone();
    let bar = iced::widget::slider(limits, value, move |value| drag(value))
        .step(T::from(by))
        .height(super::volume::HEIGHT)
        .on_release(crate::app::Message::Persist)
        .style(theme::grip);
    let change = move |press| {
        let next = step(value, press, f64::from(by), ends)?;
        T::from_f64(next).map(|next| on_change(next))
    };
    let bar = super::volume::grip(bar, part);
    let bar = match sides {
        Some((left, right)) => bar.sides(left, right),
        None => bar,
    };
    reach(bar, change).after(crate::app::Message::Persist).into()
}

/// O nome e o valor de agora, em cima da barra. Um clique no valor volta ao de sempre.
pub fn measured<'a>(
    label: impl text::IntoFragment<'a>,
    value: String,
    width: f32,
    usual: crate::app::Message,
    bar: Element<'a, crate::app::Message>,
) -> Element<'a, crate::app::Message> {
    let label = text(label).size(14).style(theme::tinted(|c| c.secondary)).width(Fill);
    let label = label.wrapping(text::Wrapping::None);
    let head = row![label, worth(value, width, usual)].spacing(6).align_y(Center);
    column![head, bar].spacing(2).into()
}

/// O valor de uma barra. A largura é fixa, para nada andar enquanto se arrasta.
fn worth<'a>(
    value: String,
    width: f32,
    usual: crate::app::Message,
) -> Element<'a, crate::app::Message> {
    let words = text(value).size(13).font(fonts::BOLD).wrapping(text::Wrapping::None);
    let reset = crate::app::Message::Settle(Box::new(usual));
    button(center(words))
        .kind(Kind::Badge)
        .padding(0)
        .width(width)
        .height(25)
        .on_press(reset)
        .into()
}

/// Volume de 0 a `limit` por cento, com o nome e a porcentagem em cima.
pub fn volume<'a>(
    label: impl text::IntoFragment<'a>,
    percent: u16,
    limit: u16,
    on_change: impl Fn(u16) -> crate::app::Message + 'a,
) -> Element<'a, crate::app::Message> {
    let usual = on_change(super::volume::USUAL);
    measured(label, format!("{percent}%"), 53.0, usual, grip(percent, limit, on_change))
}

/// Só a barra de volume. Só grava ao soltar.
pub fn grip<'a>(
    percent: u16,
    limit: u16,
    on_change: impl Fn(u16) -> crate::app::Message + 'a,
) -> Element<'a, crate::app::Message> {
    let on_change = std::rc::Rc::new(on_change);
    let drag = on_change.clone();
    let bar = iced::widget::slider(0..=limit, percent, move |now| drag(now))
        .step(5_u16)
        .height(super::volume::HEIGHT)
        .on_release(crate::app::Message::Persist)
        .style(theme::grip);
    let change = move |press| {
        let next = step(percent, press, 5.0, (0, limit))?;
        num_traits::FromPrimitive::from_f64(next).map(|next: u16| on_change(next))
    };
    let bar = super::volume::grip(bar, super::volume::part(percent, limit));
    let has_more = limit > super::volume::USUAL;
    let bar =
        if has_more { bar.usual(super::volume::part(super::volume::USUAL, limit)) } else { bar };
    reach(bar, change).after(crate::app::Message::Persist).into()
}

/// A porcentagem. Um clique volta a 100%.
pub fn percentage<'a>(
    percent: u16,
    on_change: &impl Fn(u16) -> crate::app::Message,
) -> Element<'a, crate::app::Message> {
    worth(format!("{percent}%"), 53.0, on_change(super::volume::USUAL))
}

/// Liga e desliga, com a explicação embaixo do nome.
pub fn option<'a, Message: Clone + 'a>(
    label: &'a str,
    hint: &'a str,
    on: bool,
    on_toggle: impl Fn(bool) -> Message,
) -> Element<'a, Message> {
    let hint = (!hint.is_empty()).then(|| caption(hint));
    let words =
        column![text(label).size(14).font(fonts::SEMIBOLD)].push(hint).spacing(2).width(Fill);
    let other = on_toggle(!on);
    let switch = switch(on, other.clone());
    toggle(row![words, switch].spacing(12).align_y(Center), other)
}

/// Uma escolha entre poucas, todas à vista.
pub fn segmented<'a, T: PartialEq + 'a, Message: Clone + 'a>(
    options: impl IntoIterator<Item = (T, &'a str)>,
    selected: &T,
    on_select: impl Fn(T) -> Message,
) -> Element<'a, Message> {
    let buttons = options.into_iter().map(|(value, label)| {
        let kind = if value == *selected { Kind::Selected } else { Kind::Quiet };
        small(label, kind, 0.0).width(Fill).on_press(on_select(value)).into()
    });
    container(row(buttons).spacing(4)).padding(4).style(theme::inset).into()
}

/// Cartões em uma coluna ou, com espaço, em duas. Em cada par, o da esquerda vem antes.
pub fn columns<'a, Message: 'a>(
    is_wide: bool,
    [left, right]: [Vec<Element<'a, Message>>; 2],
) -> Element<'a, Message> {
    if is_wide && !right.is_empty() {
        let side = |cards| column(cards).spacing(16).width(Fill);
        row![side(left), side(right)].spacing(16).into()
    } else {
        column(left.into_iter().chain(right)).spacing(16).into()
    }
}

pub fn card<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
) -> iced::widget::Container<'a, Message, Theme> {
    container(content).padding(20).style(theme::panel)
}

/// Diz o que houve, o que continua funcionando e o que fazer.
pub fn alert<'a, Message: Clone + 'a>(
    color: Pick,
    title: &'a str,
    detail: impl text::IntoFragment<'a>,
    action: Option<Button<'a, Message>>,
) -> Element<'a, Message> {
    let mut words = row![].spacing(6);
    if !title.is_empty() {
        words = words.push(text(title).size(14).font(fonts::BOLD));
    }
    let words = words.push(text(detail).size(14)).wrap();
    let content = row![icons::icon(Icon::Warning, 18.0, color), container(words).width(Fill)]
        .push(action)
        .spacing(12)
        .align_y(Center);
    container(content).padding([8, 14]).width(Fill).style(theme::alert(color)).into()
}

/// Corta nomes longos demais para o cartão.
pub fn shorten(name: &str, most: usize) -> String {
    if name.chars().count() <= most {
        return name.to_owned();
    }
    let start: String = name.chars().take(most - 1).collect();
    format!("{}…", start.trim_end())
}

/// Rodapé: ação principal embaixo à direita, as outras embaixo à esquerda.
/// `below`, com o que houver em cima dele. O campo de escrever fica sempre no mesmo lugar da árvore:
/// quando algo aparece em cima, ele não é refeito, e o cursor não sai de lá.
pub fn under<'a, Message: 'a>(
    above: impl IntoIterator<Item = Option<Element<'a, Message>>>,
    below: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let above: Vec<_> = above.into_iter().flatten().collect();
    let gap = if above.is_empty() { 0.0 } else { 8.0 };
    let above = container(column(above).spacing(8)).padding(iced::Padding::ZERO.bottom(gap));
    column![above, below.into()].into()
}

pub fn footer<'a, Message: 'a>(
    others: impl Into<Element<'a, Message>>,
    main: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    row![others.into(), space::horizontal(), main.into()].align_y(Center).into()
}

pub fn scroll<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    // A barra fica ao lado do conteúdo, e só quando há o que rolar.
    let bar = iced::widget::scrollable(content).spacing(4).style(theme::scroll);
    super::motion::glide(bar.width(Fill).height(Fill))
}

/// Até duas iniciais do nome.
/// Contorno de quem fala, em volta das iniciais ou da foto.
const EDGE: f32 = 2.0;

pub fn initials(name: &str) -> String {
    let mut words = name.split_whitespace();
    let first = words.next().unwrap_or("?");
    let letters: String = match words.next_back() {
        Some(last) => first.chars().take(1).chain(last.chars().take(1)).collect(),
        None => first.chars().take(2).collect(),
    };
    letters.to_uppercase()
}

pub fn avatar<'a, Message: 'a>(
    name: &str,
    index: usize,
    size: f32,
    voice: Voice,
    photo: Option<&Handle>,
) -> Element<'a, Message> {
    let face: Element<'_, Message> = match photo {
        Some(photo) => image::Image::new(photo.clone())
            .width(Fill)
            .height(Fill)
            .border_radius(theme::RADIUS - EDGE)
            .into(),
        None => text(initials(name)).size(size * 0.33).font(fonts::BOLD).into(),
    };
    let padding = if photo.is_some() { EDGE } else { 0.0 };
    container(face).center(size).padding(padding).style(theme::avatar(index, voice)).into()
}

/// O nome, a cor das iniciais, a foto e como está a voz.
pub type Face<'a> = (&'a str, usize, Option<&'a Handle>, Voice);

/// As fotos de quem está em um lugar, com o nome ao parar o mouse. Se não couberem todas, a última
/// diz quantas faltam.
pub fn faces<'a, Message: 'a>(all: Vec<Face<'a>>, size: f32, most: usize) -> Element<'a, Message> {
    let shown = if all.len() > most { most - 1 } else { all.len() };
    let more = (all.len() > shown).then(|| {
        let names: Vec<_> = all[shown..].iter().map(|(name, ..)| shorten(name, 24)).collect();
        let count = text(format!("+{}", names.len())).size(11).font(fonts::BOLD);
        let count = container(count).center(size).style(theme::inset);
        super::hint::hint(count, names.join(", "), super::hint::Side::Above)
    });
    let faces = all.into_iter().take(shown).map(|(name, index, photo, voice)| {
        let face = avatar(name, index, size, voice, photo);
        super::hint::hint(face, shorten(name, 24), super::hint::Side::Above)
    });
    row(faces).push(more).spacing(6).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_names_end_in_dots() {
        assert_eq!(shorten("Olá", 3), "Olá");
        assert_eq!(shorten("Ação longa", 6), "Ação…");
    }

    #[test]
    fn initials_handle_any_name() {
        for (name, expected) in
            [("Gabriel", "GA"), ("zé da bia", "ZB"), ("É", "É"), ("", "?"), ("🐱 gato", "🐱G")]
        {
            assert_eq!(initials(name), expected);
        }
    }
}
