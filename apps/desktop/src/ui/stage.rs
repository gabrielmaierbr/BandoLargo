//! Palco com telas: mosaico, uma em destaque e tela cheia.

use std::sync::Arc;

use bandolargo_i18n::Texts;
use bandolargo_network::{Feed, PeerId, Snapshot, Stream};
use bandolargo_video::{Screen, Stats};
use iced::widget::image::{self, Handle};
use iced::widget::{column, container, mouse_area, responsive, row, slider, space, stack, text};
use iced::{Center, ContentFit, Element, Fill, Padding, Size};

use super::button::button;
use super::icons::{self, Icon};
use super::reach::{reach, step, toggle};
use super::theme::{self, Kind};
use super::widgets::{action, avatar, caption, small};
use super::{fonts, screen};
use crate::app::Message;

const GAP: f32 = 12.0;
/// Nome e qualidade embaixo de cada tela.
const FOOTER: f32 = 34.0;
/// Pessoas embaixo das telas, quando sobra altura.
const STRIP: f32 = 52.0;
const STRIP_GAP: f32 = 8.0;
const ROOM_FOR_STRIP: f32 = 330.0;
const TOOLBAR: f32 = 40.0;
/// Largura da câmera na linha das pessoas.
const FACE: f32 = 56.0;

/// De quem é a tela.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    Me,
    Peer(PeerId),
    /// A câmera desta pessoa, só quando está em destaque.
    Camera(PeerId),
}

#[derive(Debug, Clone)]
pub enum StageMessage {
    /// Destaca uma tela, ou volta ao mosaico.
    Focus(Option<Owner>),
    Watch(Feed, PeerId, bool),
    FullScreen(bool),
    Volume(PeerId, f32),
    /// O mouse andou na tela cheia.
    Moved,
}

/// Câmera à vista. Sem `id`, a minha.
#[derive(Clone)]
pub struct Face {
    pub id: Option<PeerId>,
    pub screen: Arc<Screen>,
}

impl Face {
    /// Preenche o espaço. A minha aparece como em um espelho.
    pub fn view<'a>(&self) -> Element<'a, Message> {
        let view = screen::View::new(self.screen.clone()).filling();
        if self.id.is_none() { view.mirrored() } else { view }.view()
    }
}

/// A câmera desta pessoa, se já houver imagem.
pub fn face_of(faces: &[Face], id: Option<PeerId>) -> Option<&Face> {
    faces.iter().find(|face| face.id == id && face.screen.latest().is_some())
}

/// Uma tela no palco.
#[derive(Clone)]
pub struct Tile {
    pub owner: Owner,
    pub name: String,
    pub stream: Stream,
    /// `None` quando não estou assistindo.
    pub screen: Option<Arc<Screen>>,
    /// Imagem parada da minha tela.
    pub picture: Option<Handle>,
    /// Quantas pessoas assistem à minha.
    pub viewers: usize,
    /// A minha saiu menor que o escolhido, para a conexão acompanhar.
    pub reduced: bool,
    pub volume: f32,
}

impl Tile {
    /// Resolução e taxa. Com medidas, a taxa de verdade e o atraso.
    fn quality(&self, stats: Option<Stats>) -> String {
        let lines = self.stream.size.1;
        match stats.filter(|stats| stats.fps > 0.0) {
            Some(stats) => {
                // Pode estar chegando menor que o anunciado, conforme a conexão.
                let lines = stats.size.1;
                let delay = stats.delay.as_millis();
                format!("{lines}p · {:.0} FPS · {delay} ms", stats.fps)
            }
            None => format!("{lines}p · {} FPS", self.stream.fps),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Stage<'a> {
    pub t: &'a Texts,
    pub nickname: &'a str,
    pub snapshot: &'a Snapshot,
    pub speaking: &'a [PeerId],
    pub am_speaking: bool,
    pub tiles: &'a [Tile],
    pub focus: Option<Owner>,
    pub faces: &'a [Face],
}

impl<'a> Stage<'a> {
    fn focused(self) -> Option<&'a Tile> {
        self.tiles.iter().find(|tile| Some(tile.owner) == self.focus)
    }

    pub fn view(self) -> Element<'a, Message> {
        responsive(move |size| {
            let has_strip = size.height > ROOM_FOR_STRIP;
            let strip = if has_strip { STRIP + GAP } else { 0.0 };
            let focused = self.focused();
            let bar = if focused.is_some() { TOOLBAR + GAP } else { 0.0 };
            let area = Size::new(size.width - 32.0, size.height - 24.0 - strip - bar);
            let screens: Element<'_, Message> = match focused {
                Some(tile) => self.tile(tile, tile_size(1, area), true),
                None => {
                    let each = tile_size(self.tiles.len(), area);
                    let tiles = self.tiles.iter().map(|tile| self.tile(tile, each, false));
                    row(tiles).spacing(GAP).wrap().vertical_spacing(GAP).align_x(Center).into()
                }
            };
            column![]
                .push(focused.map(|tile| self.toolbar(tile)))
                .push(container(screens).center(Fill))
                .push(has_strip.then(|| self.strip(size.width - 32.0)))
                .spacing(GAP)
                .padding([12, 16])
                .into()
        })
        .into()
    }

    fn title(self, tile: &Tile) -> String {
        match tile.owner {
            Owner::Me => self.t.share.my_screen.to_owned(),
            Owner::Peer(_) => (self.t.share.their_screen)(&tile.name),
            Owner::Camera(_) => (self.t.camera.theirs)(&tile.name),
        }
    }

    fn toolbar(self, tile: &'a Tile) -> Element<'a, Message> {
        let t = &self.t.share;
        let send = Message::Stage;
        let back = small(t.mosaic, Kind::Secondary, theme::LARGE)
            .on_press(send(StageMessage::Focus(None)));
        let mut bar = row![back, space::horizontal()].spacing(8).align_y(Center);
        if let Owner::Peer(id) = tile.owner {
            if tile.stream.has_sound && tile.screen.is_some() {
                bar = bar.push(self.volume(id, tile.volume));
            }
            bar = bar.push(
                small(t.unwatch, Kind::Secondary, theme::MEDIUM)
                    .on_press(send(StageMessage::Watch(Feed::Screen, id, false))),
            );
        }
        if let Owner::Camera(id) = tile.owner {
            bar = bar.push(
                small(self.t.camera.hide, Kind::Secondary, theme::MEDIUM)
                    .on_press(send(StageMessage::Watch(Feed::Camera, id, false))),
            );
        }
        if tile.owner != Owner::Me {
            let full = tile.screen.is_some().then_some(send(StageMessage::FullScreen(true)));
            bar = bar.push(small(t.full, Kind::Secondary, theme::MEDIUM).on_press_maybe(full));
        }
        container(bar).center_y(TOOLBAR).into()
    }

    fn volume(self, id: PeerId, volume: f32) -> Element<'a, Message> {
        let send = move |volume| Message::Stage(StageMessage::Volume(id, volume));
        row![
            icons::icon(Icon::Sound, 18.0, |c| c.secondary),
            reach(
                slider(0.0..=1.0, volume, send).step(0.01_f32).width(110).style(theme::slide),
                move |press| step(volume, press, 0.05, (0.0, 1.0))
                    .map(|volume| send(volume as f32)),
            ),
            container(caption(format!("{:.0}%", volume * 100.0))).width(38),
        ]
        .spacing(8)
        .align_y(Center)
        .into()
    }

    fn tile(self, tile: &'a Tile, size: Size, is_focused: bool) -> Element<'a, Message> {
        let t = &self.t.share;
        let stats = tile.screen.as_ref().map(|screen| screen.stats());
        let is_mine = tile.owner == Owner::Me;
        let picture: Element<'_, Message> = match (&tile.screen, tile.owner) {
            (_, Owner::Me) => self.mine(tile, size),
            (Some(shown), _) => {
                let state = match (shown.failure(), shown.latest()) {
                    (Some(reason), None) => Some((t.cannot_show)(&reason)),
                    (None, None) => Some(t.waiting.to_owned()),
                    _ => None,
                };
                let state = state.map(|state| {
                    container(text(state).size(13).color(iced::Color::WHITE)).center(Fill)
                });
                stack![screen::View::new(shown.clone()).view()].push(state).into()
            }
            (None, Owner::Camera(_)) => space().into(),
            (None, Owner::Peer(id)) => {
                let watch = action(t.watch, Kind::Secondary, theme::MEDIUM)
                    .on_press(Message::Stage(StageMessage::Watch(Feed::Screen, id, true)));
                container(watch).center(Fill).into()
            }
        };
        let picture = container(picture)
            .width(Fill)
            .height(Fill)
            .clip(true)
            .style(theme::plain(|_| iced::Color::BLACK));
        let name = self.title(tile);
        let detail = if is_mine {
            match tile.viewers {
                _ if tile.reduced && tile.viewers > 0 => (t.reduced)(&tile.quality(None)),
                0 => tile.quality(None),
                1 => t.one_watching.to_owned(),
                viewers => (t.watching)(&viewers.to_string()),
            }
        } else {
            tile.quality(stats.filter(|_| is_focused))
        };
        let words = row![
            container(text(name).size(13).font(fonts::SEMIBOLD).wrapping(text::Wrapping::None))
                .width(Fill)
                .clip(true),
        ]
        .push(tile.stream.has_sound.then(|| icons::icon(Icon::Sound, 14.0, |c| c.secondary)))
        .push(caption(detail).wrapping(text::Wrapping::None))
        .spacing(8)
        .align_y(Center);
        let words = container(words).padding([0, 10]).center_y(FOOTER);

        let focus = if is_focused { None } else { Some(tile.owner) };
        button(column![picture, words])
            .kind(Kind::Tile)
            .padding(5)
            .width(size.width)
            .height(size.height)
            .on_press(Message::Stage(StageMessage::Focus(focus)))
            .into()
    }

    /// A própria tela aparece parada: ao vivo, ela mostraria a si mesma sem fim.
    fn mine(self, tile: &'a Tile, size: Size) -> Element<'a, Message> {
        let picture = tile.picture.clone().map(|handle| {
            image::Image::new(handle)
                .width(Fill)
                .height(Fill)
                .content_fit(ContentFit::Contain)
                .opacity(if tile.viewers == 0 { 0.35_f32 } else { 1.0 })
        });
        let idle = (tile.viewers == 0 && size.height > 120.0).then(|| {
            let words = text(self.t.share.nobody_watching).size(14).center();
            container(words.color(iced::Color::WHITE)).padding(16).center(Fill)
        });
        stack![].push(picture).push(idle).width(Fill).height(Fill).into()
    }

    /// Quem está na sala, em uma linha.
    fn strip(self, width: f32) -> Element<'a, Message> {
        #[allow(clippy::cast_precision_loss)]
        let count = (self.snapshot.people.len() + 1) as f32;
        let each = ((width + STRIP_GAP) / count - STRIP_GAP).min(180.0);
        let me = (None, self.nickname, self.am_speaking, false, false);
        let others = self.snapshot.people.iter().map(|person| {
            let speaking = person.connected && self.speaking.contains(&person.id);
            (Some(person.id), person.name.as_str(), speaking, person.mic_muted, person.deafened)
        });
        let people = std::iter::once(me).chain(others).enumerate();
        let cards = people.map(|(index, (id, name, speaking, muted, deafened))| {
            let mark = if deafened {
                Some(icons::icon(Icon::HeadphonesOff, 14.0, |c| c.warning))
            } else {
                muted.then(|| icons::icon(Icon::MicOff, 14.0, |c| c.danger))
            };
            let name = text(name).size(13).font(fonts::SEMIBOLD).wrapping(text::Wrapping::None);
            let face = face_of(self.faces, id);
            let picture: Element<'_, Message> = match face {
                Some(face) => container(face.view()).width(FACE).height(36).clip(true).into(),
                None => avatar(name_of(self, index), index, 32.0, speaking),
            };
            let content = row![picture, container(name).width(Fill).clip(true)]
                .push(mark)
                .spacing(8)
                .align_y(Center);
            let card = container(content)
                .padding([0, 10])
                .center_y(STRIP)
                .width(each)
                .style(theme::tile(speaking));
            match id.filter(|_| face.is_some()) {
                Some(id) => {
                    let message = Message::Stage(StageMessage::Focus(Some(Owner::Camera(id))));
                    let area = mouse_area(card)
                        .on_press(message.clone())
                        .interaction(iced::mouse::Interaction::Pointer);
                    toggle(area, message)
                }
                None => card.into(),
            }
        });
        container(row(cards).spacing(STRIP_GAP)).center_x(Fill).into()
    }

    /// Só a imagem. Os controles aparecem quando o mouse anda.
    pub fn full_screen(self, controls: bool) -> Option<Element<'a, Message>> {
        let tile = self.focused()?;
        let shown = tile.screen.clone()?;
        let picture = container(screen::View::new(shown.clone()).view())
            .center(Fill)
            .style(theme::plain(|_| iced::Color::BLACK));
        let bar = controls.then(|| {
            let mut bar = row![
                text(self.title(tile)).size(14).font(fonts::BOLD),
                caption(tile.quality(Some(shown.stats()))),
                space::horizontal(),
            ]
            .spacing(12)
            .align_y(Center);
            if let Owner::Peer(id) = tile.owner
                && tile.stream.has_sound
            {
                bar = bar.push(self.volume(id, tile.volume));
            }
            let leave = small(self.t.share.leave_full, Kind::Secondary, theme::LARGE)
                .on_press(Message::Stage(StageMessage::FullScreen(false)));
            let bar = container(bar.push(leave)).padding([8, 14]).style(theme::panel);
            container(bar).padding(Padding::new(16.0)).align_bottom(Fill)
        });
        let all = stack![picture].push(bar);
        Some(mouse_area(all).on_move(|_| Message::Stage(StageMessage::Moved)).into())
    }
}

fn name_of(stage: Stage<'_>, index: usize) -> &str {
    match index.checked_sub(1) {
        Some(index) => &stage.snapshot.people[index].name,
        None => stage.nickname,
    }
}

/// Maior cartão em 16:9, com o rodapé, que deixa todas as telas à vista.
#[allow(clippy::cast_precision_loss)]
fn tile_size(count: usize, area: Size) -> Size {
    const SHAPE: f32 = 9.0 / 16.0;
    let count = count.max(1);
    let fit = |columns: usize| {
        let rows = count.div_ceil(columns);
        let by_width = (area.width - GAP * (columns - 1) as f32) / columns as f32;
        let by_height = (area.height - GAP * (rows - 1) as f32) / rows as f32 - FOOTER;
        by_width.min(by_height / SHAPE)
    };
    let width = (1..=count).map(fit).fold(120.0, f32::max).floor();
    Size::new(width, (width * SHAPE).floor() + FOOTER)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_screen_stays_in_sight() {
        for area in [Size::new(792.0, 190.0), Size::new(792.0, 260.0), Size::new(1232.0, 560.0)] {
            for count in 1..=4_usize {
                let tile = tile_size(count, area);
                let columns = ((area.width + GAP) / (tile.width + GAP)).floor();
                #[allow(clippy::cast_precision_loss)]
                let rows = (count as f32 / columns).ceil();
                assert!(tile.width <= area.width);
                let height = rows * tile.height + (rows - 1.0) * GAP;
                assert!(height <= area.height, "{count} em {area:?}: {tile:?}");
            }
        }
    }
}
