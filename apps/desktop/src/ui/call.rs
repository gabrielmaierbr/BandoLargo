//! Chamada: quem está na sala, o convite, os avisos e a barra de controles.

use std::collections::HashSet;

use bandolargo_i18n::Texts;
use bandolargo_network::{
    Action, Arrival, Blocked, Feed, Path, PeerId, Person, Phase, Reach, Snapshot, clean_name, code,
};
use bandolargo_session::MuteState;
use bandolargo_storage::{Audio, KnownPerson, Shortcuts, Video};
use iced::widget::{
    column, container, mouse_area, opaque, responsive, row, space, stack, text, tooltip,
};
use iced::{Bottom, Center, Element, Fill, Padding, Shrink, Size};

use super::button::{Button, button, mark};
use super::camera::{CameraMessage, CameraPage, CameraView};
use super::chat::ChatView;
use super::float::FloatMessage;
use super::frame;
use super::icons::{self, Icon};
use super::motion::enter;
use super::reach::{behind, toggle};
use super::share::ShareMessage;
use super::stage::{self, Face, Owner, Stage, StageMessage, face_of};
use super::theme::{self, Kind, Pick};
use super::widgets::{
    action, alert, avatar, caption, card, footer, scroll, small, title, with_icon,
};
use super::{fonts, widgets};
use crate::app::{Message, Question};
use crate::camera::MyCamera;
use crate::chat::Chat;
use crate::people::volume_of;
use crate::ping::Pings;
use crate::shortcuts::{Action as Shortcut, name};

/// Abaixo desta largura o painel do lado passa por cima do palco.
const NARROW: f32 = 960.0;
/// Abaixo desta, a barra de controles estreita, e os dois últimos ficam só com o ícone.
const WIDE_DOCK: f32 = 1072.0;
const LOW: f32 = 560.0;
const ROOM_FOR_INVITE: f32 = 420.0;
const GAP: f32 = 12.0;
/// Botão do menu ao lado de Sair.
const CHEVRON: f32 = 36.0;
/// Painel de pessoas ou do chat.
const PANEL: f32 = 300.0;

/// O que está aberto ao lado do palco.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    People,
    Chat,
}

#[derive(Clone, Copy)]
pub struct CallView<'a> {
    pub t: &'a Texts,
    pub dark: bool,
    pub nickname: &'a str,
    pub snapshot: &'a Snapshot,
    /// A janela flutuante está aberta.
    pub floating: bool,
    /// Pessoas de outras chamadas.
    pub known: &'a [KnownPerson],
    /// Quem usa o nome de outra pessoa conhecida.
    pub doubted: &'a HashSet<PeerId>,
    pub pings: &'a Pings,
    /// O meu código.
    pub code: Option<&'a str>,
    /// Criei esta sala.
    pub is_owner: bool,
    /// O nome que o anfitrião está escrevendo.
    pub room_name: &'a str,
    pub mute: MuteState,
    pub shortcuts: &'a Shortcuts,
    pub speaking: &'a [PeerId],
    pub am_speaking: bool,
    pub has_microphone: bool,
    pub has_output: bool,
    pub copied: bool,
    pub question: Option<Question>,
    pub leave_menu: bool,
    pub side: Option<Side>,
    pub chat: &'a Chat,
    pub news: Option<&'a str>,
    /// Um arquivo está sendo arrastado sobre a janela.
    pub dropping: bool,
    pub audio: &'a Audio,
    /// De quem o volume está aberto no cartão.
    pub volume_of: Option<PeerId>,
    /// Telas à vista. Com alguma, o palco muda sozinho.
    pub tiles: &'a [stage::Tile],
    pub focus: Option<Owner>,
    pub faces: &'a [Face],
    /// A minha câmera está no ar.
    pub camera_on: bool,
    /// Escolhendo a câmera.
    pub camera: Option<&'a CameraPage>,
    pub video: &'a Video,
    /// A prévia dela, ou por que não abriu.
    pub camera_preview: Option<&'a MyCamera>,
    /// Minha tela está sendo compartilhada. Dentro, se o som dela está mudo, quando há som.
    pub sharing: Option<Option<bool>>,
    /// Só a tela em destaque. Dentro, se os controles aparecem.
    pub full_screen: Option<bool>,
}

impl<'a> CallView<'a> {
    pub fn view(self) -> Element<'a, Message> {
        if matches!(self.snapshot.phase, Phase::Entering | Phase::Waiting) {
            return self.entering();
        }
        let screens = self.stage();
        if let Some(controls) = self.full_screen
            && let Some(view) = screens.full_screen(controls)
        {
            return view;
        }
        let screen = responsive(move |size| {
            let stage: Element<'_, Message> = if self.snapshot.people.is_empty() {
                self.empty(size)
            } else if self.tiles.is_empty() {
                self.people()
            } else {
                screens.view()
            };
            // Voz, mosaico e destaque entram com suavidade.
            let mode = match (self.snapshot.people.is_empty(), self.tiles.is_empty()) {
                (true, _) => 20_u64,
                (_, true) => 21,
                _ if self.focus.is_some() => 22,
                _ => 23,
            };
            let middle = stack![container(enter(mode, stage)).height(Fill)]
                .push(self.chat.preview().map(preview));
            // Sem espaço ao lado, o painel passa por cima do palco.
            let middle: Element<'_, Message> = match (self.side, size.width < NARROW) {
                (None, _) => middle.into(),
                (Some(side), false) => row![middle, self.panel(side)].height(Fill).into(),
                (Some(side), true) => {
                    stack![middle, container(opaque(self.panel(side))).align_right(Fill)].into()
                }
            };
            let page = column![self.top(), self.notices(), middle, self.dock(size)];
            if self.leave_menu { stack![page, self.menu(size)].into() } else { page.into() }
        });
        // A mesma árvore com e sem pergunta: ao fechar, o foco e a rolagem estão onde estavam.
        let is_asking = self.question.is_some() || self.camera.is_some();
        let screen = stack![behind(is_asking, screen)];
        if self.dropping {
            let words = row![
                icons::icon(Icon::Clip, 24.0, |c| c.text),
                text(self.t.files.drop).size(18).font(fonts::BOLD)
            ];
            let note = card(words.spacing(12).align_y(Center));
            return screen.push(container(note).center(Fill).style(theme::veil)).into();
        }
        if let Some(question) = self.question {
            return screen.push(self.confirm(question)).into();
        }
        let Some(page) = self.camera else { return screen.into() };
        let choosing = CameraView {
            t: self.t,
            page,
            video: self.video,
            preview: self.camera_preview.map(|camera| camera.screen.clone()),
            trouble: self.camera_preview.and_then(MyCamera::trouble),
        };
        screen.push(choosing.view()).into()
    }

    const fn stage(self) -> Stage<'a> {
        Stage {
            t: self.t,
            nickname: self.nickname,
            snapshot: self.snapshot,
            speaking: self.speaking,
            am_speaking: self.am_speaking,
            tiles: self.tiles,
            focus: self.focus,
            faces: self.faces,
        }
    }

    /// Compartilhar, e o som da tela ao lado enquanto ele estiver sendo enviado.
    fn share(self, width: f32) -> Element<'a, Message> {
        let t = &self.t.share;
        let width = width.max(theme::SHARE_NARROW);
        let (label, kind) = if self.sharing.is_some() {
            (t.sharing, Kind::Selected)
        } else {
            (t.button, Kind::Media)
        };
        let share =
            with_icon(Icon::Screen, label, (13.0, 8.0), kind, (width, theme::CONTROL_LARGE))
                .on_press(Message::Share(ShareMessage::Open));
        let sound = self.sharing.flatten().map(|muted| {
            let (icon, kind, why) = if muted {
                (Icon::SoundOff, Kind::Muted, t.unmute_sound)
            } else {
                (Icon::Sound, Kind::Selected, t.mute_sound)
            };
            let face = iced::widget::center(mark(icon, 17.0));
            let button = button(face)
                .kind(kind)
                .padding(0)
                .width(theme::CONTROL_LARGE)
                .height(theme::CONTROL_LARGE)
                .on_press(Message::Share(ShareMessage::ToggleSound));
            hinted(button, why)
        });
        row![share].push(sound).spacing(4).into()
    }

    fn entering(self) -> Element<'a, Message> {
        let wait = column![
            icons::symbol(self.dark, 72.0),
            title(if self.snapshot.phase == Phase::Waiting {
                self.t.room.waiting
            } else {
                self.t.room.entering
            }),
            action(self.t.actions.cancel, Kind::Secondary, theme::MEDIUM).on_press(Message::Leave),
        ]
        .spacing(16)
        .align_x(Center);
        column![frame::bar(space()), enter(24_u64, container(wait).center(Fill))].into()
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
        let side = |icon, label: String, side| {
            let kind = if self.side == Some(side) { Kind::Selected } else { Kind::Secondary };
            with_icon(icon, label, (12.0, 6.0), kind, (theme::SMALL, theme::CONTROL_SMALL))
                .on_press(Message::ToggleSide(side))
        };
        let chat = match self.chat.unread {
            0 => self.t.chat.button.to_owned(),
            unread @ 1..=9 => format!("{} ({unread})", self.t.chat.button),
            _ => format!("{} (9+)", self.t.chat.button),
        };
        let float = button(iced::widget::center(mark(Icon::Float, 15.0)))
            .kind(if self.floating { Kind::Selected } else { Kind::Secondary })
            .padding(0)
            .width(theme::CONTROL_SMALL)
            .height(theme::CONTROL_SMALL)
            .on_press(Message::Float(FloatMessage::Toggle));
        let bar = row![
            icons::symbol(self.dark, 32.0),
            column![text(&self.snapshot.room).size(14).font(fonts::BOLD), caption(status)],
            space::horizontal(),
            hinted(float, t.float),
            side(Icon::Chat, chat, Side::Chat),
            side(Icon::People, t.people_button.to_owned(), Side::People),
            copy.on_press(Message::CopyInvite),
        ]
        .spacing(10)
        .align_y(Center);
        frame::bar(bar)
    }

    fn notices(self) -> Element<'a, Message> {
        let t = &self.t.room;
        let other = || {
            Some(small(t.choose_other, Kind::Secondary, theme::MEDIUM).on_press(Message::OpenVoice))
        };
        let mut notices: Vec<Element<'_, Message>> = Vec::new();
        if self.snapshot.phase == Phase::Reconnecting {
            notices.push(alert(|c| c.warning, t.reconnecting_title, t.reconnecting_text, None));
        }
        if !self.has_microphone {
            notices.push(alert(|c| c.danger, t.missing_title, t.missing_text, other()));
        }
        if !self.has_output {
            notices.push(alert(|c| c.danger, t.silent_title, t.silent_text, other()));
        }
        if let Some(news) = self.news {
            let ok = small(self.t.actions.dismiss, Kind::Secondary, theme::SMALL);
            notices.push(alert(|c| c.info, "", news, Some(ok.on_press(Message::DismissNotice))));
        }
        // Um pedido por vez, para os avisos não tomarem o palco.
        if let Some(arrival) = self.snapshot.arrivals.first() {
            notices.push(self.arrival(arrival));
        }
        let padding = if notices.is_empty() { Padding::ZERO } else { Padding::from([8, 16]) };
        container(column(notices).spacing(8)).padding(padding).into()
    }

    fn arrival(self, arrival: &'a Arrival) -> Element<'a, Message> {
        let t = &self.t.room;
        let answer = |label, kind, yes| {
            small(label, kind, theme::SMALL).on_press(Message::Decide(arrival.id, yes))
        };
        let words = text((t.wants_in)(&arrival.name)).size(14).font(fonts::BOLD).width(Fill);
        let content = row![
            icons::icon(Icon::Enter, 18.0, |c| c.info),
            words,
            answer(t.refuse, Kind::Secondary, false),
            answer(t.accept, Kind::Primary, true),
        ]
        .spacing(8)
        .align_y(Center);
        container(content).padding([8, 14]).width(Fill).style(theme::alert(|c| c.info)).into()
    }

    /// Até onde o convite alcança.
    fn reach(self) -> (&'a str, Pick) {
        let t = &self.t.room;
        match self.snapshot.reach {
            Reach::LocalOnly => (t.local_only, |c| c.secondary),
            Reach::Checking if self.snapshot.invite.is_none() => {
                (t.reach_connecting, |c| c.secondary)
            }
            Reach::Checking => (t.reach_checking, |c| c.secondary),
            Reach::Meeting => (t.reach_meeting, |c| c.success),
            Reach::MeetingDown => (t.reach_meeting_down, |c| c.warning),
            Reach::MeetingLost => (t.reach_meeting_lost, |c| c.warning),
            Reach::Open(_) => (t.reach_open, |c| c.success),
            Reach::Blocked(Blocked::NoRouter) => (t.reach_no_router, |c| c.warning),
            Reach::Blocked(Blocked::Refused) => (t.reach_refused, |c| c.warning),
            Reach::Blocked(Blocked::SharedAddress) => (t.reach_shared, |c| c.warning),
        }
    }

    /// Logo depois de criar, até alguém entrar.
    fn empty(self, size: Size) -> Element<'a, Message> {
        let t = &self.t.room;
        let invite = self.snapshot.invite.as_ref();
        let code = invite.map_or_else(|| "…".to_owned(), ToString::to_string);
        // Com vários endereços o convite é longo.
        let size_of_code = if code.len() > 48 { 13 } else { 16 };
        let (reach, color) = self.reach();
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
                    container(
                        text(code.clone())
                            .size(size_of_code)
                            .font(fonts::SEMIBOLD)
                            .wrapping(text::Wrapping::Glyph),
                    )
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
                    .on_press_maybe(invite.is_some().then_some(Message::CopyInvite)),
                ))
                .push(
                    column![]
                        .push(caption(reach).style(theme::tinted(color)).center())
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
        let status = (self.mute.is_mic_muted(), self.mute.is_deafened());
        Tile {
            name: self.nickname,
            index: 0,
            speaking: self.am_speaking,
            badge: host,
            ping: None,
            waiting: None,
            status,
            size,
            volume: None,
            face: face_of(self.faces, None),
        }
        .view()
    }

    fn person(self, index: usize, person: &'a Person, size: Size) -> Element<'a, Message> {
        Tile {
            name: &person.name,
            index,
            speaking: person.connected && self.speaking.contains(&person.id),
            badge: person.is_host.then_some(self.t.room.host),
            ping: self.pings.of(person.id).map(|ping| (ping, self.t.room.ping_hint)),
            waiting: (!person.connected).then_some(if person.returning {
                self.t.room.returning
            } else {
                self.t.room.connecting
            }),
            status: (person.mic_muted, person.deafened),
            size,
            volume: Some(TileVolume {
                id: person.id,
                label: (self.t.room.person_volume)(&person.name),
                percent: volume_of(self.known, self.audio, person),
                limit: self.audio.limit(),
                open: self.volume_of == Some(person.id),
            }),
            face: face_of(self.faces, Some(person.id)),
        }
        .view()
    }

    fn dock(self, size: Size) -> Element<'a, Message> {
        let t = &self.t.room;
        let is_wide = size.width >= WIDE_DOCK;
        let width = if is_wide { theme::MEDIA } else { theme::MEDIA_NARROW };
        let media = |icon, label, kind| {
            with_icon(icon, label, (13.0, 8.0), kind, (width, theme::CONTROL_LARGE))
        };
        let deafened = self.mute.is_deafened();
        let mic = if deafened {
            hinted(media(Icon::MicOff, t.mic_locked, Kind::Locked), t.locked_hint)
        } else if !self.has_microphone {
            media(Icon::MicOff, t.mic_missing, Kind::Muted).on_press(Message::OpenVoice).into()
        } else if let Some(held) = self.mute.push_to_talk().filter(|_| !self.mute.is_mic_muted()) {
            let k = &self.t.keys;
            let (label, kind) =
                if held { (k.talking, Kind::Selected) } else { (k.waiting, Kind::Media) };
            let key = Shortcut::Talk.combo(self.shortcuts);
            let hint =
                key.map_or_else(|| k.missing.to_owned(), |key| (k.hold)(&name(&key, self.t)));
            hinted(media(Icon::Mic, label, kind).on_press(Message::ToggleMic), hint)
        } else if self.mute.sends_voice() {
            media(Icon::Mic, t.mic, Kind::Media).on_press(Message::ToggleMic).into()
        } else {
            media(Icon::MicOff, t.mic_muted, Kind::Muted).on_press(Message::ToggleMic).into()
        };
        let all = if deafened {
            media(Icon::HeadphonesOff, t.all_muted, Kind::Muted)
        } else {
            media(Icon::Headphones, t.all, Kind::Media)
        };
        // Sem espaço, estes dois ficam só com o ícone, e o nome aparece com o mouse em cima.
        let extra = |icon, label, kind, message| {
            if is_wide {
                return Element::from(media(icon, label, kind).on_press(message));
            }
            let face = iced::widget::center(mark(icon, 17.0));
            let small = button(face)
                .kind(kind)
                .padding(0)
                .width(theme::CONTROL_LARGE)
                .height(theme::CONTROL_LARGE)
                .on_press(message);
            hinted(small, label)
        };
        let (camera, kind) = if self.camera_on {
            (self.t.camera.button_on, Kind::Selected)
        } else {
            (self.t.camera.button, Kind::Media)
        };
        let leave = action(t.leave, Kind::Secondary, theme::SMALL).height(theme::CONTROL_LARGE);
        let controls = row![
            mic,
            all.on_press(Message::ToggleDeafen),
            extra(Icon::Camera, camera, kind, Message::Camera(CameraMessage::Toggle)),
            self.share(width),
            extra(Icon::Gear, t.settings, Kind::Media, Message::OpenSettings),
            space::horizontal().width(8),
            leave.on_press(Message::Leave),
        ]
        .push(self.can_end().then(|| {
            let more = mark(Icon::ChevronUp, 16.0);
            button(iced::widget::center(more))
                .kind(Kind::Media)
                .padding(0)
                .width(CHEVRON)
                .height(theme::CONTROL_LARGE)
                .on_press(Message::LeaveMenu)
        }))
        .spacing(8)
        .align_y(Center);
        let controls = container(controls).padding([8, 12]).style(theme::panel);
        let padding = if size.height < LOW { 6 } else { 12 };
        container(controls).padding(padding).center_x(Fill).style(theme::plain(|c| c.subtle)).into()
    }

    /// Sozinho, sair já encerra.
    fn can_end(self) -> bool {
        self.snapshot.role().can(Action::CloseRoom) && !self.snapshot.people.is_empty()
    }

    /// Fica logo acima de Sair.
    fn menu(self, size: Size) -> Element<'a, Message> {
        let end = action(self.t.room.end, Kind::Danger, theme::LARGE)
            .on_press(Message::Ask(Question::EndRoom));
        let menu = opaque(container(end).padding(8).style(theme::panel));
        let below = if size.height < LOW { 74.0 } else { 86.0 };
        let is_wide = size.width >= WIDE_DOCK;
        let media = if is_wide { theme::MEDIA } else { theme::MEDIA_NARROW };
        let extra = if is_wide { theme::MEDIA } else { theme::CONTROL_LARGE };
        // Mesma largura da barra, para alinhar pela direita dela.
        let sound = if self.sharing.flatten().is_some() { theme::CONTROL_LARGE + 4.0 } else { 0.0 };
        let width = 2.0 * media
            + 2.0 * extra
            + media.max(theme::SHARE_NARROW)
            + sound
            + 8.0
            + theme::SMALL
            + CHEVRON
            + 7.0 * 8.0
            + 24.0;
        let place = container(menu).align_right(width);
        let place = container(place)
            .center_x(Fill)
            .align_bottom(Fill)
            .padding(Padding::default().bottom(below));
        mouse_area(place).on_press(Message::LeaveMenu).into()
    }

    fn panel(self, side: Side) -> Element<'a, Message> {
        let content = match side {
            Side::People => self.list(),
            Side::Chat => ChatView { t: self.t, chat: self.chat, snapshot: self.snapshot }.view(),
        };
        container(content).width(PANEL).height(Fill).style(theme::plain(|c| c.subtle)).into()
    }

    /// Quem está na sala, como está a conexão e o que o anfitrião pode fazer.
    fn list(self) -> Element<'a, Message> {
        let t = &self.t.room;
        let role = self.snapshot.role();
        let approval = role.can(Action::ReviewArrivals).then(|| {
            widgets::option(t.approval, t.approval_hint, self.snapshot.approval, Message::Approval)
        });
        let renew = role
            .can(Action::RenewInvite)
            .then(|| small(t.renew, Kind::Secondary, theme::LARGE).on_press(Message::RenewInvite));
        let name = role.can(Action::RenameRoom).then(|| {
            let changed = clean_name(self.room_name);
            let changed = !changed.is_empty() && changed != self.snapshot.room;
            let save = changed.then_some(Message::RenameRoom);
            let name = widgets::input(&self.snapshot.room, self.room_name, Message::RoomName)
                .on_submit_maybe(save.clone());
            let save = action(t.save_name, Kind::Secondary, 84.0).on_press_maybe(save);
            widgets::field(t.room_name, row![name, save].spacing(8))
        });
        let claim = (self.is_owner && !self.snapshot.is_host).then(|| {
            let claim = small(t.claim, Kind::Secondary, theme::LARGE).on_press(Message::ClaimRoom);
            column![claim, caption(t.claim_hint)].spacing(6)
        });
        let code = self
            .code
            .map(|code| column![caption((t.my_code)(code)), caption(t.code_hint)].spacing(2));
        let below =
            |content: Element<'a, Message>| container(content).padding(Padding::default().top(12));
        let people = self.snapshot.people.iter().enumerate();
        let people = people.map(|(index, person)| self.entry(index + 1, person));
        let count = (self.snapshot.people.len() + 1).to_string();
        let content = column![title(t.people_button), caption((t.people)(&count))]
            .spacing(4)
            .push(space::vertical().height(8))
            .push(column(people).spacing(8))
            .push(name.map(|field| below(field.into())))
            .push(claim.map(|claim| below(claim.into())))
            .push(approval.map(below))
            .push(renew.map(|button| below(button.into())))
            .push(code.map(|code| below(code.into())));
        scroll(container(content).padding(16))
    }

    fn entry(self, index: usize, person: &'a Person) -> Element<'a, Message> {
        let t = &self.t.room;
        let state = match person.path {
            Some(path) if person.connected => {
                let path = match path {
                    Path::Local => t.path_local,
                    Path::Internet => t.path_internet,
                    Path::Relayed => t.path_relayed,
                };
                (t.quality)(
                    path,
                    &self
                        .pings
                        .of(person.id)
                        .map_or_else(|| "…".to_owned(), |ping| ping.to_string()),
                    &format!("{:.0}", person.loss()),
                )
            }
            _ if person.returning => t.returning.to_owned(),
            _ => t.connecting.to_owned(),
        };
        let is_owner = person.identity.is_some() && person.identity == self.snapshot.owner;
        let doubt = self
            .doubted
            .contains(&person.id)
            .then(|| caption(t.doubt_short).style(theme::tinted(|c| c.warning)));
        let code = person.identity.map(|key| caption((t.their_code)(&code(key))));
        let name = row![text(&person.name).size(14).font(fonts::BOLD)]
            .push(person.is_host.then(|| caption(t.host)))
            .push(is_owner.then(|| caption(t.owner)))
            .spacing(8)
            .align_y(Center);
        let speaking = person.connected && self.speaking.contains(&person.id);
        let who = row![
            avatar(&person.name, index, 36.0, speaking),
            column![name, caption(state)].push(code).push(doubt).spacing(2)
        ]
        .spacing(10)
        .align_y(Center);
        let role = self.snapshot.role();
        let screen = person.stream.screen.map(|_| {
            let label =
                if person.watched.screen { self.t.share.unwatch } else { self.t.share.watch };
            let watch = StageMessage::Watch(Feed::Screen, person.id, !person.watched.screen);
            small(label, Kind::Secondary, theme::MEDIUM).on_press(Message::Stage(watch))
        });
        let camera = person.stream.camera.map(|_| {
            let t = &self.t.camera;
            let label = if person.watched.camera { t.hide } else { t.show };
            let watch = StageMessage::Watch(Feed::Camera, person.id, !person.watched.camera);
            small(label, Kind::Secondary, theme::MEDIUM).on_press(Message::Stage(watch))
        });
        let actions = role.can(Action::RemovePerson).then(|| {
            let make_host = person.connected.then_some(Message::MakeHost(person.id));
            row![
                small(t.remove, Kind::Secondary, 96.0)
                    .on_press(Message::Ask(Question::Remove(person.id))),
                small(t.make_host, Kind::Secondary, 132.0).on_press_maybe(make_host),
            ]
            .spacing(8)
        });
        let volume = widgets::volume(
            (t.person_volume)(&person.name),
            volume_of(self.known, self.audio, person),
            self.audio.limit(),
            |percent| Message::PersonVolume(person.id, percent),
        );
        container(column![who, volume].push(screen).push(camera).push(actions).spacing(10))
            .padding(10)
            .width(Fill)
            .style(theme::panel)
            .into()
    }

    fn confirm(self, question: Question) -> Element<'a, Message> {
        let t = &self.t.room;
        let (heading, detail, yes) = match question {
            Question::EndRoom => (t.end_title.to_owned(), t.end_text, t.end),
            Question::Remove(id) => {
                let person = self.snapshot.people.iter().find(|person| person.id == id);
                let name = person.map_or("", |person| &person.name);
                ((t.remove_title)(name), t.remove_text, t.remove)
            }
        };
        let heading = row![
            icons::icon(Icon::Warning, 24.0, |c| c.danger),
            text(heading).size(18).font(fonts::BOLD)
        ];
        let content = column![
            heading.spacing(10).align_y(Center),
            widgets::quiet(detail),
            footer(
                action(self.t.actions.cancel, Kind::Secondary, theme::MEDIUM)
                    .on_press(Message::Never),
                action(yes, Kind::Danger, theme::LARGE).on_press(Message::Confirm),
            ),
        ]
        .spacing(16);
        let dialog = opaque(card(content).max_width(480));
        opaque(
            mouse_area(container(dialog).center(Fill).padding(16).style(theme::veil))
                .on_press(Message::Never),
        )
    }
}

/// Mensagem que acabou de chegar, no canto, sem empurrar nada. Clicar abre o chat.
fn preview<'a>((who, words): (&'a str, &'a str)) -> Element<'a, Message> {
    let who = row![
        icons::icon(Icon::Chat, 14.0, |c| c.info),
        text(who).size(12).font(fonts::BOLD).wrapping(text::Wrapping::None)
    ]
    .spacing(6)
    .align_y(Center);
    let words = text(words).size(13).wrapping(text::Wrapping::WordOrGlyph);
    let note = container(column![who, words].spacing(3)).padding([10, 12]).width(PANEL).clip(true);
    let note = mouse_area(note.style(theme::panel))
        .on_press(Message::ToggleSide(Side::Chat))
        .interaction(iced::mouse::Interaction::Pointer);
    container(opaque(note)).padding(16).align_right(Fill).align_bottom(Fill).into()
}

/// Botão com explicação ao passar o mouse.
pub fn hinted<'a>(
    button: Button<'a, Message>,
    why: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    let hint = container(text(why).size(12)).padding(8).max_width(260).style(theme::panel);
    tooltip(button, hint, tooltip::Position::Top).gap(8).into()
}

struct Tile<'a> {
    name: &'a str,
    index: usize,
    speaking: bool,
    badge: Option<&'a str>,
    /// Latência em milissegundos, e o que ela quer dizer.
    ping: Option<(u32, &'a str)>,
    waiting: Option<&'a str>,
    /// Microfone mudo e áudio total desligado.
    status: (bool, bool),
    size: Size,
    /// Dos outros. O meu fica em Opções.
    volume: Option<TileVolume>,
    /// Câmera ligada, no lugar das iniciais.
    face: Option<&'a Face>,
}

/// Até aqui, conversar é como estar ao lado. Daqui ao segundo, dá para notar. Acima, atrapalha.
const GOOD_PING: u32 = 80;
const BAD_PING: u32 = 180;

struct TileVolume {
    id: PeerId,
    label: String,
    percent: u16,
    limit: u16,
    open: bool,
}

impl<'a> Tile<'a> {
    fn view(self) -> Element<'a, Message> {
        let small = self.size.height < 150.0;
        let tiny = self.size.height < 90.0;
        // Os selos são quase transparentes. Sobre a imagem, precisam de um fundo.
        let has_face = self.face.is_some();
        let over = move |badge: iced::widget::Container<'a, Message, iced::Theme>| {
            let back =
                if has_face { theme::behind_badge } else { |_: &iced::Theme| Default::default() };
            container(badge).style(back)
        };
        let label = |text: &'a str, color: Pick| {
            let words = widgets::caption(text).style(theme::tinted(color));
            over(container(words).padding([4, 8]).style(theme::badge(color)))
        };
        let status = |icon, color: Pick| {
            let mark = icons::icon(icon, 14.0, color);
            over(container(mark).padding(5).style(theme::badge(color)))
        };
        let (muted, deafened) = self.status;
        let ping = self.ping.filter(|_| !tiny).map(|(ping, hint)| {
            let color: Pick = match ping {
                0..GOOD_PING => |c| c.success,
                GOOD_PING..BAD_PING => |c| c.warning,
                _ => |c| c.danger,
            };
            let words = caption(format!("{ping} ms")).style(theme::tinted(color));
            let ping = over(container(words).padding([4, 7]).style(theme::badge(color)));
            let hint = container(text(hint).size(12)).padding(8).max_width(260).style(theme::panel);
            tooltip(ping, hint, tooltip::Position::Top).gap(8)
        });
        let top = row![]
            .push(ping)
            .push((!tiny).then(|| self.badge.map(|badge| label(badge, |c| c.secondary))).flatten())
            .push(space::horizontal())
            .push((!small).then(|| self.waiting.map(|text| label(text, |c| c.warning))).flatten())
            .push((small && self.waiting.is_some()).then(|| status(Icon::Pulse, |c| c.warning)));
        // No cartão pequeno não cabe. Ali o volume fica em Pessoas.
        let volume = self.volume.filter(|_| !small);
        let top = top
            .push(volume.as_ref().map(|volume| {
                let percent =
                    caption(format!("{}%", volume.percent)).style(theme::tinted(|c| c.text));
                button(iced::widget::center(
                    row![mark(Icon::Sound, 14.0), widgets::level(percent)]
                        .spacing(5)
                        .align_y(Center),
                ))
                .kind(if volume.open { Kind::Selected } else { Kind::Secondary })
                .width(76)
                .height(28)
                .on_press(Message::ShowVolume(volume.id))
            }))
            .spacing(6);
        let slider = volume.filter(|volume| volume.open).map(|volume| {
            let id = volume.id;
            let bar = widgets::volume(volume.label, volume.percent, volume.limit, move |percent| {
                Message::PersonVolume(id, percent)
            });
            container(bar).padding([8, 12]).style(theme::panel)
        });
        let name = text(self.name)
            .size(if tiny { 12 } else { 14 })
            .font(fonts::BOLD)
            .wrapping(text::Wrapping::None);
        // Sobre a imagem, o apelido precisa de fundo.
        let name: Element<'_, Message> = if self.face.is_some() {
            container(name).padding([3, 8]).style(theme::panel).into()
        } else {
            name.into()
        };
        let name = row![name, space::horizontal(),]
            .push(deafened.then(|| status(Icon::HeadphonesOff, |c| c.warning)))
            .push((muted && !deafened).then(|| status(Icon::MicOff, |c| c.danger)))
            .spacing(6)
            .align_y(Bottom);
        let initials = self.face.is_none().then(|| {
            let face = avatar(
                self.name,
                self.index,
                if tiny {
                    26.0
                } else if small {
                    40.0
                } else {
                    68.0
                },
                self.speaking,
            );
            // No menor cartão, o apelido precisa da parte de baixo só para ele.
            if tiny {
                container(face).center_x(Fill).height(Fill)
            } else {
                container(face).center(Fill)
            }
        });
        // O painel já diz de quem é o volume, por isso fica no lugar do apelido.
        let bottom: Element<'_, Message> = slider.map_or_else(|| name.into(), Into::into);
        let content = stack![]
            .push(initials)
            .push(column![top, space::vertical(), bottom].width(Fill).height(Fill));
        let content = container(content).padding(if small { 5 } else { 9 });
        // A imagem fica dentro da borda, que mostra quem fala. Clicar destaca.
        let content: Element<'_, Message> = match self.face {
            Some(face) => {
                let all = stack![face.view(), content];
                match face.id {
                    Some(id) => {
                        let message = Message::Stage(StageMessage::Focus(Some(Owner::Camera(id))));
                        let area = mouse_area(all)
                            .on_press(message.clone())
                            .interaction(iced::mouse::Interaction::Pointer);
                        toggle(area, message)
                    }
                    None => all.into(),
                }
            }
            None => content.into(),
        };
        container(content)
            .padding(3)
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
    const SMALLEST: f32 = 80.0;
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
            for count in 1..=15_usize {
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
