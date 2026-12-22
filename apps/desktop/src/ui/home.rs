//! Tela inicial: criar uma sala ou entrar em uma.

use bandolargo_i18n::Texts;
use iced::widget::{column, container, responsive, row, space, text};
use iced::{Center, Element, Fill};

use super::frame::bar;
use super::icons::{self, Icon};
use super::motion::enter;
use super::theme::{self, Kind};
use super::widgets::{action, alert, card, field, footer, input, scroll, title, with_icon};
use super::{fonts, widgets};
use crate::app::Message;
use crate::update::Status;

/// Abaixo desta largura os dois cartões ficam um sobre o outro.
const TWO_COLUMNS: f32 = 760.0;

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

/// Lado a lado, os dois cartões têm a mesma altura.
fn card_height(side_by_side: bool) -> iced::Length {
    if side_by_side { 232.0.into() } else { iced::Shrink }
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
            let cards: Element<'_, Message> = if size.width >= TWO_COLUMNS {
                row![self.create(true), self.join(true)].spacing(16).into()
            } else {
                column![self.create(false), self.join(false)].spacing(16).into()
            };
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
                .push(cards)
                .spacing(16)
                .max_width(1020);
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

    fn create(self, side_by_side: bool) -> Element<'a, Message> {
        let t = &self.t.home;
        let ready = !self.nickname.trim().is_empty();
        let nickname = input(t.nickname_hint, self.nickname, Message::Nickname)
            .on_submit_maybe(ready.then_some(Message::PrepareRoom));
        let create = action(t.create, Kind::Primary, theme::LARGE)
            .on_press_maybe(ready.then_some(Message::PrepareRoom));
        let content =
            column![Self::heading(Icon::Plus, t.create_title), field(t.nickname, nickname),]
                .spacing(16)
                .push(side_by_side.then(space::vertical))
                .push(footer(space::horizontal().width(0), create));
        card(content).width(Fill).height(card_height(side_by_side)).into()
    }

    fn join(self, side_by_side: bool) -> Element<'a, Message> {
        let t = &self.t.home;
        let ready = !self.invite.trim().is_empty() && !self.nickname.trim().is_empty();
        let invite = row![
            input(t.invite_hint, self.invite, Message::Invite)
                .on_submit_maybe(ready.then_some(Message::PrepareJoin)),
            action(t.paste, Kind::Secondary, theme::SMALL).on_press(Message::Paste),
        ]
        .spacing(8);
        let join = action(t.join, Kind::Primary, theme::SMALL)
            .on_press_maybe(ready.then_some(Message::PrepareJoin));
        let warning = self.bad_invite.then(|| {
            text(t.bad_invite).size(12).font(fonts::MEDIUM).style(theme::tinted(|c| c.danger))
        });
        let content = column![
            Self::heading(Icon::Enter, t.join_title),
            field(t.invite, invite).push(warning),
        ]
        .spacing(16)
        .push(side_by_side.then(space::vertical))
        .push(footer(space::horizontal().width(0), join));
        card(content).width(Fill).height(card_height(side_by_side)).into()
    }
}
