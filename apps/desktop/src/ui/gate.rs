//! Quem está usando? Os perfis deste computador, e o PIN de cada um.

use bandolargo_i18n::Texts;
use bandolargo_storage::pin::Trouble;
use bandolargo_storage::profiles;
use iced::widget::{Id, column, container, row, stack, text};
use iced::{Center, Element, Fill, Padding};

use super::button::{button, mark};
use super::fonts;
use super::icons::{self, Icon};
use super::motion::enter;
use super::theme::{self, Kind, Voice};
use super::widgets::{
    action, avatar, caption, card, footer, input, quiet, scroll, shorten, small, title,
};
use crate::app::{Gate, GateMessage, Message, Shown, Step};

pub const PIN_FIELD: &str = "pin";
const FACE: f32 = 112.0;
const TILE: f32 = 148.0;

const fn send(message: GateMessage) -> Message {
    Message::Gate(message)
}

pub fn trouble(t: &Texts, trouble: Trouble) -> String {
    let p = &t.profiles;
    match trouble {
        Trouble::Wrong => p.pin_wrong.to_owned(),
        Trouble::Wait(left) => (p.pin_wait)(&super::staff::span(left.as_secs().max(1))),
        Trouble::Size => p.pin_size.to_owned(),
        Trouble::Broken => p.broken.to_owned(),
    }
}

/// O nome de um perfil que ainda não tem um.
fn name_of(t: &Texts, shown: &Shown) -> String {
    let name = shown.profile.name.trim();
    if name.is_empty() { t.settings.no_name.to_owned() } else { shorten(name, 16) }
}

fn tile<'a>(
    face: Element<'a, Message>,
    name: String,
    message: Option<GateMessage>,
) -> Element<'a, Message> {
    let name = text(name).size(14).font(fonts::SEMIBOLD).wrapping(text::Wrapping::None);
    let content = column![face, name].spacing(10).align_x(Center);
    button(container(content).center_x(Fill))
        .kind(Kind::Quiet)
        .padding([14, 8])
        .width(TILE)
        .on_press_maybe(message.map(send))
        .into()
}

/// Um quadrado do tamanho de uma foto, com um símbolo.
fn blank<'a>(icon: Icon) -> Element<'a, Message> {
    container(mark(icon, 30.0)).center(FACE).style(theme::inset).into()
}

pub fn view<'a>(t: &'a Texts, dark: bool, gate: &'a Gate) -> Element<'a, Message> {
    let content = match &gate.step {
        Step::Choose => choose(t, dark, gate),
        Step::Pin { id, removes } => pin(t, gate, id, *removes),
        Step::Remove(id) => remove(t, gate, id),
        Step::Unlinked => unlinked(t),
        Step::Elsewhere => {
            let close = Some(send(GateMessage::Back));
            let popup = super::dialog::over(None, elsewhere(t), close);
            stack![choose(t, dark, gate), popup].into()
        }
        Step::Import(_) => import(t, gate),
    };
    // Cada passo surge com suavidade, em vez de trocar de repente.
    let step = match &gate.step {
        Step::Choose | Step::Elsewhere => 40_u64,
        Step::Pin { .. } => 41,
        Step::Remove(_) => 42,
        Step::Import(_) => 43,
        Step::Unlinked => 44,
    };
    let content = enter(step, container(content).center(Fill));
    container(content).style(theme::plain(|c| c.background)).into()
}

fn choose<'a>(t: &'a Texts, dark: bool, gate: &'a Gate) -> Element<'a, Message> {
    let p = &t.profiles;
    let one = |(index, shown): (usize, &'a Shown)| {
        let profile = &shown.profile;
        let face = avatar(&profile.name, index, FACE, Voice::Quiet, shown.face());
        let lock = profile.has_pin.then(|| {
            let lock = container(icons::icon(Icon::Lock, 14.0, |c| c.text)).center(26);
            container(lock.style(theme::panel)).align_right(FACE).align_bottom(FACE)
        });
        // O primeiro não se apaga: a pasta dele guarda os outros.
        let can_remove = gate.managing && !profile.id.is_empty();
        let remove = can_remove.then(|| {
            let remove = small(p.remove, Kind::Danger, theme::SMALL);
            remove.on_press(send(GateMessage::AskRemove(profile.id.clone())))
        });
        // Gerenciando também se entra: apagar tem o próprio botão, e ninguém fica preso aqui.
        let message = Some(GateMessage::Pick(profile.id.clone()));
        let face = stack![face].push(lock).into();
        column![tile(face, name_of(t, shown), message)]
            .push(remove)
            .spacing(4)
            .align_x(Center)
            .into()
    };
    let has_room = gate.all.len() < profiles::MOST && !gate.managing;
    let new = has_room.then(|| tile(blank(Icon::Plus), p.new.to_owned(), Some(GateMessage::New)));
    let import = has_room
        .then(|| tile(blank(Icon::Download), p.import.to_owned(), Some(GateMessage::Import)));
    let tiles = row(gate.all.iter().enumerate().map(one)).extend(new).extend(import).spacing(12);
    let label = if gate.managing { p.done } else { p.manage };
    let manage = (gate.all.len() > 1 || gate.managing)
        .then(|| small(label, Kind::Quiet, theme::LARGE).on_press(send(GateMessage::Manage)));
    let trouble = gate.trouble.map(|it| caption(trouble(t, it)).style(theme::tinted(|c| c.danger)));
    let content = column![
        icons::symbol(dark, 64.0),
        text(p.who).size(26).font(fonts::BOLD),
        tiles.wrap().vertical_spacing(12).align_x(iced::alignment::Horizontal::Center),
    ];
    let content = content.push(trouble).push(manage).spacing(24).align_x(Center);
    let content = container(content.max_width(960)).padding(Padding::from([56, 24]));
    scroll(content.center_x(Fill))
}

fn field<'a>(gate: &'a Gate, hint: &'a str, hides: bool) -> iced::widget::TextInput<'a, Message> {
    let ready = (!gate.typed.is_empty()).then(|| send(GateMessage::Enter));
    input(hint, &gate.typed, |typed| send(GateMessage::Typed(typed)))
        .id(Id::new(PIN_FIELD))
        .secure(hides)
        .on_submit_maybe(ready)
}

fn back<'a>(t: &'a Texts) -> super::button::Button<'a, Message> {
    action(t.actions.cancel, Kind::Secondary, theme::MEDIUM).on_press(send(GateMessage::Back))
}

fn pin<'a>(t: &'a Texts, gate: &'a Gate, id: &str, removes: bool) -> Element<'a, Message> {
    let p = &t.profiles;
    let found = gate.all.iter().enumerate().find(|(_, it)| it.profile.id == id);
    let who = found.map(|(index, shown)| {
        let face = avatar(&shown.profile.name, index, FACE, Voice::Quiet, shown.face());
        let name = text(name_of(t, shown)).size(20).font(fonts::BOLD);
        column![face, name].spacing(14).align_x(Center)
    });
    let wrong = gate.trouble.map(|it| caption(trouble(t, it)).style(theme::tinted(|c| c.danger)));
    let ready = (!gate.typed.is_empty()).then(|| send(GateMessage::Enter));
    let (label, kind) =
        if removes { (p.remove, Kind::Danger) } else { (t.hub.enter, Kind::Primary) };
    let warn = removes.then(|| quiet(p.remove_text).center());
    let fields = column![field(gate, p.pin, true)].push(wrong).spacing(8);
    let buttons = footer(back(t), action(label, kind, theme::MEDIUM).on_press_maybe(ready));
    let content = column![].push(who).push(warn).push(fields).push(buttons);
    container(card(content.spacing(20).align_x(Center))).max_width(380).into()
}

fn remove<'a>(t: &'a Texts, gate: &'a Gate, id: &str) -> Element<'a, Message> {
    let p = &t.profiles;
    let found = gate.all.iter().find(|it| it.profile.id == id);
    let name = found.map(|shown| name_of(t, shown)).unwrap_or_default();
    let sure = action(p.remove, Kind::Danger, theme::MEDIUM).on_press(send(GateMessage::Remove));
    let ask = text((p.remove_ask)(&name)).size(18).font(fonts::BOLD);
    let content = column![ask, quiet(p.remove_text), footer(back(t), sure)].spacing(18);
    container(card(content)).max_width(440).into()
}

/// Tiraram este computador da conta. Dá para usar outro perfil, ou vincular de novo.
fn unlinked(t: &Texts) -> Element<'_, Message> {
    let p = &t.profiles;
    let import = action(p.import, Kind::Primary, theme::LARGE);
    let buttons = footer(
        action(t.settings.back, Kind::Secondary, theme::MEDIUM).on_press(send(GateMessage::Back)),
        import.on_press(send(GateMessage::Import)),
    );
    let content = column![title(p.unlinked), quiet(p.unlinked_text), buttons].spacing(18);
    container(card(content)).max_width(440).into()
}

/// Por que a tela voltou à escolha.
fn elsewhere(t: &Texts) -> Element<'_, Message> {
    let p = &t.profiles;
    let back = action(t.actions.dismiss, Kind::Primary, theme::MEDIUM);
    let back = container(back.on_press(send(GateMessage::Back))).align_right(Fill);
    let content = column![title(p.elsewhere), quiet(p.elsewhere_text), back].spacing(18);
    container(card(content)).max_width(440).into()
}

fn import<'a>(t: &'a Texts, gate: &'a Gate) -> Element<'a, Message> {
    let wrong =
        gate.is_wrong.then(|| caption(t.settings.carry_wrong).style(theme::tinted(|c| c.danger)));
    let ready = (!gate.typed.trim().is_empty()).then(|| send(GateMessage::Enter));
    let open = action(t.profiles.import, Kind::Primary, theme::LARGE).on_press_maybe(ready);
    let fields = column![field(gate, t.settings.carry_code, false)].push(wrong).spacing(8);
    let content = column![title(t.settings.carry_in), fields, footer(back(t), open)].spacing(18);
    container(card(content)).max_width(440).into()
}
