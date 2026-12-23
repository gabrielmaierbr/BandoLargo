//! Tela inicial: quem é a pessoa, e se ela cria uma sala ou entra em uma.

use bandolargo_i18n::Texts;
use bandolargo_storage::SavedRoom;
use iced::widget::{column, container, responsive, row, space, text};
use iced::{Bottom, Center, Element, Fill, FillPortion};

use super::button::{Button, button, mark};
use super::cover::cover;
use super::frame::bar;
use super::hint::{self, hint};
use super::icons::{self, Icon};
use super::motion::enter;
use super::reach::toggle;
use super::theme::{self, Kind, Voice};
use super::widgets::{action, alert, avatar, card, field, footer, input, scroll, title, with_icon};
use super::{fonts, widgets};
use crate::app::{Message, PhotoMessage};
use crate::portraits::Portraits;
use crate::update::Status;

/// Abaixo desta largura as duas escolhas ficam uma sobre a outra.
const TWO_COLUMNS: f32 = 760.0;
/// A partir desta, as salas de antes ficam ao lado.
const WIDE: f32 = 1440.0;
const WIDEST: f32 = 1680.0;
/// Altura delas lado a lado, com espaço para o aviso de convite incompleto.
const CHOICE: f32 = 164.0;

#[derive(Debug, Clone, Copy)]
pub struct Home<'a> {
    pub t: &'a Texts,
    pub dark: bool,
    pub nickname: &'a str,
    pub portraits: &'a Portraits,
    pub invite: &'a str,
    pub bad_invite: bool,
    /// Por que a última chamada acabou.
    pub notice: Option<&'a str>,
    pub welcome: bool,
    pub update: &'a Status,
    pub rooms: &'a [SavedRoom],
    /// Segundos desde 1970.
    pub now: u64,
    /// Sala que a pessoa talvez queira esquecer.
    pub forgetting: Option<usize>,
}

impl<'a> Home<'a> {
    pub fn view(self) -> Element<'a, Message> {
        let settings = with_icon(
            Icon::Gear,
            self.t.home.settings,
            (12.0, 6.0),
            Kind::Secondary,
            (theme::MEDIUM, theme::CONTROL_SMALL),
        );
        let top = row![
            icons::logo(self.dark, 28.0),
            space::horizontal(),
            settings.on_press(Message::OpenSettings),
        ]
        .align_y(Center);
        let body = responsive(move |size| {
            let is_wide = size.width >= WIDE && !self.rooms.is_empty();
            let content = column![]
                .push(self.notice.map(|notice| {
                    let ok = widgets::small(self.t.actions.dismiss, Kind::Secondary, theme::SMALL)
                        .on_press(Message::DismissNotice);
                    alert(|c| c.warning, "", notice, Some(ok))
                }))
                .push(match self.update {
                    Status::Found(version) => {
                        let get = action(self.t.update.get, Kind::Secondary, theme::LARGE)
                            .on_press(Message::DownloadUpdate);
                        let words = (self.t.update.found)(version);
                        Some(alert(|c| c.info, "", words, Some(get)))
                    }
                    Status::Ready(version) => {
                        let install = action(self.t.update.install, Kind::Secondary, theme::LARGE)
                            .on_press(Message::InstallUpdate);
                        let words = (self.t.update.ready)(version);
                        Some(alert(|c| c.info, "", words, Some(install)))
                    }
                    _ => None,
                })
                .push(self.welcome.then(|| self.greeting()))
                .push(self.main(size.width))
                .spacing(16)
                .max_width(if is_wide { WIDEST } else { 920.0 });
            scroll(container(content).padding(24).center_x(Fill))
        });
        column![bar(top), enter(1_u64, body)].into()
    }

    /// Entrar ou criar e, ao lado ou embaixo, as salas de antes.
    fn main(self, width: f32) -> Element<'a, Message> {
        let start = self.start(width >= TWO_COLUMNS);
        let saved = (!self.rooms.is_empty()).then(|| container(self.saved()));
        if width >= WIDE {
            let start = container(start).width(FillPortion(3));
            let saved = saved.map(|saved| saved.width(FillPortion(2)));
            row![start].push(saved).spacing(16).into()
        } else {
            column![start].push(saved).spacing(16).into()
        }
    }

    fn greeting(self) -> Element<'a, Message> {
        let words = column![
            text(self.t.home.welcome).size(18).font(fonts::BOLD),
            widgets::quiet(self.t.home.welcome_text),
        ]
        .spacing(4);
        card(row![icons::symbol(self.dark, 64.0), words].spacing(16).align_y(Center))
            .width(Fill)
            .into()
    }

    fn heading(icon: Icon, label: &'a str) -> Element<'a, Message> {
        row![icons::icon(icon, 20.0, |c| c.text), title(label)].spacing(8).align_y(Center).into()
    }

    /// O apelido vale para as duas escolhas, por isso fica em cima delas, no mesmo cartão.
    fn start(self, side_by_side: bool) -> Element<'a, Message> {
        let t = &self.t.home;
        let nickname = input(t.nickname_hint, self.nickname, Message::Nickname)
            .on_submit_maybe(self.main_action());
        let who =
            row![self.photo(), field(t.nickname, nickname).width(Fill)].spacing(16).align_y(Bottom);
        let choices: Element<'_, Message> = if side_by_side {
            let line = container(space()).width(1).height(Fill).style(theme::plain(|c| c.edge));
            row![self.join(true), line, self.create(true)].spacing(24).height(CHOICE).into()
        } else {
            column![self.join(false), divider(), self.create(false)].spacing(20).into()
        };
        card(column![who, divider(), choices].spacing(20)).width(Fill).into()
    }

    /// Clicar escolhe outra.
    fn photo(self) -> Element<'a, Message> {
        let face = avatar(self.nickname, 0, 56.0, Voice::Quiet, self.portraits.of(None));
        let choose = Message::Photo(PhotoMessage::Choose);
        let face = cover(face, choose.clone()).middle(Icon::Camera, false);
        hint(toggle(face, choose), self.t.settings.photo_choose, hint::Side::Above)
    }

    /// Salas em que a pessoa já esteve, para voltar sem convite: as que ela fixou e as últimas.
    fn saved(self) -> Element<'a, Message> {
        let t = &self.t.home;
        let fixed = self.rooms.iter().filter(|room| room.favorite).count();
        let words = if fixed == 0 { t.fixed_none } else { t.fixed_text };
        let recent = (fixed < self.rooms.len())
            .then(|| self.group((Icon::Clock, t.recent), t.recent_text, false));
        column![self.group((Icon::Star, t.fixed), words, true)].push(recent).spacing(16).into()
    }

    fn group(
        self,
        (icon, label): (Icon, &'a str),
        words: &'a str,
        favorite: bool,
    ) -> Element<'a, Message> {
        let head = column![Self::heading(icon, label), widgets::quiet(words)].spacing(4);
        // O lugar na lista inteira é o que as mensagens usam.
        let rooms = self.rooms.iter().enumerate().filter(|(_, room)| room.favorite == favorite);
        let content = rooms.fold(column![head].spacing(12), |list, (index, room)| {
            list.push(divider()).push(self.room(index, room))
        });
        card(content).width(Fill).into()
    }

    fn room(self, index: usize, room: &'a SavedRoom) -> Element<'a, Message> {
        let t = &self.t.home;
        let small = |label, kind| widgets::small(label, kind, theme::SMALL);
        let asking = self.forgetting == Some(index);
        let detail = if asking {
            t.forget_text.to_owned()
        } else {
            format!("{} · {}", self.people(room), self.ago(room))
        };
        let (other, main) = if asking {
            (
                small(self.t.actions.cancel, Kind::Secondary).on_press(Message::AskForget(None)),
                small(t.forget, Kind::Danger).on_press(Message::Forget(index)),
            )
        } else {
            let reopen = self.has_name().then_some(Message::Reopen(index));
            (
                small(t.forget, Kind::Quiet).on_press(Message::AskForget(Some(index))),
                small(if room.is_locked() { t.join } else { t.reopen }, Kind::Secondary)
                    .on_press_maybe(reopen),
            )
        };
        let name = text(widgets::shorten(&room.name, 40)).size(14).font(fonts::BOLD);
        let words = column![name, widgets::caption(detail)].spacing(2).width(Fill);
        let (kind, hint) =
            if room.favorite { (Kind::Selected, t.unfavorite) } else { (Kind::Quiet, t.favorite) };
        let star = button(iced::widget::center(mark(Icon::Star, 15.0)))
            .kind(kind)
            .padding(0)
            .width(theme::CONTROL_SMALL)
            .height(theme::CONTROL_SMALL)
            .on_press(Message::Favorite(index));
        let star = super::call::hinted(star, hint);
        row![star, words, other, main].spacing(10).align_y(Center).into()
    }

    /// Os últimos que estiveram nela.
    fn people(self, room: &SavedRoom) -> String {
        const SHOWN: usize = 3;
        let t = &self.t.home;
        let names: Vec<_> = room.people.iter().map(|name| widgets::shorten(name, 16)).collect();
        match names.len() {
            0 => t.nobody.to_owned(),
            1..=SHOWN => names.join(", "),
            count => (t.and_more)(&names[..SHOWN].join(", "), &(count - SHOWN).to_string()),
        }
    }

    fn ago(self, room: &SavedRoom) -> String {
        let t = &self.t.home;
        let hours = self.now.saturating_sub(room.last) / 3600;
        match (hours, hours / 24) {
            (0, _) => t.just_now.to_owned(),
            (hours, 0) => (t.hours_ago)(&hours.to_string()),
            (_, 1) => t.day_ago.to_owned(),
            (_, days) => (t.days_ago)(&days.to_string()),
        }
    }

    fn has_name(self) -> bool {
        !self.nickname.trim().is_empty()
    }

    fn has_invite(self) -> bool {
        !self.invite.trim().is_empty()
    }

    /// Com um convite no campo, entrar é o que a pessoa quer. Sem ele, criar.
    fn main_action(self) -> Option<Message> {
        let action = if self.has_invite() { Message::PrepareJoin } else { Message::PrepareRoom };
        self.has_name().then_some(action)
    }

    /// Título, conteúdo e o botão embaixo à direita, na mesma altura nas duas escolhas.
    fn choice(
        (icon, label): (Icon, &'a str),
        content: Element<'a, Message>,
        button: Button<'a, Message>,
        side_by_side: bool,
    ) -> Element<'a, Message> {
        column![Self::heading(icon, label), content]
            .spacing(12)
            .push(side_by_side.then(space::vertical))
            .push(footer(space::horizontal().width(0), button))
            .width(Fill)
            .into()
    }

    fn create(self, side_by_side: bool) -> Element<'a, Message> {
        let t = &self.t.home;
        let kind = if self.has_invite() { Kind::Secondary } else { Kind::Primary };
        let button = action(t.create, kind, theme::LARGE)
            .on_press_maybe(self.has_name().then_some(Message::PrepareRoom));
        let words = widgets::quiet(t.create_text).into();
        Self::choice((Icon::Plus, t.create_title), words, button, side_by_side)
    }

    fn join(self, side_by_side: bool) -> Element<'a, Message> {
        let t = &self.t.home;
        let ready = self.has_invite() && self.has_name();
        let invite = row![
            input(t.invite_hint, self.invite, Message::Invite)
                .on_submit_maybe(ready.then_some(Message::PrepareJoin)),
            action(t.paste, Kind::Secondary, theme::SMALL).on_press(Message::Paste),
        ]
        .spacing(8);
        let warning = self.bad_invite.then(|| {
            text(t.bad_invite).size(12).font(fonts::MEDIUM).style(theme::tinted(|c| c.danger))
        });
        let kind = if self.has_invite() { Kind::Primary } else { Kind::Secondary };
        let button = action(t.join, kind, theme::LARGE)
            .on_press_maybe(ready.then_some(Message::PrepareJoin));
        let content = column![invite].push(warning).spacing(6).into();
        Self::choice((Icon::Enter, t.join_title), content, button, side_by_side)
    }
}

fn divider<'a>() -> Element<'a, Message> {
    container(space()).width(Fill).height(1).style(theme::plain(|c| c.edge)).into()
}
