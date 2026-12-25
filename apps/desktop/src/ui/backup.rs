//! O quadro do backup automático de um servidor que fica aqui, e o de trazer um de volta.

use std::fmt;

use iced::widget::{column, container, row, space, text};
use iced::{Center, Element, Fill};

use super::extra::check;
use super::fonts;
use super::hubs::{HubView, chips, send, when};
use super::icons::Icon;
use super::theme::{self, Kind};
use super::widgets::{action, caption, field, footer, input, quiet, select, small, title};
use crate::app::backup::BackupMessage;
use crate::app::{HubDialog, HubMessage, Message};

const HOURS: [u32; 4] = [6, 12, 24, 168];
const COPIES: [u32; 4] = [3, 7, 14, 30];

fn backup(message: BackupMessage) -> Message {
    send(HubMessage::Backup(message))
}

/// Uma cópia, pelo dia em que foi feita.
#[derive(Debug, Clone, PartialEq)]
struct Copy(u64);

impl fmt::Display for Copy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&when(self.0 * 1000))
    }
}

/// A pasta escolhida, com o botão de trocar ao lado.
fn place<'a>(folder: &std::path::Path, choose: Element<'a, Message>) -> Element<'a, Message> {
    let place = text(folder.display().to_string()).size(13);
    let place = place.wrapping(text::Wrapping::WordOrGlyph);
    let place = container(place).padding([0, 6]).width(Fill);
    let line = row![place, choose].spacing(10).align_y(Center);
    container(line).padding([4, 6]).width(Fill).style(theme::inset).into()
}

impl<'a> HubView<'a> {
    pub fn backup(self) -> Element<'a, Message> {
        let t = &self.t.hub;
        let draft = &self.hubs.backup;
        let has_folder = !draft.folder.as_os_str().is_empty();
        let choose = small(t.backup_folder, Kind::Secondary, theme::MEDIUM);
        let choose = choose.on_press(backup(BackupMessage::Choose));
        let folder: Element<'a, Message> = if has_folder {
            place(&draft.folder, choose.into())
        } else {
            column![choose.width(Fill), caption(t.backup_where)].spacing(10).into()
        };
        let rest = has_folder.then(|| {
            let hours = HOURS.map(|hours| {
                let label = match hours {
                    168 => (t.days)("7"),
                    hours => super::staff::span(u64::from(hours) * 3600),
                };
                let choice = HubMessage::Backup(BackupMessage::Hours(hours));
                (label, draft.hours == hours, choice)
            });
            let copies = COPIES.map(|keep| {
                let choice = HubMessage::Backup(BackupMessage::Keep(keep));
                (keep.to_string(), draft.keep == keep, choice)
            });
            let lock = check(t.backup_lock, draft.locked, |on| backup(BackupMessage::Lock(on)));
            let code = draft.locked.then(|| {
                let code = text(&draft.code).size(14).font(fonts::SEMIBOLD);
                let copy = backup(BackupMessage::CopyCode);
                let (copied, words) = (self.hubs.backup_copied, self.t.friends.copy);
                let copy = super::done::done(Icon::Copy, copied, words, theme::CONTROL_SMALL, copy);
                let line = row![container(code).padding([0, 6]).width(Fill), copy]
                    .spacing(10)
                    .align_y(Center);
                let line = container(line).padding([4, 6]).width(Fill).style(theme::inset);
                let note = caption(t.backup_code).style(theme::tinted(|c| c.warning));
                column![line, note].spacing(8)
            });
            let times = row![
                field(t.backup_every, chips(hours)).width(Fill),
                field(t.backup_keep, chips(copies)).width(Fill)
            ];
            column![times.spacing(12), column![lock].push(code).spacing(8)].spacing(14)
        });
        let ready = has_folder.then(|| backup(BackupMessage::Save));
        let save = action(t.save, Kind::Primary, theme::LARGE).on_press_maybe(ready);
        column![title(t.backup), folder]
            .push(rest)
            .push(self.last_backup())
            .push(footer(self.cancel(), save))
            .spacing(14)
            .into()
    }

    /// Só com ele já ligado: como foi o último, e fazer ou desligar.
    fn last_backup(self) -> Option<Element<'a, Message>> {
        let t = &self.t.hub;
        let status = self.hubs.backup_status.as_ref()?;
        let words = if status.is_busy {
            caption(t.backup_busy)
        } else if status.trouble.is_some() {
            caption(t.backup_failed).style(theme::tinted(|c| c.warning))
        } else {
            let last = status.last.map(|at| (t.backup_last)(&when(at * 1000)));
            caption(last.unwrap_or_else(|| t.backup_never.to_owned()))
        };
        let now = (!status.is_busy).then(|| backup(BackupMessage::Now));
        let now = small(t.backup_now, Kind::Secondary, theme::MEDIUM).on_press_maybe(now);
        let stop = small(t.backup_stop, Kind::Danger, theme::SMALL);
        let stop = stop.on_press(backup(BackupMessage::Stop));
        let line = row![words, space::horizontal(), stop, now].spacing(8).align_y(Center);
        Some(line.into())
    }

    /// Em Gerenciar, embaixo do que é de quem hospeda.
    pub fn backup_button(self) -> Element<'a, Message> {
        let open = small(self.t.hub.backup, Kind::Secondary, 0.0).width(Fill);
        let open = open.on_press(send(HubMessage::Open(Some(HubDialog::Backup))));
        let status = self.hubs.backup_status.as_ref();
        let trouble = status
            .is_some_and(|it| it.trouble.is_some())
            .then(|| caption(self.t.hub.backup_failed).style(theme::tinted(|c| c.warning)));
        column![open].push(trouble).spacing(8).into()
    }

    pub fn restore(self) -> Element<'a, Message> {
        let t = &self.t.hub;
        let restoring = &self.hubs.restoring;
        let choose = small(t.backup_folder, Kind::Secondary, theme::MEDIUM);
        let choose = choose.on_press(backup(BackupMessage::Find));
        let folder = match &restoring.folder {
            Some(folder) => place(folder, choose.into()),
            None => choose.width(Fill).into(),
        };
        let is_empty = restoring.folder.is_some() && restoring.copies.is_empty();
        let which = restoring.picked.map(|picked| {
            let copies: Vec<_> = restoring.copies.iter().copied().map(Copy).collect();
            let which = select(copies, Some(Copy(picked)), |copy: Copy| {
                backup(BackupMessage::Pick(copy.0))
            });
            field(t.restore_which, which)
        });
        let can = restoring.picked.is_some() && !restoring.code.trim().is_empty();
        let ready = (can && !restoring.is_busy).then(|| backup(BackupMessage::Restore));
        let code = (restoring.picked.is_some() && !restoring.is_open).then(|| {
            input(t.restore_code, &restoring.code, |code| backup(BackupMessage::Code(code)))
                .on_submit_maybe(ready.clone())
        });
        let restore = action(t.restore_do, Kind::Primary, theme::LARGE).on_press_maybe(ready);
        column![title(t.restore), folder]
            .push(is_empty.then(|| quiet(t.restore_none)))
            .push(which)
            .push(code)
            .push(footer(self.cancel(), restore))
            .spacing(16)
            .into()
    }
}
