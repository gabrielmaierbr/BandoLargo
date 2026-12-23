//! Cartão de um arquivo no chat.

use bandolargo_i18n::Texts;
use bandolargo_network::{FileId, FileTrouble, Snapshot, Transfer, TransferState, is_program};
use iced::widget::image::{self, Handle};
use iced::widget::{column, container, mouse_area, opaque, progress_bar, row, space, text};
use iced::{Center, ContentFit, Element, Fill, mouse};

use super::icons::{self, Icon};
use super::reach::toggle;
use super::theme::{self, Kind};
use super::widgets::{caption, small};
use super::{fonts, widgets};
use crate::app::Message;
use crate::chat::{ChatMessage, FileCard};
use crate::pictures::Picture;

/// Espaço do cartão, e o máximo que uma imagem ocupa da conversa.
const WIDTH: f32 = 246.0;
const TALLEST: f32 = 280.0;

/// Aceitar, ao lado de Recusar, na largura do painel.
pub const ACCEPT: f32 = 132.0;

/// Tamanho como as pessoas leem, com a vírgula ou o ponto do idioma.
#[allow(clippy::cast_precision_loss)]
pub fn size(bytes: u64, t: &Texts) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let (mut value, mut unit) = (bytes as f64, 0);
    while value >= 1023.95 && unit + 1 < UNITS.len() {
        value /= 1024.0;
        unit += 1;
    }
    let decimals = usize::from(unit > 1);
    format!("{value:.decimals$} {}", UNITS[unit]).replace('.', t.files.decimal)
}

fn send(message: ChatMessage) -> Message {
    Message::Chat(message)
}

pub fn card<'a>(t: &'a Texts, file: &'a FileCard, snapshot: &'a Snapshot) -> Element<'a, Message> {
    let kind = file.name.rsplit_once('.').map(|(_, kind)| kind.to_uppercase());
    let detail = match kind.filter(|kind| kind.chars().count() <= 8) {
        Some(kind) => format!("{} · {kind}", size(file.size, t)),
        None => size(file.size, t),
    };
    let name = text(&file.name).size(13).font(fonts::SEMIBOLD);
    let head = row![
        icons::icon(Icon::File, 22.0, |c| c.secondary),
        column![name.wrapping(text::Wrapping::WordOrGlyph), caption(detail)].width(Fill)
    ];
    if let Some((handle, size)) = file.picture.as_ref().and_then(Picture::now) {
        return picture(t, file, handle, size, snapshot);
    }
    let transfers: Vec<_> = snapshot.transfers.iter().filter(|it| it.id == file.id).collect();
    let body = match (file.id.owner, transfers.first()) {
        (Some(_), Some(transfer)) => received(t, file, transfer, snapshot),
        (None, Some(_)) => sent(t, file, &transfers, snapshot),
        // Acabou de ser oferecido.
        (_, None) => caption(t.files.waiting).into(),
    };
    column![head.spacing(8).align_y(Center), body].spacing(8).into()
}

/// A própria imagem. Clicar amplia.
fn picture<'a>(
    t: &'a Texts,
    file: &'a FileCard,
    handle: &Handle,
    (width, height): (u32, u32),
    snapshot: &'a Snapshot,
) -> Element<'a, Message> {
    #[allow(clippy::cast_precision_loss)]
    let shape = height as f32 / width.max(1) as f32;
    // As muito altas são cortadas no cartão, e inteiras ao ampliar.
    let tall = (WIDTH * shape).clamp(40.0, TALLEST);
    let image = image::Image::new(handle.clone())
        .width(Fill)
        .height(tall)
        .content_fit(if WIDTH * shape > TALLEST { ContentFit::Cover } else { ContentFit::Contain })
        .border_radius(theme::SMALL_RADIUS);
    let open = send(ChatMessage::Enlarge(Some(file.id)));
    let image = toggle(
        mouse_area(image).on_press(open.clone()).interaction(mouse::Interaction::Pointer),
        open,
    );
    let name = caption(widgets::shorten(&file.name, 20)).wrapping(text::Wrapping::None);
    let below = match file.id.owner {
        Some(_) => {
            let save = small(t.files.save, Kind::Secondary, theme::SMALL)
                .on_press(send(ChatMessage::Accept(file.id)));
            row![name, space::horizontal(), save].align_y(Center).into()
        }
        None => {
            let mine = snapshot.transfers.iter().filter(|it| it.id == file.id);
            let mine: Vec<_> = mine.collect();
            let kept = mine.iter().filter(|it| it.state == TransferState::Kept).count();
            // Depois que todos receberam, sobra só a imagem.
            if kept == mine.len() {
                Element::from(name)
            } else {
                column![name, sent(t, file, &mine, snapshot)].spacing(6).into()
            }
        }
    };
    column![image, below].spacing(6).into()
}

/// A imagem inteira, por cima de tudo. Clicar volta.
pub fn enlarged<'a>(handle: &Handle) -> Element<'a, Message> {
    let image = image::Image::new(handle.clone()).content_fit(ContentFit::ScaleDown);
    let close = send(ChatMessage::Enlarge(None));
    let back = mouse_area(container(image).center(Fill).padding(24).style(theme::veil));
    let back = back.on_press(close.clone()).interaction(mouse::Interaction::Pointer);
    toggle(opaque(back), close)
}

fn stop(t: &Texts, id: FileId) -> Element<'_, Message> {
    small(t.actions.cancel, Kind::Secondary, theme::SMALL)
        .on_press(send(ChatMessage::Stop(id)))
        .into()
}

/// Pausar, ou continuar o que eu pausei.
fn hold(t: &Texts, id: FileId, is_held: bool) -> Element<'_, Message> {
    let label = if is_held { t.files.resume } else { t.files.pause };
    small(label, Kind::Secondary, theme::SMALL)
        .on_press(send(ChatMessage::Hold(id, !is_held)))
        .into()
}

#[allow(clippy::cast_precision_loss)]
fn fraction(done: u64, size: u64) -> f32 {
    if size == 0 { 1.0 } else { (done as f64 / size as f64) as f32 }
}

fn bar<'a>(done: u64, size: u64) -> Element<'a, Message> {
    progress_bar(0.0..=1.0, fraction(done, size)).girth(6).style(theme::meter).into()
}

fn explain(t: &Texts, trouble: &FileTrouble) -> String {
    match trouble {
        FileTrouble::NoSpace => t.files.no_space.to_owned(),
        FileTrouble::Changed => t.files.changed.to_owned(),
        FileTrouble::Unreadable(reason) => (t.files.unreadable)(reason),
        FileTrouble::Unwritable(reason) => (t.files.unwritable)(reason),
    }
}

fn received<'a>(
    t: &'a Texts,
    file: &'a FileCard,
    transfer: &'a Transfer,
    snapshot: &'a Snapshot,
) -> Element<'a, Message> {
    let f = &t.files;
    let id = file.id;
    let person = snapshot.people.iter().find(|person| person.id == transfer.peer);
    match &transfer.state {
        // Uma imagem já está a caminho.
        TransferState::Offered if file.picture.is_some() => caption(f.waiting).into(),
        TransferState::Offered => {
            let warning = is_program(&file.name)
                .then(|| caption(f.program).style(theme::tinted(|c| c.warning)));
            let buttons = row![
                small(t.room.refuse, Kind::Secondary, theme::SMALL)
                    .on_press(send(ChatMessage::Stop(id))),
                space::horizontal(),
                small(f.accept, Kind::Primary, ACCEPT).on_press(send(ChatMessage::Accept(id))),
            ];
            column![].push(warning).push(buttons).spacing(8).into()
        }
        TransferState::Running | TransferState::Paused { .. } => {
            let progress = (f.progress)(&size(transfer.done, t), &size(file.size, t));
            let status = match &transfer.state {
                TransferState::Paused { by_me: true } => f.paused.to_owned(),
                TransferState::Paused { by_me: false } => (f.paused_by)(&file.from),
                _ if person.is_none_or(|person| !person.connected) => f.reconnecting.to_owned(),
                _ => progress,
            };
            let held = transfer.state == TransferState::Paused { by_me: true };
            let buttons = row![stop(t, id), space::horizontal(), hold(t, id, held)];
            column![bar(transfer.done, file.size), caption(status), buttons].spacing(8).into()
        }
        TransferState::Kept => {
            let show = transfer.path.as_ref().map(|path| {
                small(f.show, Kind::Secondary, theme::MEDIUM)
                    .on_press(send(ChatMessage::Reveal(path.clone())))
            });
            row![caption(f.kept).style(theme::tinted(|c| c.success)), space::horizontal()]
                .push(show)
                .align_y(Center)
                .into()
        }
        TransferState::Refused => caption(f.you_refused).into(),
        TransferState::Cancelled => caption(f.cancelled).into(),
        TransferState::Failed(trouble) => {
            caption(explain(t, trouble)).style(theme::tinted(|c| c.danger)).into()
        }
    }
}

/// Uma linha por pessoa: cada uma aceita e recebe no próprio ritmo.
fn sent<'a>(
    t: &'a Texts,
    file: &'a FileCard,
    transfers: &[&'a Transfer],
    snapshot: &'a Snapshot,
) -> Element<'a, Message> {
    let f = &t.files;
    let mut lines = column![].spacing(4);
    for transfer in transfers {
        let name = snapshot.people.iter().find(|person| person.id == transfer.peer);
        let name = name.map_or("…".to_owned(), |person| widgets::shorten(&person.name, 16));
        let status = match &transfer.state {
            TransferState::Offered => f.waiting.to_owned(),
            TransferState::Running => {
                format!("{:.0}%", fraction(transfer.done, file.size) * 100.0)
            }
            TransferState::Paused { .. } => f.paused.to_owned(),
            TransferState::Kept => f.received.to_owned(),
            TransferState::Refused => f.refused.to_owned(),
            TransferState::Cancelled => f.cancelled.to_owned(),
            TransferState::Failed(_) => f.failed.to_owned(),
        };
        let status = caption(status);
        let status = match &transfer.state {
            TransferState::Kept => status.style(theme::tinted(|c| c.success)),
            TransferState::Failed(_) => status.style(theme::tinted(|c| c.danger)),
            _ => status,
        };
        lines = lines.push(row![caption(name), space::horizontal(), status]);
        if matches!(transfer.state, TransferState::Running | TransferState::Paused { .. }) {
            lines = lines.push(bar(transfer.done, file.size));
        }
    }
    // O arquivo de origem sumiu ou não dá para ler: vale para todos.
    let trouble = transfers.iter().find_map(|transfer| match &transfer.state {
        TransferState::Failed(trouble @ (FileTrouble::Unreadable(_) | FileTrouble::Changed)) => {
            Some(caption(explain(t, trouble)).style(theme::tinted(|c| c.danger)))
        }
        _ => None,
    });
    let is_running = |transfer: &&&Transfer| {
        matches!(transfer.state, TransferState::Running | TransferState::Paused { .. })
    };
    let held = transfers.iter().any(|it| it.state == TransferState::Paused { by_me: true });
    let pause = transfers.iter().find(is_running).map(|_| hold(t, file.id, held));
    let is_open = transfers.iter().any(|it| {
        matches!(
            it.state,
            TransferState::Offered | TransferState::Running | TransferState::Paused { .. }
        )
    });
    let buttons = is_open.then(|| row![stop(t, file.id), space::horizontal()].push(pause));
    column![lines].push(trouble).push(buttons).spacing(8).into()
}

#[cfg(test)]
mod tests {
    use bandolargo_i18n::Language;

    use super::size;

    #[test]
    fn sizes_read_naturally() {
        let (pt, en) = (Language::PortugueseBrazil.texts(), Language::English.texts());
        assert_eq!(size(0, pt), "0 B");
        assert_eq!(size(1536, pt), "2 KB");
        assert_eq!(size(50_541_363, pt), "48,2 MB");
        assert_eq!(size(50_541_363, en), "48.2 MB");
        assert_eq!(size(1024 * 1024 * 1024 - 1, en), "1.0 GB");
    }
}
