//! Tela inicial: quem é a pessoa, e se ela cria uma sala ou entra em uma.

use std::collections::HashSet;

use bandolargo_i18n::Texts;
use bandolargo_network::PublicKey;
use bandolargo_storage::{SavedRoom, SavedServer};
use iced::widget::{column, container, responsive, row, scrollable, space, text};
use iced::{Center, Element, Fill, FillPortion};

use super::button::{Button, button, mark};
use super::frame::bar;
use super::friends::FriendsView;
use super::icons::{self, Icon};
use super::motion::enter;
use super::theme::{self, Kind, Voice};
use super::widgets::{action, avatar, card, footer, input, title, with_icon};
use super::{fonts, widgets};
use crate::app::{Hubs, Message};
use crate::portraits::Portraits;

/// Abaixo desta largura as duas escolhas ficam uma sobre a outra.
const TWO_COLUMNS: f32 = 760.0;
/// A partir desta, as salas de antes ficam ao lado.
const WIDE: f32 = 1440.0;
const WIDEST: f32 = 1680.0;
/// Altura delas lado a lado, com espaço para o aviso de convite incompleto.
const CHOICE: f32 = 164.0;

#[derive(Clone, Copy)]
pub struct Home<'a> {
    pub t: &'a Texts,
    pub dark: bool,
    pub nickname: &'a str,
    pub portraits: &'a Portraits,
    pub invite: &'a str,
    pub bad_invite: bool,
    pub welcome: bool,
    pub rooms: &'a [SavedRoom],
    /// Segundos desde 1970.
    pub now: u64,
    /// Sala que a pessoa talvez queira esquecer.
    pub forgetting: Option<usize>,
    /// Sala com o nome sendo trocado, e o que já foi escrito.
    pub renaming: Option<(usize, &'a str)>,
    /// Quem eu sou: só dou nome às salas que criei.
    pub me: Option<PublicKey>,
    /// Salas com gente agora, pela chave.
    pub open: &'a HashSet<String>,
    pub friends: FriendsView<'a>,
    pub servers: &'a [SavedServer],
    pub hubs: &'a Hubs,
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
            let is_wide = size.width >= WIDE;
            let content = column![]
                .push(self.welcome.then(|| self.greeting()))
                .push(self.main(size.width))
                .spacing(16)
                .max_width(if is_wide { WIDEST } else { 920.0 });
            // Sobrando altura, fica no meio. Faltando, rola.
            let content = container(content).padding(24).center_x(Fill);
            let content = scrollable(content).style(theme::scroll).width(Fill);
            container(content).center_y(Fill).into()
        });
        column![bar(top), row![enter(1_u64, body), self.friends.view()]].into()
    }

    /// Entrar ou criar e, ao lado ou embaixo, as salas de antes.
    fn main(self, width: f32) -> Element<'a, Message> {
        let start = self.start(width >= TWO_COLUMNS);
        let servers = super::hubs::list(self.t, self.servers, self.hubs);
        let rooms = (!self.rooms.is_empty()).then(|| self.saved());
        let saved = Some(container(column![servers].push(rooms).spacing(16)));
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

    /// Quem a pessoa é vale para as duas escolhas, por isso fica em cima delas, no mesmo cartão.
    fn start(self, side_by_side: bool) -> Element<'a, Message> {
        let t = &self.t.home;
        let face = avatar(self.nickname, 0, 56.0, Voice::Quiet, self.portraits.of(None));
        let name = if self.has_name() { self.nickname } else { self.t.settings.no_name };
        let name = title(name).wrapping(text::Wrapping::WordOrGlyph);
        let words = column![name];
        let words = words.push((!self.has_name()).then(|| widgets::caption(t.nickname_hint)));
        // Sem nome não dá para entrar: configurar vira o próximo passo.
        let kind = if self.has_name() { Kind::Secondary } else { Kind::Primary };
        let configure = action(self.t.settings.configure, kind, theme::LARGE);
        let configure = configure.on_press(Message::OpenProfile);
        let who = row![face, words.spacing(4).width(Fill), configure].spacing(16).align_y(Center);
        let choices: Element<'_, Message> = if side_by_side {
            let line = container(space()).width(1).height(Fill).style(theme::plain(|c| c.edge));
            row![self.join(true), line, self.create(true)].spacing(24).height(CHOICE).into()
        } else {
            column![self.join(false), divider(), self.create(false)].spacing(20).into()
        };
        card(column![who, divider(), choices].spacing(20)).width(Fill).into()
    }

    /// Salas em que a pessoa já esteve, para voltar sem convite: as que ela fixou e as últimas.
    fn saved(self) -> Element<'a, Message> {
        let t = &self.t.home;
        let has_recent = self.rooms.iter().any(|room| !room.favorite);
        let recent = has_recent.then(|| self.group((Icon::Clock, t.recent), false));
        column![self.group((Icon::Star, t.fixed), true)].push(recent).spacing(16).into()
    }

    fn group(self, (icon, label): (Icon, &'a str), favorite: bool) -> Element<'a, Message> {
        let head = Self::heading(icon, label);
        // O lugar na lista inteira é o que as mensagens usam.
        let rooms = self.rooms.iter().enumerate().filter(|(_, room)| room.favorite == favorite);
        let content = rooms.fold(column![head].spacing(12), |list, (index, room)| {
            list.push(divider()).push(self.room(index, room))
        });
        card(content).width(Fill).into()
    }

    /// O nome novo, no lugar da sala.
    fn rename(self, name: &'a str) -> Element<'a, Message> {
        let ready = (!name.trim().is_empty()).then_some(Message::RenameSaved);
        let field = input(self.t.home.rename, name, Message::SavedName);
        let small = |label, kind| widgets::small(label, kind, theme::SMALL);
        row![
            field.on_submit_maybe(ready.clone()),
            small(self.t.actions.cancel, Kind::Secondary).on_press(Message::AskRename(None)),
            small(self.t.hub.save, Kind::Primary).on_press_maybe(ready),
        ]
        .spacing(10)
        .align_y(Center)
        .into()
    }

    fn room(self, index: usize, room: &'a SavedRoom) -> Element<'a, Message> {
        if let Some((_, name)) = self.renaming.filter(|(renaming, _)| *renaming == index) {
            return self.rename(name);
        }
        let t = &self.t.home;
        let small = |label, kind| widgets::small(label, kind, theme::SMALL);
        let asking = self.forgetting == Some(index);
        let detail =
            if asking { widgets::caption(t.forget_text).into() } else { self.people(room) };
        let (other, main) = if asking {
            (
                small(self.t.actions.cancel, Kind::Secondary).on_press(Message::AskForget(None)),
                small(t.forget, Kind::Danger).on_press(Message::Forget(index)),
            )
        } else {
            let reopen = self.has_name().then_some(Message::Reopen(index));
            let is_open = self.open.contains(&room.key);
            let label = if is_open || room.is_locked() { t.join } else { t.reopen };
            let kind = if is_open { Kind::Open } else { Kind::Secondary };
            (
                small(t.forget, Kind::Quiet).on_press(Message::AskForget(Some(index))),
                small(label, kind).on_press_maybe(reopen),
            )
        };
        let name = text(widgets::shorten(&room.name, 40)).size(14).font(fonts::BOLD);
        let owner = room.owner.as_ref().and_then(|owner| owner.parse::<PublicKey>().ok());
        // Com gente lá, o nome é o que a sala já tem.
        let is_mine = owner.is_some() && owner == self.me && !self.open.contains(&room.key);
        let rename = is_mine.then(|| {
            let rename = button(iced::widget::center(mark(Icon::Pencil, 12.0)));
            let rename = rename.kind(Kind::Quiet).padding(0).width(24).height(24);
            super::call::hinted(rename.on_press(Message::AskRename(Some(index))), t.rename)
        });
        let name = row![name].push(rename).push(widgets::caption(self.ago(room)));
        let name = name.spacing(8).align_y(Center);
        let words = column![name, detail].spacing(6).width(Fill);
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

    /// Os últimos que estiveram nela, cada nome em uma etiqueta.
    fn people(self, room: &SavedRoom) -> Element<'a, Message> {
        const SHOWN: usize = 4;
        if room.people.is_empty() {
            return widgets::caption(self.t.home.nobody).into();
        }
        let chip = |name: String| {
            let name = text(name).size(12).font(fonts::SEMIBOLD).wrapping(text::Wrapping::None);
            container(name).padding([3, 8]).style(theme::chip).into()
        };
        let names = room.people.iter().take(SHOWN).map(|name| chip(widgets::shorten(name, 16)));
        let more = room.people.len().saturating_sub(SHOWN);
        let more = (more > 0).then(|| chip(format!("+{more}")));
        row(names.chain(more)).spacing(6).wrap().vertical_spacing(6).into()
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
