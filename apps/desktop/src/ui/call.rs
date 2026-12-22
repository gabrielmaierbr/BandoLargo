//! Chamada: quem está na sala, o convite e a barra de controles.

use bandolargo_i18n::Texts;
use bandolargo_network::{PeerId, Person, Phase, Snapshot};
use bandolargo_session::MuteState;
use iced::widget::{
    column, container, mouse_area, opaque, responsive, row, space, stack, text, tooltip,
};
use iced::{Bottom, Center, Element, Fill, Padding, Shrink, Size};

use super::icons::{self, Icon};
use super::theme::{self, Kind, Pick};
use super::widgets::{
    Button, action, alert, avatar, caption, card, footer, header, scroll, small, title, with_icon,
};
use super::{fonts, widgets};
use crate::app::Message;

/// Abaixo desta largura os botões da barra estreitam, sem perder o texto.
const NARROW: f32 = 960.0;
const LOW: f32 = 560.0;
const ROOM_FOR_INVITE: f32 = 420.0;
const GAP: f32 = 12.0;

#[derive(Clone, Copy)]
pub struct CallView<'a> {
    pub t: &'a Texts,
    pub dark: bool,
    pub nickname: &'a str,
    pub snapshot: &'a Snapshot,
    pub mute: MuteState,
    pub speaking: &'a [PeerId],
    pub am_speaking: bool,
    pub has_microphone: bool,
    pub has_output: bool,
    pub copied: bool,
    pub asking_to_end: bool,
}

impl<'a> CallView<'a> {
    pub fn view(self) -> Element<'a, Message> {
        if self.snapshot.phase == Phase::Entering {
            return self.entering();
        }
        let screen = responsive(move |size| {
            let stage: Element<'_, Message> =
                if self.snapshot.people.is_empty() { self.empty(size) } else { self.people() };
            column![self.top(), self.notices(), container(stage).height(Fill), self.dock(size)]
                .into()
        });
        if self.asking_to_end { stack![screen, self.confirm()].into() } else { screen.into() }
    }

    fn entering(self) -> Element<'a, Message> {
        let wait = column![
            icons::symbol(self.dark, 72.0),
            title(self.t.room.entering),
            action(self.t.actions.cancel, Kind::Secondary, theme::MEDIUM).on_press(Message::Leave),
        ]
        .spacing(16)
        .align_x(Center);
        container(wait).center(Fill).into()
    }

    fn top(self) -> Element<'a, Message> {
        let t = &self.t.room;
        let people = self.snapshot.people.len() + 1;
        let status =
            if people == 1 { t.only_you.to_owned() } else { (t.people)(&people.to_string()) };
        let copy = with_icon(
            if self.copied { Icon::Check } else { Icon::Link },
            if self.copied { t.copied } else { t.invite },
            (12.0, 6.0),
            Kind::Secondary,
            (theme::SMALL, theme::CONTROL_SMALL),
        );
        let bar = row![
            icons::symbol(self.dark, 32.0),
            column![text(&self.snapshot.room).size(14).font(fonts::BOLD), caption(status)],
            space::horizontal(),
            copy.on_press(Message::CopyInvite),
        ]
        .spacing(10)
        .align_y(Center);
        header(bar)
    }

    fn notices(self) -> Element<'a, Message> {
        let t = &self.t.room;
        let other = || {
            Some(small(t.choose_other, Kind::Secondary, theme::MEDIUM).on_press(Message::OpenVoice))
        };
        let mut notices = column![].spacing(8);
        if !self.has_microphone {
            notices = notices.push(alert(|c| c.danger, t.missing_title, t.missing_text, other()));
        }
        if !self.has_output {
            notices = notices.push(alert(|c| c.danger, t.silent_title, t.silent_text, other()));
        }
        let padding = if self.has_microphone && self.has_output {
            Padding::ZERO
        } else {
            Padding::from([8, 16])
        };
        container(notices).padding(padding).into()
    }

    /// Logo depois de criar, até alguém entrar.
    fn empty(self, size: Size) -> Element<'a, Message> {
        let t = &self.t.room;
        let invite = self.snapshot.invite.as_ref();
        let code = invite.map(ToString::to_string).unwrap_or_default();
        let local = invite.is_some_and(bandolargo_network::Invite::is_local);
        let content = move || {
            let mut content = column![].spacing(14).align_x(Center);
            if size.height > LOW {
                content = content.push(icons::symbol(self.dark, 72.0));
            }
            let content = content
                .push(
                    column![title(t.empty_title), widgets::quiet(t.empty_text)]
                        .spacing(4)
                        .align_x(Center),
                )
                .push(
                    container(text(code.clone()).size(16).font(fonts::SEMIBOLD))
                        .padding(12)
                        .center_x(Fill)
                        .style(theme::inset),
                )
                .push(footer(
                    action(t.renew, Kind::Secondary, theme::LARGE).on_press(Message::RenewInvite),
                    action(
                        if self.copied { t.copied } else { t.copy },
                        Kind::Primary,
                        theme::LARGE,
                    )
                    .on_press(Message::CopyInvite),
                ))
                .push(
                    column![]
                        .push(local.then(|| caption(t.local_only)))
                        .push(caption(t.firewall))
                        .spacing(2)
                        .align_x(Center),
                );
            card(content).padding(24).max_width(560)
        };
        // Com espaço, no meio do palco. Sem ele, rola.
        responsive(move |stage| {
            if stage.height > ROOM_FOR_INVITE {
                container(content()).padding(16).center(Fill).into()
            } else {
                scroll(container(content()).padding(16).center_x(Fill).center_y(Shrink))
            }
        })
        .into()
    }

    fn people(self) -> Element<'a, Message> {
        responsive(move |size| {
            let count = self.snapshot.people.len() + 1;
            let tile = tile_size(count, size);
            let mut tiles = vec![self.me(tile)];
            for (index, person) in self.snapshot.people.iter().enumerate() {
                tiles.push(self.person(index + 1, person, tile));
            }
            let grid = row(tiles).spacing(GAP).wrap().vertical_spacing(GAP).align_x(Center);
            container(grid).padding(16).center(Fill).into()
        })
        .into()
    }

    fn me(self, size: Size) -> Element<'a, Message> {
        let host = self.snapshot.is_host.then_some(self.t.room.host);
        let status = (!self.mute.sends_voice(), self.mute.is_deafened());
        Tile {
            name: self.nickname,
            index: 0,
            speaking: self.am_speaking,
            badge: host,
            waiting: None,
            status,
            size,
        }
        .view()
    }

    fn person(self, index: usize, person: &'a Person, size: Size) -> Element<'a, Message> {
        Tile {
            name: &person.name,
            index,
            speaking: person.connected && self.speaking.contains(&person.id),
            badge: person.is_host.then_some(self.t.room.host),
            waiting: (!person.connected).then_some(self.t.room.connecting),
            status: (person.mic_muted, person.deafened),
            size,
        }
        .view()
    }

    fn dock(self, size: Size) -> Element<'a, Message> {
        let t = &self.t.room;
        let width = if size.width < NARROW { theme::MEDIA_NARROW } else { theme::MEDIA };
        let media = |icon, label, kind| {
            with_icon(icon, label, (13.0, 8.0), kind, (width, theme::CONTROL_LARGE))
        };
        let deafened = self.mute.is_deafened();
        let mic = if deafened {
            locked(media(Icon::MicOff, t.mic_locked, Kind::Locked), t.locked_hint)
        } else if !self.has_microphone {
            media(Icon::MicOff, t.mic_missing, Kind::Muted).on_press(Message::OpenVoice).into()
        } else if self.mute.sends_voice() {
            media(Icon::Mic, t.mic, Kind::Secondary).on_press(Message::ToggleMic).into()
        } else {
            media(Icon::MicOff, t.mic_muted, Kind::Muted).on_press(Message::ToggleMic).into()
        };
        let all = if deafened {
            media(Icon::HeadphonesOff, t.all_muted, Kind::Muted)
        } else {
            media(Icon::Headphones, t.all, Kind::Secondary)
        };
        let leave = action(t.leave, Kind::Secondary, theme::SMALL).height(theme::CONTROL_LARGE);
        let controls = row![
            mic,
            all.on_press(Message::ToggleDeafen),
            media(Icon::Gear, t.settings, Kind::Secondary).on_press(Message::OpenSettings),
            space::horizontal().width(8),
            leave.on_press(Message::Leave),
        ]
        .spacing(8)
        .align_y(Center);
        let controls = container(controls).padding([8, 12]).style(theme::panel);
        let padding = if size.height < LOW { 6 } else { 12 };
        container(controls).padding(padding).center_x(Fill).style(theme::plain(|c| c.subtle)).into()
    }

    /// Só o anfitrião com gente na sala passa por aqui.
    fn confirm(self) -> Element<'a, Message> {
        let t = &self.t.room;
        let heading =
            row![icons::icon(Icon::Warning, 24.0, |c| c.danger), title(t.end_title)].spacing(10);
        let content = column![
            heading.align_y(Center),
            widgets::quiet(t.end_text),
            footer(
                action(self.t.actions.cancel, Kind::Secondary, theme::MEDIUM)
                    .on_press(Message::KeepRoom),
                action(t.end, Kind::Danger, theme::LARGE).on_press(Message::EndRoom),
            ),
        ]
        .spacing(16);
        let dialog = opaque(card(content).max_width(480));
        opaque(
            mouse_area(container(dialog).center(Fill).padding(16).style(theme::veil))
                .on_press(Message::KeepRoom),
        )
    }
}

/// Botão apagado que explica por quê.
fn locked<'a>(button: Button<'a, Message>, why: &'a str) -> Element<'a, Message> {
    let hint = container(text(why).size(12)).padding(8).max_width(260).style(theme::panel);
    tooltip(button, hint, tooltip::Position::Top).gap(8).into()
}

struct Tile<'a> {
    name: &'a str,
    index: usize,
    speaking: bool,
    badge: Option<&'a str>,
    waiting: Option<&'a str>,
    /// Microfone mudo e áudio total desligado.
    status: (bool, bool),
    size: Size,
}

impl<'a> Tile<'a> {
    fn view(self) -> Element<'a, Message> {
        let small = self.size.height < 150.0;
        let tiny = self.size.height < 90.0;
        let label = |text: &'a str, color: Pick| {
            container(widgets::caption(text).style(theme::tinted(color)))
                .padding([4, 8])
                .style(theme::badge(color))
        };
        let status = |icon, color: Pick| {
            container(icons::icon(icon, 14.0, color)).padding(5).style(theme::badge(color))
        };
        let (muted, deafened) = self.status;
        let top = row![]
            .push((!tiny).then(|| self.badge.map(|badge| label(badge, |c| c.secondary))).flatten())
            .push(space::horizontal())
            .push((!small).then(|| self.waiting.map(|text| label(text, |c| c.warning))).flatten())
            .push((small && self.waiting.is_some()).then(|| status(Icon::Pulse, |c| c.warning)));
        let bottom = row![
            text(self.name)
                .size(if tiny { 12 } else { 14 })
                .font(fonts::BOLD)
                .wrapping(text::Wrapping::None),
            space::horizontal(),
        ]
        .push(deafened.then(|| status(Icon::HeadphonesOff, |c| c.warning)))
        .push((muted && !deafened).then(|| status(Icon::MicOff, |c| c.danger)))
        .spacing(6)
        .align_y(Bottom);
        let face = avatar(
            self.name,
            self.index,
            if tiny {
                30.0
            } else if small {
                40.0
            } else {
                68.0
            },
            self.speaking,
        );
        let content = stack![
            container(face).center(Fill),
            column![top, space::vertical(), bottom].width(Fill).height(Fill),
        ];
        container(content)
            .padding(if small { 8 } else { 12 })
            .width(self.size.width)
            .height(self.size.height)
            .clip(true)
            .style(theme::tile(self.speaking))
            .into()
    }
}

/// Maior cartão que deixa todos à vista, sem passar do tamanho confortável.
#[allow(clippy::cast_precision_loss)]
fn tile_size(count: usize, area: Size) -> Size {
    const LARGEST: f32 = 320.0;
    const SMALLEST: f32 = 100.0;
    const SHAPE: f32 = 0.65;
    let (width, height) = (area.width - 32.0, area.height - 32.0);
    let fit = |columns: usize| {
        let rows = count.div_ceil(columns);
        let by_width = (width - GAP * (columns - 1) as f32) / columns as f32;
        let by_height = (height - GAP * (rows - 1) as f32) / rows as f32 / SHAPE;
        by_width.min(by_height)
    };
    let best = (1..=count).map(fit).fold(0.0, f32::max).clamp(SMALLEST, LARGEST).floor();
    Size::new(best, (best * SHAPE).floor())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyone_fits_on_the_stage() {
        // Palcos da menor à maior janela.
        for area in [
            Size::new(824.0, 200.0),
            Size::new(840.0, 290.0),
            Size::new(1092.0, 390.0),
            Size::new(1280.0, 620.0),
        ] {
            for count in 1..=10_usize {
                let tile = tile_size(count, area);
                let columns = ((area.width - 32.0 + GAP) / (tile.width + GAP)).floor();
                #[allow(clippy::cast_precision_loss)]
                let rows = (count as f32 / columns).ceil();
                let height = rows * tile.height + (rows - 1.0) * GAP;
                assert!(height <= area.height - 32.0, "{count} em {area:?}: {tile:?}");
            }
        }
    }
}
