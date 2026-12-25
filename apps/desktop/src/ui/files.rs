//! Cartão de um arquivo no chat: imagem, vídeo ou o andamento.

use bandolargo_i18n::Texts;
use bandolargo_network::{FileId, FileTrouble, Snapshot, Transfer, TransferState, is_program};
use bandolargo_video::{PLAYS_FILMS, Playback};
use iced::widget::image::{self, Handle};
use iced::widget::{
    column, container, mouse_area, opaque, progress_bar, responsive, row, space, text,
};
use iced::{Center, ContentFit, Element, Fill, mouse};

use super::cover::{Bar, Cover, cover};
use super::hint::{self, hint};
use super::icons::{self, Icon};
use super::menu::{self, Item, Target};
use super::reach::toggle;
use super::screen::View;
use super::theme::{self, Kind};
use super::widgets::{caption, small};
use super::{fonts, widgets};
use crate::app::{HUB, Message};
use crate::chat::{Chat, ChatMessage, FileCard};
use crate::film::{Showing, clock, length_in};
use crate::pictures::Picture;
use crate::stickers::is_sticker;

/// Espaço do cartão, e o máximo que uma imagem ocupa da conversa.
pub const WIDTH: f32 = 246.0;
pub const TALLEST: f32 = 280.0;

/// Lado de um sticker na conversa.
const STICKER: f32 = 148.0;

/// Entre as imagens de um grupo.
const CELL_GAP: f32 = 4.0;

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

/// O que o cartão precisa saber além do próprio arquivo.
#[derive(Clone, Copy)]
pub struct Files<'a> {
    pub t: &'a Texts,
    pub chat: &'a Chat,
    pub snapshot: &'a Snapshot,
    pub showing: Option<&'a Showing>,
    /// O máximo que cada um ocupa.
    pub width: f32,
}

impl<'a> Files<'a> {
    fn tallest(self) -> f32 {
        self.width * TALLEST / WIDTH
    }

    pub fn card(self, file: &'a FileCard) -> Element<'a, Message> {
        let content = self.content(file);
        if self.options(file).is_empty() {
            content
        } else {
            menu::spot(content, Target::File(file.id))
        }
    }

    /// Tudo o que foi em uma mensagem. Duas imagens ou mais ficam lado a lado.
    pub fn cards(self, files: &'a [FileCard]) -> Element<'a, Message> {
        let pictures: Vec<_> = files.iter().filter(|file| file.picture.is_some()).collect();
        if pictures.len() < 2 {
            return column(files.iter().map(|file| self.card(file))).spacing(10).into();
        }
        let others = files.iter().filter(|file| file.picture.is_none());
        // Com um número ímpar, a primeira ocupa a linha inteira.
        let (first, pairs) = pictures.split_at(pictures.len() % 2);
        let mut grid = column![].spacing(CELL_GAP);
        for file in first {
            grid = grid.push(self.cell(file, self.width * 0.6));
        }
        for pair in pairs.chunks(2) {
            let cells = pair.iter().map(|file| self.cell(file, (self.width - CELL_GAP) / 2.0));
            grid = grid.push(row(cells).spacing(CELL_GAP));
        }
        column![grid]
            .push(self.waiting_for(&pictures))
            .extend(others.map(|file| self.card(file)))
            .spacing(8)
            .into()
    }

    /// Uma imagem de um grupo, cortada para caber. Clicar mostra inteira.
    pub fn cell(self, file: &'a FileCard, height: f32) -> Element<'a, Message> {
        let content: Element<'a, Message> =
            if let Some((handle, _)) = file.picture.as_ref().and_then(Picture::now) {
                let image = image::Image::new(handle.clone())
                    .width(Fill)
                    .height(height)
                    .content_fit(ContentFit::Cover)
                    .border_radius(theme::SMALL_RADIUS);
                let open = send(ChatMessage::Enlarge(Some(file.id)));
                let save = send(ChatMessage::Accept(file.id));
                toggle(cover(image, open.clone()).corner(Icon::Download, save), open)
            } else {
                let transfer = file.arrival(self.snapshot);
                let words = match transfer.map(|transfer| &transfer.state) {
                    Some(TransferState::Failed(_)) => self.t.files.failed.to_owned(),
                    Some(TransferState::Cancelled | TransferState::Refused) => {
                        self.t.files.cancelled.to_owned()
                    }
                    Some(TransferState::Running) => {
                        let done = transfer.map_or(0, |transfer| transfer.done);
                        format!("{:.0}%", fraction(done, file.size) * 100.0)
                    }
                    _ => self.t.files.loading.to_owned(),
                };
                container(caption(words)).center_x(Fill).center_y(height).style(theme::inset).into()
            };
        if self.options(file).is_empty() {
            content
        } else {
            menu::spot(content, Target::File(file.id))
        }
    }

    /// Embaixo das minhas imagens, quanto falta para cada pessoa.
    fn waiting_for(self, files: &[&'a FileCard]) -> Option<Element<'a, Message>> {
        let mine: Vec<_> = files.iter().filter(|file| file.id.owner.is_none()).collect();
        let whole: u64 = mine.iter().map(|file| file.size).sum();
        let mut lines = column![].spacing(4);
        let mut has_any = false;
        for person in &self.snapshot.people {
            let theirs = |transfer: &&Transfer| {
                transfer.peer == person.id && mine.iter().any(|file| file.id == transfer.id)
            };
            let all: Vec<_> = self.snapshot.transfers.iter().filter(theirs).collect();
            if all.iter().all(|transfer| transfer.state == TransferState::Kept) {
                continue;
            }
            has_any = true;
            let is_open = |transfer: &&Transfer| {
                matches!(
                    transfer.state,
                    TransferState::Offered | TransferState::Running | TransferState::Paused { .. }
                )
            };
            let status = if all.iter().any(is_open) {
                let done = all.iter().map(|transfer| transfer.done).sum();
                caption(format!("{:.0}%", fraction(done, whole) * 100.0))
            } else {
                caption(self.t.files.failed).style(theme::tinted(|c| c.danger))
            };
            let name = caption(widgets::shorten(&person.name, 16));
            lines = lines.push(row![name, space::horizontal(), status]);
        }
        has_any.then(|| lines.into())
    }

    fn content(self, file: &'a FileCard) -> Element<'a, Message> {
        let (t, snapshot) = (self.t, self.snapshot);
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
        if is_sticker(&file.name)
            && let Some((handle, _)) = file.picture.as_ref().and_then(Picture::now)
        {
            return self.sticker(file, handle);
        }
        if let Some((handle, size)) = file.picture.as_ref().and_then(Picture::now) {
            return self.picture(file, handle, size);
        }
        if file.is_film() && self.can_play(file) {
            return self.film(file);
        }
        if file.is_audio() && self.can_play(file) {
            return self.audio(file);
        }
        // Do registro, que não diz o que foi feito dele.
        if file.is_old() {
            return head.spacing(8).align_y(Center).into();
        }
        let transfers: Vec<_> = snapshot.transfers.iter().filter(|it| it.id == file.id).collect();
        // Em um servidor não há a quem recusar: ele fica lá até alguém querer.
        let is_offered = transfers.first().is_some_and(|it| it.state == TransferState::Offered);
        if file.id.owner == Some(HUB) && is_offered {
            let get = super::hubs::tool(Icon::Download, Kind::Secondary)
                .on_press(send(ChatMessage::Accept(file.id)));
            let get = hint(get, t.files.save, hint::Side::Above);
            let warning = is_program(&file.name)
                .then(|| caption(t.files.program).style(theme::tinted(|c| c.warning)));
            let line = row![head.spacing(8).align_y(Center), get].spacing(8).align_y(Center);
            return column![line].push(warning).spacing(8).into();
        }
        let body = match (file.id.owner, transfers.first()) {
            (Some(_), Some(transfer)) => received(t, file, transfer, snapshot),
            (None, Some(_)) => sent(t, file, &transfers, snapshot),
            // De uma ligação que já acabou.
            (Some(_), None) if file.is_past() => {
                caption(if file.mine.is_some() { t.files.kept } else { t.files.cancelled }).into()
            }
            // Acabou de ser oferecido.
            (_, None) => caption(t.files.waiting).into(),
        };
        column![head.spacing(8).align_y(Center), body].spacing(8).into()
    }

    /// O que dá para fazer com o arquivo, no botão direito.
    pub fn options(self, file: &'a FileCard) -> Vec<Item<'a>> {
        let f = &self.t.files;
        let id = file.id;
        let action = |label, message| Item::Action(label, send(message));
        let here = file.here(self.snapshot);
        let state = file.arrival(self.snapshot).map(|transfer| &transfer.state);
        let mut items = Vec::new();
        if here.is_some() && is_sticker(&file.name) {
            items.push(action(f.sticker_keep, ChatMessage::KeepSticker(id)));
        }
        let plays = (file.is_film() && PLAYS_FILMS) || file.is_audio();
        if plays {
            let volume = self.chat.volume.0;
            let label = if file.is_audio() { f.audio_volume } else { f.film_volume };
            items.push(Item::Slider(widgets::volume(label, volume, 100, |percent| {
                send(ChatMessage::Volume(percent))
            })));
        }
        if here.is_some() {
            let label = match (&file.picture, file.is_film()) {
                (Some(_), _) => f.copy_picture,
                (None, true) => f.copy_film,
                (None, false) => f.copy_file,
            };
            items.push(action(label, ChatMessage::CopyFile(id)));
        }
        if can_save(file, state) {
            items.push(action(f.save, ChatMessage::Accept(id)));
        }
        if let Some(path) = here.filter(|_| !file.passing) {
            items.push(action(f.show, ChatMessage::Reveal(path.to_owned())));
        }
        if file.is_film() && here.is_some() {
            items.push(action(f.outside, ChatMessage::OpenOutside(id)));
        }
        let is_offered = state == Some(&TransferState::Offered) && id.owner != Some(HUB);
        if file.is_film() && is_offered {
            items.push(Item::Danger(self.t.room.refuse, send(ChatMessage::Stop(id))));
        }
        items
    }

    /// Está aqui, está vindo ou dá para pedir.
    fn can_play(self, file: &FileCard) -> bool {
        file.mine.is_some()
            || !file.is_past()
                && file.arrival(self.snapshot).is_none_or(|transfer| {
                    !matches!(
                        transfer.state,
                        TransferState::Refused
                            | TransferState::Cancelled
                            | TransferState::Failed(_)
                    )
                })
    }

    /// A própria imagem. Clicar amplia.
    fn picture(
        self,
        file: &'a FileCard,
        handle: &Handle,
        (width, height): (u32, u32),
    ) -> Element<'a, Message> {
        let (shape, tall) = shape(self.width, (width, height));
        let fit = if self.width * shape > self.tallest() {
            ContentFit::Cover
        } else {
            ContentFit::Contain
        };
        let image = image::Image::new(handle.clone())
            .width(Fill)
            .height(tall)
            .content_fit(fit)
            .border_radius(theme::SMALL_RADIUS);
        let open = send(ChatMessage::Enlarge(Some(file.id)));
        let image =
            cover(image, open.clone()).corner(Icon::Download, send(ChatMessage::Accept(file.id)));
        let name = caption(widgets::shorten(&file.name, 34)).wrapping(text::Wrapping::None);
        column![toggle(image, open), self.below(file, name.into())].spacing(6).into()
    }

    /// Pequeno e sem moldura. Clicar mostra o que dá para fazer com ele.
    fn sticker(self, file: &'a FileCard, handle: &Handle) -> Element<'a, Message> {
        let image = image::Image::new(handle.clone()).width(STICKER).height(STICKER);
        let image = image.content_fit(ContentFit::Contain);
        let image = mouse_area(image).interaction(mouse::Interaction::Pointer);
        let image = menu::opener(image, Target::File(file.id));
        self.below(file, image)
    }

    /// Embaixo do que eu mandei, quem ainda não recebeu.
    fn below(self, file: &'a FileCard, name: Element<'a, Message>) -> Element<'a, Message> {
        if file.id.owner.is_some() {
            return name;
        }
        let mine: Vec<_> = self.snapshot.transfers.iter().filter(|it| it.id == file.id).collect();
        // Depois que todos receberam, sobra só a imagem.
        if mine.iter().all(|it| it.state == TransferState::Kept) {
            name
        } else {
            column![name, sent(self.t, file, &mine, self.snapshot)].spacing(6).into()
        }
    }

    /// O vídeo, tocando ou à espera do clique.
    fn film(self, file: &'a FileCard) -> Element<'a, Message> {
        let f = &self.t.files;
        let showing = self.showing.filter(|showing| showing.id == file.id);
        let state = showing.map(Showing::state);
        let size = state.as_ref().and_then(|state| state.size);
        let tall = size.map_or(self.width * 9.0 / 16.0, |size| shape(self.width, size).1);
        let is_enlarged = self.chat.enlarged == Some(file.id);
        let picture = match (showing, size) {
            // Ampliado, ele já está à vista.
            (Some(showing), Some(_)) if !is_enlarged => {
                showing.screen().map_or_else(|| space().into(), |it| View::new(it.clone()).view())
            }
            _ => space().into(),
        };
        let picture = container(picture).width(Fill).height(tall).clip(true).style(theme::film);
        let play = send(ChatMessage::Play(file.id));
        let film = self.controls(file, picture.into(), state.as_ref());
        let film = match size {
            Some(_) => film.corner(Icon::Expand, send(ChatMessage::Enlarge(Some(file.id)))),
            None => film,
        };
        let name = caption(widgets::shorten(&file.name, 24)).wrapping(text::Wrapping::None);
        let name = row![name, space::horizontal(), caption(self::size(file.size, self.t))];
        let trouble = state.and_then(|state| state.trouble).map(|_| {
            let outside = file.here(self.snapshot).map(|_| {
                small(f.outside, Kind::Secondary, 0.0)
                    .width(Fill)
                    .on_press(send(ChatMessage::OpenOutside(file.id)))
            });
            let words = caption(f.no_film).style(theme::tinted(|c| c.warning));
            column![words].push(outside).spacing(6)
        });
        let transfer = file.arrival(self.snapshot).filter(|transfer| match transfer.state {
            TransferState::Offered => false,
            TransferState::Kept => !file.passing,
            _ => true,
        });
        let transfer = transfer.map(|transfer| received(self.t, file, transfer, self.snapshot));
        column![toggle(film, play), self.below(file, name.into())]
            .push(trouble)
            .push(transfer)
            .spacing(6)
            .into()
    }

    /// Uma mensagem de voz: tocar, onde está e quanto dura.
    fn audio(self, file: &'a FileCard) -> Element<'a, Message> {
        let showing = self.showing.filter(|showing| showing.id == file.id);
        let state = showing.map(Showing::state);
        let is_playing = state.as_ref().is_some_and(|state| !state.paused);
        let is_loading = self.chat.wanted == Some(file.id);
        let icon = if is_playing { Icon::Pause } else { Icon::Play };
        let play =
            super::hubs::tool(icon, Kind::Secondary).on_press(send(ChatMessage::Play(file.id)));
        let length = state.as_ref().map(|state| state.length).or_else(|| length_in(&file.name));
        let part = state.as_ref().map_or(0.0, |state| {
            state.position.as_secs_f32() / state.length.as_secs_f32().max(0.001)
        });
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let now = (part * 1000.0) as u16;
        let bar = widgets::slide(0..=1000_u16, now.min(1000), 1, |now| {
            send(ChatMessage::GoTo(f32::from(now) / 1000.0))
        });
        let words = match (state, length) {
            _ if is_loading => self.t.files.loading.to_owned(),
            (Some(state), _) => format!("{} / {}", clock(state.position), clock(state.length)),
            (None, Some(length)) => clock(length),
            (None, None) => size(file.size, self.t),
        };
        let line = row![play, container(bar).width(Fill), caption(words)];
        let line = line.spacing(10).align_y(Center);
        let card = container(line).padding([6, 10]).width(Fill).max_width(WIDTH);
        let card: Element<'a, Message> = card.style(theme::inset).into();
        // Até todos receberem, quanto falta.
        let is_mine = file.id.owner.is_none();
        let name = is_mine.then(|| self.below(file, space().into()));
        column![card].push(name).spacing(4).into()
    }

    /// Os botões por cima do vídeo, no cartão e ampliado.
    fn controls(
        self,
        file: &'a FileCard,
        picture: Element<'a, Message>,
        state: Option<&Playback>,
    ) -> Cover<'a, Message> {
        let mut film = cover(picture, send(ChatMessage::Play(file.id)));
        let transfer = file.arrival(self.snapshot).map(|transfer| &transfer.state);
        if can_save(file, transfer) {
            film = film.corner(Icon::Download, send(ChatMessage::Accept(file.id)));
        }
        let open = state.filter(|state| state.size.is_some() && state.trouble.is_none());
        let is_opening = state.is_some_and(|state| state.size.is_none() && state.trouble.is_none());
        let is_waiting = open.is_some_and(|state| state.waiting && !state.paused);
        let is_loading = is_opening || is_waiting || self.chat.wanted == Some(file.id);
        let bar = open.map(|state| Bar {
            part: state.position.as_secs_f32() / state.length.as_secs_f32().max(0.001),
            label: format!("{} / {}", clock(state.position), clock(state.length)),
            on_seek: Box::new(|part| send(ChatMessage::GoTo(part))),
        });
        let is_playing = open.is_some_and(|state| !state.paused);
        let icon = if is_playing { Icon::Pause } else { Icon::Play };
        film.middle(icon, !is_playing).note(is_loading.then_some(self.t.files.loading)).bar(bar)
    }

    /// A imagem ou o vídeo por cima de tudo. Clicar fora volta.
    pub fn enlarged(self, id: FileId) -> Option<Element<'a, Message>> {
        let file = self.chat.file(id)?;
        if let Some((handle, _)) = file.picture.as_ref().and_then(Picture::now) {
            let image = image::Image::new(handle.clone()).content_fit(ContentFit::ScaleDown);
            return Some(over(file, image.into()));
        }
        let showing = self.showing.filter(|showing| showing.id == file.id)?;
        let state = showing.state();
        let (width, height) = state.size?;
        let screen = showing.screen()?;
        let film = responsive(move |space| {
            #[allow(clippy::cast_precision_loss)]
            let shape = height as f32 / width.max(1) as f32;
            let wide = space.width.min(space.height / shape);
            let picture = View::new(screen.clone()).view();
            let picture = container(picture).width(wide).height(wide * shape);
            let film = self.controls(file, picture.into(), Some(&state));
            let film = film.first(Icon::Close, send(ChatMessage::Enlarge(None)));
            container(film).center(Fill).into()
        });
        Some(over(file, film.into()))
    }
}

/// Já não está na pasta escolhida, e dá para salvar.
fn can_save(file: &FileCard, state: Option<&TransferState>) -> bool {
    match state {
        None => file.mine.is_some(),
        Some(TransferState::Offered) => true,
        Some(TransferState::Kept | TransferState::Running | TransferState::Paused { .. }) => {
            file.passing
        }
        Some(_) => false,
    }
}

/// Altura em relação à largura, e quanto ocupa no cartão. As muito altas são cortadas.
#[allow(clippy::cast_precision_loss)]
fn shape(room: f32, (width, height): (u32, u32)) -> (f32, f32) {
    let shape = height as f32 / width.max(1) as f32;
    (shape, (room * shape).clamp(40.0, room * TALLEST / WIDTH))
}

fn over<'a>(file: &FileCard, content: Element<'a, Message>) -> Element<'a, Message> {
    let close = send(ChatMessage::Enlarge(None));
    let content = container(super::motion::grow(content)).center(Fill).padding(24);
    let back = mouse_area(super::motion::dim(content));
    let back = back.on_press(close.clone()).interaction(mouse::Interaction::Pointer);
    menu::spot(toggle(opaque(back), close), Target::File(file.id))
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
        // De quem ainda não conheço: aparece quando a pessoa quiser.
        TransferState::Offered if file.is_held(snapshot) => {
            let show = small(f.see, Kind::Primary, ACCEPT).on_press(send(ChatMessage::Show(id)));
            row![
                small(t.room.refuse, Kind::Secondary, theme::SMALL)
                    .on_press(send(ChatMessage::Stop(id))),
                space::horizontal(),
                hint(show, f.see_hint, hint::Side::Above),
            ]
            .into()
        }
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
                _ if transfer.peer != HUB && person.is_none_or(|person| !person.connected) => {
                    f.reconnecting.to_owned()
                }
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
