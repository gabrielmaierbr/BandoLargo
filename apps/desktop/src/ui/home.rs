//! Tela inicial: quem é a pessoa, e se ela cria uma sala ou entra em uma.

use bandolargo_i18n::Texts;
use iced::widget::{column, container, responsive, row, space, text};
use iced::{Bottom, Center, Element, Fill};

use super::button::Button;
use super::frame::bar;
use super::icons::{self, Icon};
use super::motion::enter;
use super::theme::{self, Kind};
use super::widgets::{action, alert, avatar, card, field, footer, input, scroll, title, with_icon};
use super::{fonts, widgets};
use crate::app::Message;
use crate::update::Status;

/// Abaixo desta largura as duas escolhas ficam uma sobre a outra.
const TWO_COLUMNS: f32 = 760.0;
/// Altura delas lado a lado, com espaço para o aviso de convite incompleto.
const CHOICE: f32 = 164.0;

#[derive(Debug, Clone, Copy)]
pub struct Home<'a> {
    pub t: &'a Texts,
    pub dark: bool,
    pub nickname: &'a str,
    pub invite: &'a str,
    pub bad_invite: bool,
    /// Por que a última chamada acabou.
    pub notice: Option<&'a str>,
    pub welcome: bool,
    pub update: &'a Status,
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
            let content = column![]
                .push(self.notice.map(|notice| {
                    let ok = widgets::small(self.t.actions.dismiss, Kind::Secondary, theme::SMALL)
                        .on_press(Message::DismissNotice);
                    alert(|c| c.warning, "", notice, Some(ok))
                }))
                .push(match self.update {
                    Status::Ready(version) => {
                        let install = action(self.t.update.install, Kind::Secondary, theme::LARGE)
                            .on_press(Message::InstallUpdate);
                        let words = (self.t.update.ready)(version);
                        Some(alert(|c| c.info, "", words, Some(install)))
                    }
                    _ => None,
                })
                .push(self.welcome.then(|| self.greeting()))
                .push(self.start(size.width >= TWO_COLUMNS))
                .spacing(16)
                .max_width(920);
            scroll(container(content).padding(24).center_x(Fill))
        });
        column![bar(top), enter(1_u64, body)].into()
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
            row![avatar(self.nickname, 0, 56.0, false), field(t.nickname, nickname).width(Fill),]
                .spacing(16)
                .align_y(Bottom);
        let choices: Element<'_, Message> = if side_by_side {
            let line = container(space()).width(1).height(Fill).style(theme::plain(|c| c.edge));
            row![self.create(true), line, self.join(true)].spacing(24).height(CHOICE).into()
        } else {
            column![self.create(false), divider(), self.join(false)].spacing(20).into()
        };
        card(column![who, divider(), choices].spacing(20)).width(Fill).into()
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
