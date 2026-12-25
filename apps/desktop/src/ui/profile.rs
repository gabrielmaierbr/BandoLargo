//! A prévia do perfil de alguém: a imagem larga, a foto, quem é e o que dá para fazer.

use bandolargo_i18n::Texts;
use bandolargo_network::{Mood, PeerId, Playing, PublicKey, code};
use bandolargo_storage::Bond;
use iced::widget::image::{Handle, Image};
use iced::widget::{column, container, row, scrollable, space, stack, text};
use iced::{Center, ContentFit, Element, Fill, Padding, Shrink, border};

use super::fonts;
use super::friends::{FriendsMessage, mood_line, playing_line};
use super::icons::Icon;
use super::theme::{self, Kind, Voice};
use super::widgets::{action, avatar, caption, shorten};
use crate::app::{Message, ProfileMessage};
use crate::portraits::Shape;

const WIDTH: f32 = 340.0;
const FACE: f32 = 84.0;
/// O contorno que separa a foto da imagem de trás.
const RING: f32 = 4.0;
/// Quanto da foto fica por cima da imagem larga.
const RAISED: f32 = 48.0;
const PADDING: f32 = 18.0;
/// A mais, embaixo da imagem larga, para a frase caber em duas linhas.
const GAP: f32 = 6.0;

/// Um servidor em que nós dois estamos.
#[derive(Debug, Clone)]
pub struct Place<'a> {
    pub server: &'a str,
    pub role: Option<&'a str>,
    /// Nome e cor.
    pub grades: Vec<(&'a str, u8)>,
}

#[derive(Debug, Clone)]
pub struct Profile<'a> {
    pub t: &'a Texts,
    pub key: PublicKey,
    pub name: String,
    /// A cor das iniciais.
    pub index: usize,
    pub photo: Option<&'a Handle>,
    pub banner: Option<&'a Handle>,
    pub is_me: bool,
    /// Marcado assim no servidor por onde cheguei a ele: não se pede amizade a um bot.
    pub is_bot: bool,
    /// Está transmitindo na chamada em que estou, e se já assisto.
    pub screen: Option<(PeerId, bool)>,
    /// Como aparece. `None` para quem está fora.
    pub mood: Option<Mood>,
    pub playing: Option<&'a Playing>,
    /// O que ela escreveu no perfil.
    pub phrase: Option<&'a str>,
    pub places: Vec<Place<'a>>,
    /// O que há entre nós na lista de amigos.
    pub bond: Option<Bond>,
    /// A lista de amigos está ligada.
    pub has_friends: bool,
    pub is_blocked: bool,
    pub copied: Option<std::time::Instant>,
}

const fn send(message: ProfileMessage) -> Message {
    Message::Profile(message)
}

/// A imagem larga ou, sem ela, a cor das iniciais.
pub fn banner<'a>(
    picture: Option<&Handle>,
    index: usize,
    corners: border::Radius,
) -> Element<'a, Message> {
    match picture {
        Some(picture) => Image::new(picture.clone())
            .width(Fill)
            .height(Fill)
            .content_fit(ContentFit::Cover)
            .border_radius(corners)
            .into(),
        None => {
            container(space()).width(Fill).height(Fill).style(theme::cover(index, corners)).into()
        }
    }
}

impl<'a> Profile<'a> {
    pub fn view(self) -> Element<'a, Message> {
        let top = border::Radius::default().top(theme::RADIUS - 1.0);
        let wide = container(banner(self.banner, self.index, top));
        let wide = wide.width(Fill).height(WIDTH / Shape::Wide.ratio());
        let face = avatar(&self.name, self.index, FACE, Voice::Quiet, self.photo);
        let dot = container(space()).width(18).height(18).style(theme::dot(self.mood));
        let dot = container(dot).align_right(Fill).align_bottom(Fill);
        let face = container(stack![face, dot]).width(FACE).height(FACE);
        let face = container(face).padding(RING).style(theme::ring);
        let above = WIDTH / Shape::Wide.ratio() - RAISED;
        let face = container(face).padding(Padding::ZERO.top(above).left(PADDING - RING));
        let rest = FACE + 2.0 * RING - RAISED;
        // Ao lado da foto, na mesma altura do que sobra dela embaixo da imagem larga.
        let left = PADDING + FACE + RING + 8.0;
        let phrase = self.phrase.map(|phrase| {
            let phrase = container(text(phrase).size(13).line_height(1.2)).padding([6, 10]);
            let phrase = container(phrase.style(theme::panel)).center_y(rest + GAP);
            let place = Padding::ZERO.top(WIDTH / Shape::Wide.ratio() + 2.0).left(left);
            container(phrase).width(Fill).padding(place.right(PADDING))
        });
        let more = if phrase.is_some() { GAP } else { 0.0 };
        let head = stack![column![wide, space().height(rest + more)], face].push(phrase);
        let body = container(self.body()).padding(Padding::new(PADDING).top(10));
        let content = scrollable(column![head, body]).style(theme::scroll).height(Shrink);
        container(content).width(WIDTH).padding(1).style(theme::panel).into()
    }

    fn body(self) -> Element<'a, Message> {
        let f = &self.t.friends;
        let name = text(shorten(&self.name, 32)).size(20).font(fonts::BOLD);
        let name = row![name].push(super::hubs::bot_tag(self.t, self.is_bot));
        let name = name.spacing(8).align_y(Center);
        let status = mood_line(self.t, self.mood, f.offline);
        let playing = self.playing.map(playing_line);
        let copy = send(ProfileMessage::Copy);
        let copy = super::done::done(Icon::Copy, self.copied, f.copy, theme::CONTROL_SMALL, copy);
        let code = text(code(self.key)).size(14).font(fonts::BOLD);
        let id = row![caption("ID:"), code.style(theme::tinted(|c| c.accent))];
        let id = row![id.spacing(8).align_y(Center).width(Fill), copy].spacing(8).align_y(Center);
        let id = container(id).padding(12).width(Fill).style(theme::inset);
        let places = self.places.iter().map(|place| {
            let role = place.role.map(caption);
            let name = text(shorten(place.server, 28)).size(13).font(fonts::SEMIBOLD);
            let grades: Vec<_> = place
                .grades
                .iter()
                .map(|(name, color)| {
                    let name = text(shorten(name, 20)).size(12).font(fonts::SEMIBOLD);
                    name.style(theme::grade(*color)).into()
                })
                .collect();
            let grades = (!grades.is_empty()).then(|| row(grades).spacing(8).wrap());
            column![name].push(role).push(grades).spacing(1).into()
        });
        let places: Vec<_> = places.collect();
        let places = (!places.is_empty()).then(|| {
            let head = text(self.t.hub.title).size(12).font(fonts::BOLD);
            let head = head.style(theme::tinted(|c| c.secondary));
            column![head].extend(places).spacing(8)
        });
        column![column![name, status].push(playing).spacing(3), id]
            .push(places)
            .push(self.last())
            .spacing(14)
            .into()
    }

    /// O que dá para fazer com esta pessoa. Escrever vale para todos.
    fn last(&self) -> Option<Element<'a, Message>> {
        let f = &self.t.friends;
        let wide = |label, kind, message| action(label, kind, 0.0).width(Fill).on_press(message);
        if self.is_me {
            let configure = self.t.settings.configure;
            return Some(wide(configure, Kind::Primary, Message::OpenProfile).into());
        }
        let watch = self.screen.map(|(id, on)| {
            let label = if on { self.t.share.unwatch } else { self.t.share.watch };
            let kind = if on { Kind::Secondary } else { Kind::Primary };
            wide(label, kind, send(ProfileMessage::Watch(id, !on)))
        });
        if !self.has_friends {
            return watch.map(Into::into);
        }
        let add = |label| {
            let add = Message::Friends(FriendsMessage::AddKey(self.key));
            wide(label, Kind::Secondary, add).into()
        };
        let bond: Option<Element<'a, Message>> = match self.bond {
            Some(Bond::Friends) => None,
            Some(Bond::Asked) => Some(caption(f.waiting_answer).into()),
            Some(Bond::Wants) => Some(add(f.accept)),
            Some(Bond::Refused) | None => (!self.is_bot).then(|| add(f.befriend)),
        };
        // Uma ação principal só.
        let is_live = self.screen.is_some_and(|(_, on)| !on);
        let kind = if is_live { Kind::Secondary } else { Kind::Primary };
        let talk = wide(f.message, kind, send(ProfileMessage::Talk));
        let talk = (!self.is_blocked).then_some(talk);
        Some(column![].push(bond).push(talk).push(watch).spacing(8).into())
    }
}
