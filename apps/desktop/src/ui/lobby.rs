//! Antes de entrar: conferir microfone, saída e apelido.

use bandolargo_i18n::Texts;
use bandolargo_storage::Audio;
use bandolargo_window::Firewall;
use iced::widget::{checkbox, column, container, progress_bar, responsive, row, space, text};
use iced::{Center, Element, Fill, Shrink};

use super::button::Button;
use super::fonts;
use super::frame::bar;
use super::icons::Icon;
use super::motion::enter;
use super::reach::toggle;
use super::theme::{self, Kind, Voice};
use super::widgets::{
    action, alert, avatar, caption, card, field, footer, input, option, scroll, select, title,
    volume, with_icon,
};
use crate::app::{DeviceChoice, Message};
use crate::portraits::Portraits;

const TWO_COLUMNS: f32 = 700.0;
/// Com a janela grande, os cartões também crescem.
const WIDE: f32 = 1440.0;
const WIDEST: f32 = 1200.0;
/// Lado a lado, os dois cartões têm a mesma altura.
const HEIGHT: f32 = 556.0;

#[derive(Debug, Clone, Copy)]
pub struct Lobby<'a> {
    pub t: &'a Texts,
    pub nickname: &'a str,
    pub creating: bool,
    pub portraits: &'a Portraits,
    /// A sala é minha, nova ou guardada.
    pub owns: bool,
    /// Guardar a sala nova, e deixar os outros abrirem a que é minha.
    pub keep: bool,
    pub guests: bool,
    /// Nome escolhido para a sala nova. Vazio usa o de sempre.
    pub room_name: &'a str,
    /// Nome da sala guardada para a qual a pessoa volta.
    pub back_to: Option<&'a str>,
    pub inputs: &'a [DeviceChoice],
    pub outputs: &'a [DeviceChoice],
    pub input: Option<&'a str>,
    pub output: Option<&'a str>,
    /// De 0 a 1.
    pub level: f32,
    pub has_microphone: bool,
    pub muted: bool,
    /// Em porcentagem, como os outros volumes.
    pub mic_volume: u16,
    pub auto_gain: bool,
    pub even_voices: bool,
    pub cancel_echo: bool,
    pub reduce_noise: bool,
    pub output_volume: u16,
    /// O maior volume que os controles mostram.
    pub limit: u16,
    pub firewall: Firewall,
}

/// Voltar, sempre no topo à esquerda.
pub fn back(label: &str) -> Button<'_, Message> {
    with_icon(Icon::Back, label, (12.0, 6.0), Kind::Quiet, (theme::SMALL, theme::CONTROL_SMALL))
}

fn chosen(list: &[DeviceChoice], id: Option<&str>) -> Option<DeviceChoice> {
    list.iter().find(|choice| choice.id.as_deref() == id).or(list.first()).cloned()
}

/// Microfone e medidor. Em Preferências, com `all`, vêm também os filtros.
pub fn microphone<'a>(lobby: Lobby<'a>, show_level: bool, all: bool) -> Element<'a, Message> {
    let t = &lobby.t.lobby;
    let level = show_level.then(|| {
        let bar = progress_bar(0.0..=1.0, lobby.level).girth(10).style(theme::meter);
        field(t.level, bar)
    });
    let missing = (show_level && !lobby.has_microphone)
        .then(|| alert(|c| c.warning, "", t.no_microphone, None));
    column![field(
        t.microphone,
        select(lobby.inputs.to_vec(), chosen(lobby.inputs, lobby.input), Message::Input),
    )]
    .push(missing)
    .push(volume(t.mic_volume, lobby.mic_volume, lobby.limit, Message::MicVolume))
    .push(option(t.auto_gain, "", lobby.auto_gain, Message::AutoGain))
    .push(all.then(|| option(t.noise, "", lobby.reduce_noise, Message::ReduceNoise)))
    .push(all.then(|| option(t.echo, "", lobby.cancel_echo, Message::CancelEcho)))
    .push(level)
    .spacing(16)
    .into()
}

/// Saída e o volume do que se ouve.
pub fn listening<'a>(lobby: Lobby<'a>, all: bool) -> Element<'a, Message> {
    let t = &lobby.t.lobby;
    column![
        field(
            t.output,
            select(lobby.outputs.to_vec(), chosen(lobby.outputs, lobby.output), Message::Output),
        ),
        volume(t.output_volume, lobby.output_volume, lobby.limit, Message::OutputVolume),
    ]
    .push(all.then(|| option(t.even, "", lobby.even_voices, Message::EvenVoices)))
    .push(option(t.boost, t.boost_hint, lobby.limit > Audio::USUAL_LIMIT, Message::Boost))
    .spacing(16)
    .into()
}

/// O que falta permitir no Windows, se faltar.
fn firewall(t: &Texts, state: Firewall) -> Option<Element<'_, Message>> {
    let t = &t.settings;
    match state {
        Firewall::Open => None,
        Firewall::Unasked => Some(alert(|c| c.info, "", t.firewall_ask, None)),
        Firewall::Blocked => {
            let open = super::widgets::small(t.firewall_open, Kind::Secondary, theme::MEDIUM);
            let open = open.on_press(Message::AllowFirewall);
            Some(alert(|c| c.warning, "", t.firewall_blocked, Some(open)))
        }
    }
}

impl<'a> Lobby<'a> {
    pub fn view(self) -> Element<'a, Message> {
        let t = &self.t.lobby;
        let subtitle = match self.back_to {
            Some(room) => (t.saved_room)(room),
            None if self.creating => t.new_room.to_owned(),
            None => t.their_room.to_owned(),
        };
        let top = row![
            back(self.t.settings.back).on_press(Message::Back),
            column![title(t.title), caption(subtitle)].spacing(2),
        ]
        .spacing(12)
        .align_y(Center);
        let body = responsive(move |size| {
            let audio = |height: iced::Length| {
                let both = column![microphone(self, true, false), listening(self, false)];
                card(both.spacing(16)).width(Fill).height(height)
            };
            // Em janela baixa sai a foto, para o botão de entrar ficar sempre à vista.
            let tall = size.height >= HEIGHT + 48.0;
            let widest = if size.width > WIDE { WIDEST } else { 880.0 };
            let choices: Element<'_, Message> = if size.width < TWO_COLUMNS {
                column![audio(Shrink), self.person(tall, false)].spacing(16).into()
            } else if tall {
                row![audio(HEIGHT.into()), self.person(true, true)].spacing(16).into()
            } else {
                row![audio(Shrink), self.person(false, false)].spacing(16).into()
            };
            let content = column![].push(firewall(self.t, self.firewall)).push(choices).spacing(16);
            scroll(container(content.max_width(widest)).padding(24).center_x(Fill))
        });
        column![bar(top), enter(2_u64, body)].into()
    }

    fn person(self, with_face: bool, side_by_side: bool) -> Element<'a, Message> {
        let t = &self.t.lobby;
        let ready = !self.nickname.trim().is_empty();
        let enter = ready.then_some(Message::Enter);
        let face = container(
            column![
                avatar(self.nickname, 0, 64.0, Voice::Quiet, self.portraits.of(None)),
                text(self.nickname).size(14).font(fonts::BOLD),
            ]
            .spacing(8)
            .align_x(Center),
        )
        .padding(16)
        .center_x(Fill)
        .style(theme::inset);
        let check = |label, on, message: fn(bool) -> Message| {
            let check = checkbox(on)
                .label(label)
                .on_toggle(message)
                .style(theme::check)
                .text_size(14)
                .spacing(10)
                .size(18);
            toggle(check, message(!on))
        };
        let muted = check(t.join_muted, self.muted, Message::JoinMuted);
        let keep = self.creating.then(|| check(t.keep, self.keep, Message::KeepRoom));
        let guests = (self.owns && (self.keep || !self.creating))
            .then(|| check(t.guests, self.guests, Message::GuestsReopen));
        let nickname = input(self.t.home.nickname_hint, self.nickname, Message::Nickname)
            .on_submit_maybe(enter.clone());
        let room = self.creating.then(|| {
            let usual = (self.t.room.name)(self.nickname);
            let name =
                input(&usual, self.room_name, Message::RoomName).on_submit_maybe(enter.clone());
            field(self.t.room.room_name, name)
        });
        let buttons = footer(
            action(self.t.actions.cancel, Kind::Secondary, theme::MEDIUM).on_press(Message::Back),
            action(t.enter, Kind::Primary, theme::LARGE).on_press_maybe(enter),
        );
        let content = column![]
            .push(with_face.then_some(face))
            .push(field(self.t.home.nickname, nickname))
            .push(room)
            .push(muted)
            .push(keep)
            .push(guests)
            .push(caption(t.kept_note))
            .spacing(12);
        let content = if side_by_side {
            content.push(space::vertical()).push(buttons)
        } else {
            content.push(buttons)
        };
        card(content).width(Fill).height(if side_by_side { HEIGHT.into() } else { Shrink }).into()
    }
}
