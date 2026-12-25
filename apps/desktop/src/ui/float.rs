//! Janela flutuante: fica por cima do jogo, com a tela de alguém ou quem está falando.

use std::sync::Arc;

use iced::widget::{column, container, mouse_area, row, space, stack, text};
use iced::window::Direction;
use iced::{Center, Element, Fill, Size};
use nekoyobu_network::Snapshot;
use nekoyobu_session::MuteState;
use nekoyobu_video::Screen;

use super::button::{button, mark};
use super::frame;
use super::icons::Icon;
use super::reach::behind;
use super::stage::{Face, Heard, Owner, Status, Tile, is_talking, voice_of};
use super::theme::{self, Kind, Voice};
use super::widgets::{avatar, shorten};
use super::{fonts, screen};
use crate::app::Message;
use crate::portraits::Portraits;

pub const USUAL: Size = Size::new(360.0, 203.0);
pub const SMALLEST: Size = Size::new(220.0, 124.0);
const CONTROL: f32 = 30.0;

#[derive(Debug, Clone, Copy)]
pub enum FloatMessage {
    /// Abre ou fecha.
    Toggle,
    Drag,
    Resize(Direction),
    /// O mouse entrou ou saiu.
    Hover(bool),
    /// Mostra a próxima tela ou câmera.
    Next,
    /// Traz a janela principal.
    Front,
}

#[derive(Clone, Copy)]
pub struct Float<'a> {
    pub nickname: &'a str,
    pub snapshot: &'a Snapshot,
    pub tiles: &'a [Tile],
    pub faces: &'a [Face],
    /// O que a pessoa escolheu ver.
    pub shows: Option<Owner>,
    pub heard: Heard<'a>,
    pub am_speaking: bool,
    pub mute: MuteState,
    pub portraits: &'a Portraits,
    pub hovered: bool,
}

/// Imagens que dá para mostrar, as telas antes das câmeras.
fn pictures<'a>(
    tiles: &'a [Tile],
    faces: &'a [Face],
) -> impl Iterator<Item = (Owner, &'a Arc<Screen>)> {
    let screens = tiles.iter().filter(|tile| matches!(tile.owner, Owner::Peer(_)));
    let screens = screens.filter_map(|tile| Some((tile.owner, tile.screen.as_ref()?)));
    let cameras =
        faces.iter().filter_map(|face| Some((Owner::Camera(Some(face.id?)), &face.screen)));
    screens.chain(cameras)
}

/// O que vem depois do que está à vista. Depois do último, o primeiro.
pub fn next(tiles: &[Tile], faces: &[Face], shows: Option<Owner>) -> Option<Owner> {
    let all: Vec<_> = pictures(tiles, faces).map(|(owner, _)| owner).collect();
    let now = shows.and_then(|shows| all.iter().position(|owner| *owner == shows)).unwrap_or(0);
    all.get((now + 1) % all.len().max(1)).copied()
}

impl<'a> Float<'a> {
    pub fn view(self) -> Element<'a, Message> {
        let mut all = pictures(self.tiles, self.faces);
        let first = all.next();
        let count = usize::from(first.is_some()) + all.count();
        let chosen = pictures(self.tiles, self.faces).find(|(owner, _)| Some(*owner) == self.shows);
        let picture = chosen.or(first).filter(|(_, screen)| screen.latest().is_some());
        let content = match picture {
            Some((_, shown)) => screen::View::new(shown.clone()).floating().view(),
            None => self.people(),
        };
        let back = container(content).center(Fill).style(theme::plain(|_| iced::Color::BLACK));
        let above = if self.hovered {
            self.controls(count)
        } else {
            picture.map_or_else(|| space().into(), |_| self.talking())
        };
        let send = Message::Float;
        let view = mouse_area(stack![back, above])
            .on_press(send(FloatMessage::Drag))
            .on_double_click(send(FloatMessage::Front))
            .on_enter(send(FloatMessage::Hover(true)))
            .on_exit(send(FloatMessage::Hover(false)));
        let grips = frame::grips(|to| Message::Float(FloatMessage::Resize(to)));
        // O teclado fica com a janela principal, que tem tudo o que há aqui.
        behind(true, stack![view, grips])
    }

    /// Eu e os outros, com quem fala em destaque.
    fn people(self) -> Element<'a, Message> {
        let me = (None, self.nickname, Status::mine(self.mute).voice(self.am_speaking));
        let others = self.snapshot.people.iter();
        let others =
            others.map(|person| (Some(person.id), &*person.name, voice_of(person, self.heard)));
        // Uma sala cheia cabe até na menor janela.
        let (size, gap) = if self.snapshot.people.len() < 10 { (44.0, 10) } else { (28.0, 6) };
        let faces = std::iter::once(me).chain(others).enumerate();
        let faces = faces.map(|(index, (id, name, voice))| {
            avatar(name, index, size, voice, self.portraits.of(id))
        });
        container(row(faces).spacing(gap).wrap().vertical_spacing(gap).align_x(Center))
            .center(Fill)
            .padding(12)
            .into()
    }

    /// Quem está falando, sobre a imagem.
    fn talking(self) -> Element<'a, Message> {
        let names =
            self.snapshot.people.iter().filter(|person| is_talking(person, self.heard.speaking));
        let names: Vec<_> = names.take(3).map(|person| shorten(&person.name, 14)).collect();
        if names.is_empty() {
            return space().into();
        }
        let names = text(names.join(", ")).size(12).font(fonts::BOLD);
        let tag = container(names).padding([3, 8]).style(theme::tile(Voice::Speaking));
        container(tag).align_bottom(Fill).padding(8).into()
    }

    fn controls(self, pictures: usize) -> Element<'a, Message> {
        let control = |icon, kind, message| {
            button(iced::widget::center(mark(icon, 16.0)))
                .kind(kind)
                .padding(0)
                .width(CONTROL)
                .height(CONTROL)
                .on_press(message)
        };
        let send = Message::Float;
        let (mic, mic_kind) = if self.mute.is_deafened() {
            (Icon::MicOff, Kind::Locked)
        } else if self.mute.is_mic_muted() {
            (Icon::MicOff, Kind::Muted)
        } else {
            (Icon::Mic, Kind::Secondary)
        };
        let (all, all_kind) = if self.mute.is_deafened() {
            (Icon::HeadphonesOff, Kind::Deaf)
        } else if self.mute.cut() > 0 {
            (Icon::Headphones, Kind::Reduced)
        } else {
            (Icon::Headphones, Kind::Secondary)
        };
        let next =
            (pictures > 1).then(|| control(Icon::Next, Kind::Secondary, send(FloatMessage::Next)));
        let top = row![
            control(Icon::Maximize, Kind::Secondary, send(FloatMessage::Front)),
            space::horizontal(),
            control(Icon::Close, Kind::Secondary, send(FloatMessage::Toggle)),
        ];
        let bottom = row![
            control(mic, mic_kind, Message::ToggleMic),
            control(all, all_kind, Message::ToggleDeafen),
            space::horizontal(),
        ]
        .push(next)
        .spacing(6);
        column![top, space::vertical(), bottom].padding(8).into()
    }
}

#[cfg(test)]
mod tests {
    use nekoyobu_network::PeerId;

    use super::*;

    #[test]
    fn next_goes_around_every_picture() {
        let face = |id| Face { id, screen: Arc::default() };
        // A minha câmera não entra: eu já me conheço.
        let faces = [face(None), face(Some(PeerId(1))), face(Some(PeerId(2)))];
        let camera = |id| Some(Owner::Camera(Some(PeerId(id))));
        let (one, two) = (camera(1), camera(2));
        assert_eq!(next(&[], &faces, None), two);
        assert_eq!(next(&[], &faces, one), two);
        assert_eq!(next(&[], &faces, two), one);
        assert_eq!(next(&[], &[], one), None);
    }
}
