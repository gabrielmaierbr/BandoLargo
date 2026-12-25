//! O que cuida de um servidor: a segunda verificação, o IP escondido e o registro da administração.

use bandolargo_hub::{Deed, Phase, Record, Role};
use bandolargo_i18n::Texts;
use iced::widget::{column, container, row, scrollable, text};
use iced::{Center, Element, Fill, Padding};

use super::fonts;
use super::hubs::{HubView, when};
use super::motion::glide;
use super::theme::{self, Kind};
use super::widgets::{action, caption, card, footer, input, option, quiet, shorten, small, title};
use crate::app::{HubDialog, HubLive, HubMessage, HubPage, Message};

/// O desenho que o celular lê, em pontos.
const PICTURE: f32 = 176.0;

const fn send(message: HubMessage) -> Message {
    Message::Hub(message)
}

/// Um tempo curto, na maior unidade que o diz inteiro. As letras valem nos três idiomas.
pub fn span(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds} s"),
        _ if seconds.is_multiple_of(3600) => format!("{} h", seconds / 3600),
        60..3600 if seconds.is_multiple_of(60) => format!("{} min", seconds / 60),
        60..3600 => format!("{} min {} s", seconds / 60, seconds % 60),
        _ => format!("{} h {} min", seconds / 3600, seconds % 3600 / 60),
    }
}

/// O que aconteceu, sem o nome de quem fez.
fn deed(t: &Texts, deed: &Deed) -> String {
    let d = &t.deeds;
    let name = |who: &bandolargo_hub::Named| shorten(&who.name, 24);
    match deed {
        Deed::Joined => d.joined.to_owned(),
        Deed::Left => d.left.to_owned(),
        Deed::Admitted { who } => (d.admitted)(&name(who)),
        Deed::TurnedAway { who } => (d.turned_away)(&name(who)),
        Deed::Banned { who } => (d.banned)(&name(who)),
        Deed::Unbanned { who } => (d.unbanned)(&name(who)),
        Deed::Role { who, role } => match role {
            Role::Owner => (d.gave)(&name(who)),
            Role::Admin => (d.promoted)(&name(who)),
            Role::Member => (d.demoted)(&name(who)),
        },
        Deed::Granted { who, grades } if grades.is_empty() => (d.granted)(&name(who), d.no_grades),
        Deed::Granted { who, grades } => (d.granted)(&name(who), &grades.join(", ")),
        Deed::Hushed { who, place, on } => {
            let place = place.as_deref().unwrap_or(d.everywhere);
            if *on { (d.hushed)(&name(who), place) } else { (d.unhushed)(&name(who), place) }
        }
        Deed::Carried { who, place } => (d.carried)(&name(who), place),
        Deed::Expelled { who, place } => (d.expelled)(&name(who), place),
        Deed::Deleted { who, place } => (d.deleted)(&name(who), place),
        Deed::ChannelNew { place } => (d.channel_new)(place),
        Deed::ChannelRenamed { from, to } => (d.channel_renamed)(from, to),
        Deed::ChannelAccess { place } => (d.channel_access)(place),
        Deed::ChannelKept { place, days } => {
            let time = days.map_or_else(
                || t.hub.forever.to_lowercase(),
                |days| (t.hub.days)(&days.to_string()),
            );
            (d.channel_kept)(place, &time)
        }
        Deed::Slowed { place, seconds: 0 } => (d.slowed)(place, &t.hub.slow_off.to_lowercase()),
        Deed::Slowed { place, seconds } => (d.slowed)(place, &span(u64::from(*seconds))),
        Deed::ChannelGone { place } => (d.channel_gone)(place),
        Deed::Sorted => d.sorted.to_owned(),
        Deed::GradeNew { grade } => (d.grade_new)(grade),
        Deed::GradeChanged { grade } => (d.grade_changed)(grade),
        Deed::GradeGone { grade } => (d.grade_gone)(grade),
        Deed::ServerRenamed { to } => (d.server_renamed)(to),
        Deed::Pictured { place: None } => d.pictured.to_owned(),
        Deed::Pictured { place: Some(place) } => (d.pictured_at)(place),
        Deed::Approval { on } => (if *on { d.approval_on } else { d.approval_off }).to_owned(),
        Deed::Strict { on } => (if *on { d.strict_on } else { d.strict_off }).to_owned(),
        Deed::Guarded { on } => (if *on { d.guarded_on } else { d.guarded_off }).to_owned(),
        Deed::Unguarded { who } => (d.unguarded)(&name(who)),
        Deed::Pinned { place, on } => (if *on { d.pinned } else { d.unpinned })(place),
        Deed::SoundNew { name } => (d.sound_new)(name),
        Deed::SoundGone { name } => (d.sound_gone)(name),
        Deed::CategoryNew { name } => (d.category_new)(name),
        Deed::CategoryGone { name } => (d.category_gone)(name),
        Deed::Bot { who, on } => (if *on { d.bot_on } else { d.bot_off })(&name(who)),
        Deed::Locked { place, on } => (if *on { d.locked_on } else { d.locked_off })(place),
        Deed::CircleAsked { place, people } => (d.circle_asked)(&people.join(", "), place),
        Deed::CircleAnswered { place, yes } => {
            (if *yes { d.circle_yes } else { d.circle_no })(place)
        }
        Deed::Circled { place, on } => (if *on { d.circled_on } else { d.circled_off })(place),
        Deed::ReportClosed { who } => (d.report_closed)(&name(who)),
        Deed::Invited => d.invited.to_owned(),
        Deed::InviteGone => d.invite_gone.to_owned(),
        Deed::CameBy { who } => (d.came_by)(&name(who)),
        Deed::Nicknamed { who, to: Some(to) } => (d.nicknamed)(&name(who), &shorten(to, 24)),
        Deed::Nicknamed { who, to: None } => (d.unnicknamed)(&name(who)),
        Deed::BotNew { who } => (d.bot_new)(&name(who)),
        Deed::BotGone { who } => (d.bot_gone)(&name(who)),
        Deed::Rested { place: Some(place) } => (d.rested)(place),
        Deed::Rested { place: None } => d.unrested.to_owned(),
        Deed::NewDevice => d.new_device.to_owned(),
        Deed::Unknown => d.unknown.to_owned(),
    }
}

impl<'a> HubView<'a> {
    /// O servidor à vista.
    fn live(self) -> Option<&'a HubLive> {
        let (HubPage::Talk(index) | HubPage::Manage(index)) = self.hubs.page?;
        self.hubs.lives.get(index)
    }

    /// Segurança: para todos a segunda verificação, e para a administração o resto.
    pub fn manage_safety(self, live: &'a HubLive) -> Option<Element<'a, Message>> {
        let t = &self.t.hub;
        let rules = live.state.rules.filter(|_| live.state.phase == Phase::Open)?;
        let is_admin = live.state.role >= Role::Admin;
        let label = if rules.guarded { t.guard_off } else { t.guard_on };
        let kind = if rules.guarded { Kind::Secondary } else { Kind::Primary };
        let turn = small(label, kind, theme::SMALL)
            .on_press(send(HubMessage::Open(Some(HubDialog::Guard))));
        let words =
            column![text(t.guard).size(14).font(fonts::SEMIBOLD), caption(t.guard_hint)].spacing(2);
        let guard = row![words.width(Fill), turn].spacing(12).align_y(Center);
        let strict = (live.state.role == Role::Owner)
            .then(|| option(t.strict, "", rules.strict, |on| send(HubMessage::Strict(on))));
        let log = is_admin.then(|| {
            small(t.log, Kind::Secondary, 0.0)
                .width(Fill)
                .on_press(send(HubMessage::Open(Some(HubDialog::Log))))
        });
        let head = text(t.safety).size(14).font(fonts::SEMIBOLD);
        let content = column![head, guard].push(strict).push(log).spacing(16);
        Some(card(content).width(Fill).into())
    }

    fn proof_field(self, ready: Option<Message>) -> iced::widget::TextInput<'a, Message> {
        let t = &self.t.hub;
        input(t.guard_code, &self.hubs.proof, |code| send(HubMessage::Proof(code)))
            .on_submit_maybe(ready)
    }

    /// Falta o código, porque este computador é novo aqui.
    pub fn prove(self) -> Element<'a, Message> {
        let t = &self.t.hub;
        let ready = (!self.hubs.proof.trim().is_empty()).then(|| send(HubMessage::Prove));
        let enter = action(t.enter, Kind::Primary, theme::MEDIUM).on_press_maybe(ready.clone());
        let content = column![
            title(t.new_device),
            quiet(t.new_device_text),
            self.proof_field(ready),
            container(enter).align_right(Fill),
        ];
        container(card(content.spacing(16)).max_width(420)).padding(24).center(Fill).into()
    }

    /// Ligar, guardar as senhas de reserva, ou desligar.
    pub fn guard_dialog(self) -> Element<'a, Message> {
        let t = &self.t.hub;
        let Some(live) = self.live() else { return title(t.guard).into() };
        if !live.state.spare.is_empty() {
            return self.spare(live);
        }
        let is_on = live.state.rules.is_some_and(|rules| rules.guarded);
        let is_ready = !self.hubs.proof.trim().is_empty();
        let ready = is_ready.then(|| send(HubMessage::Guard(!is_on)));
        let cancel = action(self.t.actions.cancel, Kind::Secondary, theme::MEDIUM)
            .on_press(send(HubMessage::Open(None)));
        let (label, kind) =
            if is_on { (t.guard_off, Kind::Danger) } else { (t.guard_on, Kind::Primary) };
        let buttons =
            footer(cancel, action(label, kind, theme::MEDIUM).on_press_maybe(ready.clone()));
        let setup = self.hubs.guarding.as_ref().filter(|_| !is_on).map(|guarding| {
            let picture = iced::widget::qr_code(&guarding.picture).total_size(PICTURE);
            // Preto no branco em qualquer tema: é o que toda câmera lê.
            let picture = picture.style(|_| iced::widget::qr_code::Style {
                cell: iced::Color::BLACK,
                background: iced::Color::WHITE,
            });
            let key = guarding.guard.to_string();
            let key = key.as_bytes().chunks(4).map(String::from_utf8_lossy).collect::<Vec<_>>();
            let key = text(key.join(" ")).size(13).font(fonts::SEMIBOLD);
            let words = column![
                text(t.guard_scan).size(14).font(fonts::SEMIBOLD),
                column![caption(t.guard_key), key].spacing(4),
            ];
            row![picture, words.spacing(16).width(Fill)].spacing(16).align_y(Center)
        });
        column![title(t.guard)]
            .push(setup)
            .push(self.proof_field(ready))
            .push(buttons)
            .spacing(18)
            .into()
    }

    fn spare(self, live: &'a HubLive) -> Element<'a, Message> {
        let t = &self.t.hub;
        let half = live.state.spare.len().div_ceil(2);
        let list = live.state.spare.chunks(half.max(1)).map(|part| {
            let words = part.iter().map(|word| text(word).size(15).font(fonts::BOLD).into());
            column(words).spacing(8).width(Fill).into()
        });
        let list = container(row(list).spacing(16)).padding(16).width(Fill).style(theme::inset);
        let copy = action(self.t.friends.copy, Kind::Secondary, theme::MEDIUM)
            .on_press(send(HubMessage::CopySpare));
        let done = action(t.spare_done, Kind::Primary, theme::MEDIUM)
            .on_press(send(HubMessage::SpareKept));
        column![title(t.spare), quiet(t.spare_text), list, footer(copy, done)].spacing(16).into()
    }

    /// Quem fez o quê, e quando.
    pub fn log(self) -> Element<'a, Message> {
        let t = &self.t.hub;
        let log = self.live().and_then(|live| live.state.log.as_ref());
        let (all, more) = log.map_or((&[][..], false), |(all, more)| (all, *more));
        let line = |record: &'a Record| {
            let name = text(shorten(&record.by.name, 24)).size(13).font(fonts::BOLD);
            let words = text(deed(self.t, &record.deed)).size(13).width(Fill);
            let words = row![name, words].spacing(6);
            container(column![words, caption(when(record.at))].spacing(2))
                .padding([8, 12])
                .width(Fill)
                .style(theme::inset)
                .into()
        };
        let older = more.then(|| {
            let older = small(t.older, Kind::Secondary, theme::LARGE);
            container(older.on_press(send(HubMessage::OlderLog))).center_x(Fill)
        });
        let empty = (log.is_some() && all.is_empty()).then(|| quiet(t.log_empty));
        let list = column(all.iter().map(line)).push(empty).push(older).spacing(6);
        let list = scrollable(container(list).padding(Padding::ZERO.right(12)));
        let list = container(glide(list.style(theme::scroll).width(Fill))).max_height(420);
        let close = action(self.t.actions.dismiss, Kind::Secondary, theme::MEDIUM)
            .on_press(send(HubMessage::Open(None)));
        column![title(t.log), list, container(close).align_right(Fill)].spacing(16).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_short() {
        let some = [5, 60, 90, 300, 3600, 5400, 21_600].map(span);
        assert_eq!(some, ["5 s", "1 min", "1 min 30 s", "5 min", "1 h", "1 h 30 min", "6 h"]);
    }
}
