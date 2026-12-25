//! A janela de emojis e stickers, onde o mouse clicou. Serve para escrever e para reagir.

use bandolargo_i18n::Texts;
use iced::widget::{Id, column, container, mouse_area, opaque, row, space, svg, text};
use iced::{Center, ContentFit, Element, Fill, Padding, Point, Size};

use super::button::{button, mark};
use super::hint::{Side, hint};
use super::icons::Icon;
use super::motion::unfold;
use super::theme::{self, Kind};
use super::widgets::{input, quiet, scroll, segmented};
use crate::app::Message;
use crate::app::picker::{Page, Picker, PickerMessage};
use crate::emoji::{self, Emoji, GROUPS};
use crate::pictures::Picture;
use crate::stickers::{self, Sticker};

pub const FIELD: &str = "emoji";
const WIDTH: f32 = 348.0;
const HEIGHT: f32 = 372.0;
const PADDING: f32 = 10.0;
/// Lado de cada emoji e do botão dele, e quantos cabem em uma linha.
const ART: f32 = 26.0;
const CELL: f32 = 39.0;
const IN_ROW: usize = 8;
const STICKER: f32 = 74.0;
const STICKERS_IN_ROW: usize = 4;
const MARGIN: f32 = 8.0;

const fn send(message: PickerMessage) -> Message {
    Message::Picker(message)
}

/// Um emoji desenhado, com `side` pontos. O que não temos aparece como o sistema o escreve.
pub fn art<'a, M: 'a>(emoji: &str, side: f32) -> Element<'a, M> {
    match emoji::art(emoji) {
        Some(art) => svg(art).width(side).height(side).into(),
        None => text(emoji.to_owned()).size(side * 0.8).into(),
    }
}

pub fn view<'a>(
    t: &'a Texts,
    picker: &'a Picker,
    recent: &'a [String],
    stickers: Option<&'a [Sticker]>,
    window: Size,
) -> Element<'a, Message> {
    let p = &t.picker;
    let writes = picker.wish.writes();
    let tabs = writes.then(|| {
        let tabs = [(Page::Emojis, p.emojis), (Page::Stickers, p.stickers)];
        segmented(tabs, &picker.page, |page| send(PickerMessage::Page(page)))
    });
    let body = match picker.page {
        Page::Stickers if writes => collection(t, stickers),
        _ => emojis(t, picker, recent),
    };
    let height = HEIGHT.min(window.height - 2.0 * MARGIN);
    let content = column![].push(tabs).push(container(body).height(Fill)).spacing(8);
    let panel = container(content).padding(PADDING).width(WIDTH).height(height);
    let panel = panel.style(theme::panel);
    let middle = Point::new((window.width - WIDTH) / 2.0, (window.height - height) / 2.0);
    let at = picker.at.unwrap_or(middle);
    // O botão fica embaixo, quase sempre: a janela abre para cima dele, e para a esquerda se não
    // couber.
    let left = (at.x - WIDTH / 2.0).min(window.width - WIDTH - MARGIN).max(MARGIN);
    let above = at.y - height - 20.0;
    let top = if above >= MARGIN { above } else { at.y + 20.0 };
    let top = top.min(window.height - height - MARGIN).max(MARGIN);
    let from = if above >= MARGIN { 1.0 } else { 0.0 };
    let place = container(opaque(unfold(from, panel))).padding(Padding::ZERO.left(left).top(top));
    let close = send(PickerMessage::Close);
    let back = mouse_area(place.width(Fill).height(Fill));
    opaque(back.on_press(close.clone()).on_right_press(close))
}

fn one<'a>(emoji: &'a str) -> Element<'a, Message> {
    button(iced::widget::center(art(emoji, ART)))
        .kind(Kind::Quiet)
        .padding(0)
        .width(CELL)
        .height(CELL)
        .on_press(send(PickerMessage::Emoji(emoji.to_owned())))
        .into()
}

fn grid<'a>(all: impl IntoIterator<Item = &'a str>) -> Element<'a, Message> {
    let all: Vec<&str> = all.into_iter().collect();
    let rows = all.chunks(IN_ROW).map(|some| row(some.iter().map(|it| one(it))).into());
    column(rows).into()
}

fn emojis<'a>(t: &'a Texts, picker: &'a Picker, recent: &'a [String]) -> Element<'a, Message> {
    let p = &t.picker;
    let search = input(p.search, &picker.typed, |typed| send(PickerMessage::Type(typed)))
        .id(Id::new(FIELD))
        .size(13)
        .padding([7, 12]);
    let texts = |all: &'static [Emoji]| all.iter().map(|it| it.text);
    let typed = picker.typed.trim();
    let shown: Element<'a, Message> =
        if !typed.is_empty() {
            let found = emoji::find(typed);
            if found.is_empty() {
                container(quiet(p.nothing)).center_x(Fill).padding([24, 0]).into()
            } else {
                grid(found.into_iter().map(|it| it.text))
            }
        } else if let Some(group) = picker.group {
            grid(texts(GROUPS[group.min(GROUPS.len() - 1)]))
        } else {
            // Os meus primeiro, e os de sempre até haver outros.
            let known = recent.iter().map(String::as_str);
            let usual = emoji::USUAL.into_iter().filter(|it| !recent.iter().any(|own| own == it));
            grid(
                known.chain(usual).chain(texts(GROUPS[0]).filter(|it| {
                    !recent.iter().any(|own| own == it) && !emoji::USUAL.contains(it)
                })),
            )
        };
    let chosen = |is_it: bool| if is_it && typed.is_empty() { Kind::Selected } else { Kind::Quiet };
    let recents = button(iced::widget::center(mark(Icon::Clock, 16.0)))
        .kind(chosen(picker.group.is_none()))
        .padding(0)
        .width(CELL)
        .height(34)
        .on_press(send(PickerMessage::Group(None)));
    let groups = GROUPS.iter().enumerate().map(|(at, group)| {
        button(iced::widget::center(art(group[0].text, 20.0)))
            .kind(chosen(picker.group == Some(at)))
            .padding(0)
            .width(CELL)
            .height(34)
            .on_press(send(PickerMessage::Group(Some(at))))
            .into()
    });
    let groups = row![recents].extend(groups).spacing(6);
    column![search, container(scroll(shown)).height(Fill), groups].spacing(8).into()
}

/// A coleção. O primeiro lugar é para fazer um novo.
fn collection<'a>(t: &'a Texts, all: Option<&'a [Sticker]>) -> Element<'a, Message> {
    let p = &t.picker;
    let Some(all) = all else {
        return container(quiet(t.files.loading)).center(Fill).into();
    };
    let new = button(iced::widget::center(mark(Icon::Plus, 24.0)))
        .kind(Kind::Secondary)
        .padding(0)
        .width(STICKER)
        .height(STICKER)
        .on_press(send(PickerMessage::Make));
    let new = hint(new, p.make, Side::Below);
    let one = |(at, sticker): (usize, &'a Sticker)| -> Element<'a, Message> {
        let picture = sticker.picture.now().map(|(handle, _)| {
            iced::widget::image::Image::new(handle.clone())
                .width(Fill)
                .height(Fill)
                .content_fit(ContentFit::Contain)
        });
        let face = button(container(column![].push(picture)).padding(5).center(Fill))
            .kind(Kind::Quiet)
            .padding(0)
            .width(STICKER)
            .height(STICKER)
            .on_press(send(PickerMessage::Sticker(at)));
        let drop = button(iced::widget::center(mark(Icon::Close, 9.0)))
            .kind(Kind::Secondary)
            .padding(0)
            .width(22)
            .height(22)
            .on_press(send(PickerMessage::Drop(at)));
        let drop = container(hint(drop, p.drop, Side::Above)).align_right(STICKER).padding(2);
        iced::widget::hover(face, drop)
    };
    let has_room = all.len() < stickers::MOST;
    let new = has_room.then_some(new);
    let tiles: Vec<_> = new.into_iter().chain(all.iter().enumerate().map(one)).collect();
    let mut rows = column![].spacing(8);
    let mut line = row![].spacing(8);
    for (at, tile) in tiles.into_iter().enumerate() {
        if at > 0 && at % STICKERS_IN_ROW == 0 {
            rows = rows.push(std::mem::replace(&mut line, row![].spacing(8)));
        }
        line = line.push(tile);
    }
    let none = all.is_empty().then(|| {
        let words = quiet(p.none).center();
        container(words).center_x(Fill).padding([20, 16])
    });
    scroll(column![rows.push(line), none, space().height(4)].width(Fill))
}

/// O campo de escrever, com o botão que a abre na ponta.
pub fn beside<'a>(
    field: iced::widget::TextInput<'a, Message, iced::Theme>,
    t: &'a Texts,
    wish: super::menu::Wish,
) -> Element<'a, Message> {
    let field = field.padding(Padding::from(super::widgets::FIELD).right(70));
    let target = super::menu::Target::Style(wish);
    let style = button(iced::widget::center(mark(Icon::Aa, 17.0)))
        .kind(Kind::Quiet)
        .padding(0)
        .width(30)
        .height(30)
        .on_press(Message::Menu(Some(super::menu::Menu { target, at: None })));
    let style = hint(super::menu::opener(style, target), t.chat.style, Side::Above);
    let tools = iced::widget::row![style, opener(t, wish)].spacing(2);
    let smile = container(tools).align_right(Fill).center_y(theme::CONTROL);
    iced::widget::stack![field, smile.padding(Padding::ZERO.right(5))].into()
}

fn opener<'a>(t: &'a Texts, wish: super::menu::Wish) -> Element<'a, Message> {
    let target = super::menu::Target::Emoji(wish);
    let smile = button(iced::widget::center(mark(Icon::Smile, 18.0)))
        .kind(Kind::Quiet)
        .padding(0)
        .width(30)
        .height(30)
        .on_press(Message::Menu(Some(super::menu::Menu { target, at: None })));
    hint(super::menu::opener(smile, target), t.picker.open, Side::Above)
}

/// Os emojis de uma mensagem que só tem isto, grandes.
pub fn large<'a, M: 'a>(all: &[&'static Emoji]) -> Element<'a, M> {
    let side = if all.len() == 1 { 56.0 } else { 40.0 };
    let all = all.iter().map(|it| art(it.text, side));
    container(row(all).spacing(6).align_y(Center)).padding([2, 0]).into()
}

/// Só para as imagens animadas da coleção pedirem a tela.
pub fn is_moving(all: &[Sticker]) -> bool {
    all.iter().any(|it| matches!(it.picture, Picture::Moving(_)))
}
