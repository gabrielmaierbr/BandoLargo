//! Antes de entrar: conferir o som e, se a pessoa quiser, já chegar com a câmera ligada.

use bandolargo_i18n::Texts;
use bandolargo_storage::{Audio, Video};
use bandolargo_window::Firewall;
use iced::widget::{checkbox, column, container, progress_bar, responsive, row};
use iced::{Center, Element, Fill, Padding, Shrink, Theme};

use super::button::Button;
use super::camera::{self, CameraMessage, CameraPage};
use super::frame::bar;
use super::icons::{self, Icon};
use super::motion::enter;
use super::reach::toggle;
use super::theme::{self, Kind};
use super::widgets::{
    action, alert, caption, card, field, input, option, scroll, select, title, volume, with_icon,
};
use crate::app::{DeviceChoice, Message};
use crate::camera::MyCamera;

const TWO_COLUMNS: f32 = 700.0;
/// Com a janela grande, os cartões também crescem.
const WIDE: f32 = 1440.0;
const WIDEST: f32 = 1200.0;
/// Altura do cartão do som, e do da câmera ao lado dele.
const CARDS: f32 = 480.0;

#[derive(Debug, Clone, Copy)]
pub struct Lobby<'a> {
    pub t: &'a Texts,
    pub nickname: &'a str,
    pub creating: bool,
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
    /// A câmera, e se a pessoa vai entrar com ela.
    pub video: &'a Video,
    pub cameras: &'a CameraPage,
    pub camera_on: bool,
    pub preview: Option<&'a MyCamera>,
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
            let widest = if size.width > WIDE { WIDEST } else { 880.0 };
            let devices: Element<'_, Message> = if size.width < TWO_COLUMNS {
                column![self.audio(), self.camera().height(CARDS)].spacing(16).into()
            } else {
                // O som dá a altura, e a imagem ocupa o que sobra ao lado dele.
                row![self.audio(), self.camera().height(Fill)].spacing(16).height(Shrink).into()
            };
            let last = self.last();
            let content = if size.width >= TWO_COLUMNS && size.height >= self.height() {
                let all = column![devices, last].spacing(16).max_width(widest);
                container(all).padding(24).center(Fill)
            } else {
                // Sem altura para tudo, só o de cima rola: o botão de entrar fica à vista.
                let all = column![scroll(devices), last].spacing(12).max_width(widest);
                container(all).padding(Padding::from([12, 24]).top(0)).center_x(Fill)
            };
            content.into()
        });
        column![bar(top), enter(2_u64, body)].into()
    }

    /// Quanto tudo ocupa, sem rolar.
    fn height(self) -> f32 {
        let missing = if self.has_microphone { 0.0 } else { 72.0 };
        let last = if self.creating {
            160.0
        } else if self.owns {
            112.0
        } else {
            80.0
        };
        CARDS + missing + last + 16.0 + 48.0
    }

    fn audio(self) -> Element<'a, Message> {
        let muted = option(self.t.lobby.join_muted, "", self.muted, Message::JoinMuted);
        let all = column![microphone(self, true, false), muted, listening(self, false)];
        card(all.spacing(16)).width(Fill).into()
    }

    /// Entrar já com a câmera, depois de conferir a imagem.
    fn camera(self) -> iced::widget::Container<'a, Message, Theme> {
        let t = &self.t.lobby;
        let has_none = self.cameras.cameras.as_ref().is_some_and(Vec::is_empty);
        let picture = if self.camera_on || has_none {
            let preview = self.preview.map(|camera| camera.screen.clone());
            let trouble = self.preview.and_then(MyCamera::trouble);
            camera::picture(self.t, self.cameras, preview, trouble.as_ref())
        } else {
            let words = column![
                icons::icon(Icon::CameraOff, 28.0, |c| c.secondary),
                caption(t.camera_off),
            ];
            container(words.spacing(10).align_x(Center)).center(Fill).style(theme::inset).into()
        };
        let switch = (!has_none).then(|| {
            option(t.join_camera, "", self.camera_on, |_| Message::Camera(CameraMessage::Toggle))
        });
        let content = column![container(picture).height(Fill)]
            .push(switch)
            .push(camera::device(self.t, self.cameras, self.video))
            .extend(camera::measures(self.t, self.video));
        card(content.spacing(16)).width(Fill)
    }

    /// O que vale para a sala, e entrar.
    fn last(self) -> Element<'a, Message> {
        let t = &self.t.lobby;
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
        let name = self.creating.then(|| {
            let usual = (self.t.room.name)(self.nickname);
            let name = input(&usual, self.room_name, Message::RoomName).on_submit(Message::Enter);
            field(self.t.room.room_name, name).width(Fill)
        });
        let keep = self.creating.then(|| check(t.keep, self.keep, Message::KeepRoom));
        let guests = (self.owns && (self.keep || !self.creating))
            .then(|| check(t.guests, self.guests, Message::GuestsReopen));
        let room = self.owns.then(|| {
            let checks = column![].push(keep).push(guests).spacing(10).width(Fill);
            row![].push(name).push(checks).spacing(32).align_y(Center)
        });
        let cancel = action(self.t.actions.cancel, Kind::Secondary, theme::MEDIUM);
        let enter = action(t.enter, Kind::Primary, theme::LARGE).on_press(Message::Enter);
        let note = container(caption(t.kept_note).center()).center_x(Fill);
        let buttons = row![cancel.on_press(Message::Back), note, enter];
        let content = column![].push(room).push(buttons.spacing(16).align_y(Center));
        card(content.spacing(16)).width(Fill).into()
    }
}
