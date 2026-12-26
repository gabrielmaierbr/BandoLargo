//! Convites, apelidos, bots, a música deles e o canal de quem está ausente.

use iced::widget::{column, container, row, space, text};
use iced::{Center, Element, Fill};
use nekoyobu_hub::{Grade, Invitation, Member, Phase, Power, Rest, Role, VoiceChannel};
use nekoyobu_network::PublicKey;

use super::button::button;
use super::call::hinted;
use super::fonts;
use super::hubs::{HubView, chips, send, tool};
use super::icons::{self, Icon};
use super::staff::span;
use super::theme::{self, Kind};
use super::widgets::{action, caption, card, field, footer, input, quiet, shorten, small, title};
use crate::app::{HOURS, HubDialog, HubLive, HubMessage, Message, MoreMessage, USES, invite_left};
use crate::film::clock;

/// Largura do volume da música.
const VOLUME: f32 = 110.0;
const SWATCH: f32 = 26.0;

const fn more(message: MoreMessage) -> Message {
    send(HubMessage::More(message))
}

fn open(dialog: HubDialog) -> Message {
    send(HubMessage::Open(Some(dialog)))
}

impl<'a> HubView<'a> {
    /// Um tempo em horas, na maior unidade que o diz inteiro.
    fn long(self, hours: u32) -> String {
        if hours > 24 && hours.is_multiple_of(24) {
            (self.t.hub.days)(&(hours / 24).to_string())
        } else {
            span(u64::from(hours) * 3600)
        }
    }

    fn about_invite(self, live: &HubLive, invite: &Invitation) -> String {
        let t = &self.t.hub;
        let until = match invite_left(invite) {
            None => t.invite_forever.to_owned(),
            Some(left) if left >= 48 * 3600 => {
                (t.invite_until)(&(t.days)(&(left / 86_400).to_string()))
            }
            Some(left) => (t.invite_until)(&span((left / 60).max(1) * 60)),
        };
        let uses = invite.left.map(|left| {
            let words = if left == 1 { t.invite_left } else { t.invite_lefts };
            words(&left.to_string())
        });
        let grade = invite.grade.and_then(|id| live.state.grades.iter().find(|it| it.id == id));
        let grade = grade.map(|grade| shorten(&grade.name, 20));
        let all = [Some(until), uses, grade];
        all.into_iter().flatten().collect::<Vec<_>>().join(" · ")
    }

    /// Os convites que valem, a quem cuida das pessoas.
    pub fn manage_invites(self, live: &'a HubLive) -> Option<Element<'a, Message>> {
        let t = &self.t.hub;
        let is_open = live.state.phase == Phase::Open && live.state.is_newest;
        if !is_open || !live.state.can(self.me, Power::People) {
            return None;
        }
        let rows = live.state.invites.iter().map(|invite| {
            let code = text(&invite.code).size(13).font(fonts::SEMIBOLD);
            let words = column![code, caption(self.about_invite(live, invite))].spacing(1);
            let copy = tool(Icon::Copy, Kind::Secondary)
                .on_press(more(MoreMessage::Copy(invite.code.clone())));
            let drop = tool(Icon::Close, Kind::Quiet)
                .on_press(more(MoreMessage::DropInvite(invite.code.clone())));
            row![words.width(Fill), hinted(copy, t.invite_copy), hinted(drop, t.invite_drop)]
                .spacing(8)
                .align_y(Center)
                .into()
        });
        let empty = live.state.invites.is_empty().then(|| caption(t.invite_empty));
        let new = small(t.invite_new, Kind::Secondary, 0.0).width(Fill);
        let new = new.on_press(open(HubDialog::Invite));
        let head = text(t.invites).size(14).font(fonts::SEMIBOLD);
        let content = column![head].push(empty).extend(rows).push(new).spacing(12);
        Some(card(content).width(Fill).into())
    }

    pub fn invite_dialog(self) -> Element<'a, Message> {
        let t = &self.t.hub;
        let it = &self.hubs.more;
        let hours = HOURS.map(|hours| {
            let label = hours.map_or_else(|| t.invite_never.to_owned(), |hours| self.long(hours));
            (label, it.hours == hours, HubMessage::More(MoreMessage::Hours(hours)))
        });
        let uses = USES.map(|uses| {
            let label = uses.map_or_else(|| t.invite_any.to_owned(), |uses| uses.to_string());
            (label, it.uses == uses, HubMessage::More(MoreMessage::Uses(uses)))
        });
        let live = self.shown();
        // Quem só cuida das pessoas não dá cargos.
        let grades = live.filter(|live| live.state.role >= Role::Admin);
        let grades = grades.filter(|live| !live.state.grades.is_empty()).map(|live| {
            let none = (
                t.invite_no_grade.to_owned(),
                it.grade.is_none(),
                HubMessage::More(MoreMessage::Grade(None)),
            );
            let all = live.state.grades.iter().map(|grade| {
                let is_on = it.grade == Some(grade.id);
                (
                    shorten(&grade.name, 24),
                    is_on,
                    HubMessage::More(MoreMessage::Grade(Some(grade.id))),
                )
            });
            field(t.invite_grade, chips(std::iter::once(none).chain(all)))
        });
        let go = action(t.invite_new, Kind::Primary, theme::LARGE);
        let go = go.on_press(more(MoreMessage::Invite));
        column![title(t.invite_new)]
            .push(field(t.invite_ends, chips(hours)))
            .push(field(t.invite_uses, chips(uses)))
            .push(grades)
            .push(footer(self.cancel(), go))
            .spacing(20)
            .into()
    }

    /// O apelido e a cor de alguém, só neste servidor.
    pub fn nick_dialog(self, index: usize, key: PublicKey) -> Element<'a, Message> {
        let t = &self.t.hub;
        let live = self.hubs.lives.get(index);
        let member = live.and_then(|live| live.state.members.iter().find(|it| it.key == key));
        let name = member.map_or("", |it| it.real.as_ref().unwrap_or(&it.name));
        let it = &self.hubs.more;
        let save = more(MoreMessage::SaveNick);
        let typed = input(t.nick_hint, &it.nick, |name| more(MoreMessage::NickName(name)));
        let typed = typed.on_submit(save.clone());
        let none =
            button(iced::widget::center(icons::icon(Icon::Forbidden, 13.0, |c| c.secondary)))
                .kind(if it.color.is_none() { Kind::Selected } else { Kind::Quiet })
                .padding(0)
                .width(SWATCH)
                .height(SWATCH)
                .on_press(more(MoreMessage::NickColor(None)));
        let colors = (0..Grade::COLORS).map(|color| {
            let swatch = container(space().width(SWATCH).height(SWATCH));
            let swatch = swatch.style(theme::swatch(color, it.color == Some(color)));
            iced::widget::mouse_area(swatch)
                .on_press(more(MoreMessage::NickColor(Some(color))))
                .interaction(iced::mouse::Interaction::Pointer)
                .into()
        });
        let colors = row![none].extend(colors).spacing(8).align_y(Center);
        // Como o nome vai ficar.
        let shown = if it.nick.trim().is_empty() { name } else { it.nick.trim() };
        let sample = text(shorten(shown, 24)).size(15).font(fonts::BOLD);
        let sample = match it.color {
            Some(color) => sample.style(theme::grade(color)),
            None => sample,
        };
        let sample = container(sample).padding([10, 12]).width(Fill).style(theme::inset);
        let go = action(t.save, Kind::Primary, theme::MEDIUM).on_press(save);
        column![title(t.nick), typed, field(t.nick_color, colors), sample]
            .push(footer(self.cancel(), go))
            .spacing(18)
            .into()
    }

    /// Os bots do servidor, à administração.
    pub fn manage_bots(self, live: &'a HubLive) -> Option<Element<'a, Message>> {
        let t = &self.t.hub;
        let is_open = live.state.phase == Phase::Open && live.state.is_newest;
        if !is_open || live.state.role < Role::Admin {
            return None;
        }
        let rows = live.state.members.iter().filter(|it| it.made).map(|bot| {
            let name = text(shorten(&bot.name, 24)).size(13).font(fonts::SEMIBOLD);
            let words = if bot.online { t.bot_on } else { t.bot_off };
            let words = column![name, caption(words)].spacing(1).width(Fill);
            let icon = icons::icon(Icon::Bot, 16.0, |c| c.info);
            let drop = tool(Icon::Close, Kind::Quiet);
            let drop = drop.on_press(more(MoreMessage::DropBot(bot.key)));
            row![icon, words, hinted(drop, t.bot_drop)].spacing(10).align_y(Center).into()
        });
        let new = small(t.bot_new, Kind::Secondary, 0.0).width(Fill);
        let new = new.on_press(open(HubDialog::Bot));
        let head = text(t.bots).size(14).font(fonts::SEMIBOLD);
        Some(card(column![head].extend(rows).push(new).spacing(12)).width(Fill).into())
    }

    /// Criar um bot e, criado, a chave dele.
    pub fn bot_dialog(self) -> Element<'a, Message> {
        let t = &self.t.hub;
        let it = &self.hubs.more;
        if let Some(bot) = &it.made {
            let key = text(bot.to_string()).size(12).font(fonts::CODE);
            let key = key.wrapping(text::Wrapping::WordOrGlyph);
            let key = container(key).padding(12).width(Fill).style(theme::inset);
            let label =
                if it.copied.is_some() { self.t.friends.copied } else { self.t.friends.copy };
            let copy = action(label, Kind::Primary, theme::MEDIUM);
            let copy = copy.on_press(more(MoreMessage::CopyBot));
            let help = action(t.bot_help, Kind::Secondary, theme::LARGE);
            let help = help.on_press(more(MoreMessage::BotHelp));
            let content = column![title(t.bot_key), quiet(t.bot_key_text), key];
            return content.push(footer(help, copy)).spacing(16).into();
        }
        let ready = (!it.bot.trim().is_empty()).then(|| more(MoreMessage::MakeBot));
        let name = input(t.bot_name, &it.bot, |name| more(MoreMessage::BotName(name)));
        let name = name.on_submit_maybe(ready.clone());
        let live = self.shown();
        let grades = live.filter(|live| !live.state.grades.is_empty()).map(|live| {
            let all = live.state.grades.iter().map(|grade| {
                let is_on = it.bot_grades.contains(&grade.id);
                (shorten(&grade.name, 24), is_on, HubMessage::More(MoreMessage::BotGrade(grade.id)))
            });
            field(t.bot_grades, chips(all))
        });
        let go = action(t.bot_new, Kind::Primary, theme::LARGE).on_press_maybe(ready);
        column![title(t.bot_new), field(t.bot_name, name)]
            .push(grades)
            .push(footer(self.cancel(), go))
            .spacing(20)
            .into()
    }

    /// Em um canal de voz, em Gerenciar: o botão que faz dele o de quem está ausente, e o tempo.
    pub fn rest(
        self,
        live: &'a HubLive,
        voice: &'a VoiceChannel,
        is_open: bool,
        edit: Message,
    ) -> (Option<Element<'a, Message>>, Option<Element<'a, Message>>) {
        if !live.state.is_newest {
            return (None, None);
        }
        let t = &self.t.hub;
        let now = live.state.rest.filter(|rest| rest.voice == voice.id).map(|rest| rest.minutes);
        let kind = match (is_open, now) {
            (true, _) => Kind::Selected,
            (false, None) => Kind::Quiet,
            (false, Some(_)) => Kind::Secondary,
        };
        let choices = is_open.then(|| {
            let off =
                (t.rest_off.to_owned(), now.is_none(), HubMessage::More(MoreMessage::Rest(None)));
            let all = Rest::TIMES.map(|minutes| {
                let rest = Rest { voice: voice.id, minutes };
                let press = HubMessage::More(MoreMessage::Rest(Some(rest)));
                (span(u64::from(minutes) * 60), now == Some(minutes), press)
            });
            let all = chips(std::iter::once(off).chain(all));
            column![caption(t.rest_after), all].spacing(6).into()
        });
        (Some(hinted(tool(Icon::Moon, kind).on_press(edit), t.rest)), choices)
    }

    /// O que um bot toca no canal de voz, em cima dos controles.
    pub fn music(
        self,
        (name, title, times): (&'a str, &'a str, Option<(u64, u64)>),
        can_stop: bool,
        volume: u8,
    ) -> Element<'a, Message> {
        let t = &self.t.hub;
        let title = text(shorten(title, 60)).size(13).font(fonts::SEMIBOLD);
        let title = title.wrapping(text::Wrapping::None);
        let time = |millis| clock(std::time::Duration::from_millis(millis));
        let by = (t.music_by)(&shorten(name, 20));
        let when = match times {
            Some((at, lasts)) => format!("{} / {}", time(at), time(lasts)),
            None => t.music_live.to_owned(),
        };
        let below = caption(format!("{by} · {when}"));
        let words = column![title, below.wrapping(text::Wrapping::None)].spacing(1);
        let slider = super::widgets::grip(volume.into(), 100, |percent| {
            more(MoreMessage::MusicVolume(u8::try_from(percent).unwrap_or(100)))
        });
        let slider = super::hint::hint(
            container(slider).width(VOLUME),
            t.music_volume,
            super::hint::Side::Above,
        );
        let stop = can_stop.then(|| {
            let stop = tool(Icon::Close, Kind::Quiet).on_press(more(MoreMessage::StopMusic));
            hinted(stop, t.music_stop)
        });
        let line = row![icons::icon(Icon::Music, 16.0, |c| c.info)]
            .push(container(words).width(Fill).clip(true))
            .push(slider)
            .push(stop);
        let line = container(line.spacing(12).align_y(Center)).padding([8, 14]);
        line.width(Fill).style(theme::block).into()
    }
}

/// O nome de alguém, com a cor que escolheu para ele.
pub fn colored<'a>(name: text::Text<'a>, member: Option<&Member>) -> text::Text<'a> {
    match member.and_then(|member| member.color) {
        Some(color) => name.style(theme::grade(color)),
        None => name,
    }
}
