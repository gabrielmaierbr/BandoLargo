//! A prévia do perfil de alguém: a imagem larga, a foto, quem é e o que dá para fazer.

use iced::widget::image::{Handle, Image};
use iced::widget::{column, container, row, scrollable, space, stack, text};
use iced::{Center, ContentFit, Element, Fill, Padding, Shrink, border};
use nekoyobu_i18n::Texts;
use nekoyobu_network::{Listening, Mood, PeerId, Playing, PublicKey, code};
use nekoyobu_storage::Bond;

use super::button::button;
use super::fonts;
use super::friends::{FriendsMessage, mood_line, playing_line};
use super::icons::{self, Icon};
use super::menu::{Menu, Target};
use super::theme::{self, Kind, Voice};
use super::widgets::{action, avatar, caption, shorten, small};
use crate::app::{Message, ProfileMessage, mood_name};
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
    /// Em volta da foto.
    pub effect: Option<&'a Handle>,
    pub is_me: bool,
    /// Marcado assim no servidor por onde cheguei a ele: não se pede amizade a um bot.
    pub is_bot: bool,
    /// Está transmitindo na chamada em que estou, e se já assisto.
    pub screen: Option<(PeerId, bool)>,
    /// Como aparece. `None` para quem está fora.
    pub mood: Option<Mood>,
    /// O jogo aberto, e o ícone dele.
    pub playing: Option<(&'a Playing, Option<&'a Handle>)>,
    /// O que ouve no Spotify, e a capa.
    pub listening: Option<(&'a Listening, Option<&'a Handle>)>,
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
            // Só em cima, o Iced arredonda embaixo.
            .border_radius(corners.top_left)
            .into(),
        None => {
            container(space()).width(Fill).height(Fill).style(theme::cover(index, corners)).into()
        }
    }
}

/// Minutos e segundos.
fn clock(time: std::time::Duration) -> String {
    let seconds = time.as_secs();
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, minutes, seconds) => format!("{minutes}:{seconds:02}"),
        (hours, minutes, seconds) => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

/// O que alguém ouve: a capa, a faixa e em que ponto dela está.
fn tune<'a>(t: &'a Texts, tune: &'a Listening, cover: Option<&'a Handle>) -> Element<'a, Message> {
    const COVER: f32 = 52.0;
    let line = |words: &str| text(shorten(words, 60)).size(12).wrapping(text::Wrapping::None);
    let cover: Element<'a, Message> = match cover {
        Some(cover) => Image::new(cover.clone())
            .width(COVER)
            .height(COVER)
            .content_fit(ContentFit::Cover)
            .border_radius(theme::RADIUS - 3.0)
            .into(),
        None => {
            let mark = icons::icon(Icon::Music, 20.0, |c| c.secondary);
            container(mark).center(COVER).style(theme::inset).into()
        }
    };
    let by = [tune.artist.as_str(), tune.album.as_str()];
    let by = by.map(|it| (!it.is_empty()).then(|| line(it).style(theme::tinted(|c| c.secondary))));
    let [artist, album] = by;
    let words = column![line(&tune.title).size(13).font(fonts::BOLD)].push(artist).push(album);
    let head = row![cover, container(words.spacing(1)).width(Fill).clip(true)];
    let at = tune.at();
    // Sem saber quanto dura, a barra não diria nada.
    let bar = (!tune.length.is_zero()).then(|| {
        let part = at.as_secs_f32() / tune.length.as_secs_f32();
        let bar = iced::widget::progress_bar(0.0..=1.0, part).girth(4).style(theme::meter);
        let time = |time| caption(clock(time)).size(11);
        row![time(at), bar, time(tune.length)].spacing(8).align_y(Center)
    });
    let label = row![
        icons::icon(Icon::Music, 12.0, |c| c.success),
        caption(t.friends.listening).style(theme::tinted(|c| c.success))
    ];
    let label = label.spacing(6).align_y(Center);
    let all = column![label, head.spacing(10).align_y(Center)].push(bar).spacing(8);
    container(all).padding(10).width(Fill).style(theme::inset).into()
}

/// A miniatura: largura, foto, altura da imagem larga e quanto a foto sobe nela.
const SMALL: f32 = 300.0;
const SMALL_FACE: f32 = 60.0;
const SMALL_WIDE: f32 = 56.0;
const SMALL_RAISED: f32 = 32.0;

/// O que só aparece na minha: o status que escolhi, e onde o menu dele se abre.
#[derive(Debug, Clone, Copy)]
pub struct Mine {
    pub chosen: Mood,
    pub at: Option<iced::Point>,
}

impl<'a> Profile<'a> {
    /// O perfil em pouco espaço: quem é, como está, o que joga e o que ouve.
    pub fn small(self, mine: Option<Mine>) -> Element<'a, Message> {
        let top = border::Radius::default().top(theme::RADIUS - 1.0);
        let wide = container(banner(self.banner, self.index, top)).width(Fill).height(SMALL_WIDE);
        let face = avatar(&self.name, self.index, SMALL_FACE, Voice::Quiet, self.photo);
        let face = super::halo::halo(face, self.effect);
        let dot = container(space()).width(16).height(16).style(theme::dot(self.mood));
        let dot = container(dot).align_right(Fill).align_bottom(Fill);
        let face = container(stack![face, dot]).width(SMALL_FACE).height(SMALL_FACE);
        let face = container(face).padding(RING).style(theme::ring);
        let above = SMALL_WIDE - SMALL_RAISED;
        let face = container(face).padding(Padding::ZERO.top(above).left(14.0 - RING));
        let name = text(shorten(&self.name, 22)).size(16).font(fonts::BOLD).line_height(1.2);
        let name = name.wrapping(text::Wrapping::None);
        let name = row![name].push(super::hubs::bot_tag(self.t, self.is_bot));
        let status = mood_line(self.t, self.mood, self.t.friends.offline);
        let who = column![name.spacing(8).align_y(Center), status].spacing(1);
        // Ao lado da foto, embaixo da imagem larga.
        let beside = Padding::ZERO.top(SMALL_WIDE + 3.0).left(14.0 + SMALL_FACE + RING + 8.0);
        let rest = SMALL_FACE + 2.0 * RING - SMALL_RAISED;
        let wide = column![wide, space().height(rest)];
        let head = stack![wide, face, container(who).padding(beside)];

        let phrase = self.phrase.map(|phrase| text(phrase).size(12).line_height(1.2));
        let playing = self.playing.map(|(playing, icon)| playing_line(playing, icon, 170.0));
        let about = (phrase.is_some() || playing.is_some())
            .then(|| column![].push(phrase).push(playing).spacing(3));
        let tune = self.listening.map(|(it, cover)| tune(self.t, it, cover));
        let body = column![].push(about).push(tune);
        let body = body.push(mine.map(|mine| self.mine(mine))).spacing(12);
        let body = container(body).padding(Padding::new(14.0).top(10));
        let content = scrollable(column![head, super::halo::front(body)]);
        let content = content.style(theme::scroll).height(Shrink);
        container(content).width(SMALL).padding(1).style(theme::panel).into()
    }

    /// Escolher o status, e ir às preferências.
    fn mine(&self, Mine { chosen, at }: Mine) -> Element<'a, Message> {
        let moods = Mood::ALL.map(|mood| {
            let dot = container(space()).width(10).height(10).style(theme::dot(Some(mood)));
            let label = text(mood_name(self.t, mood)).size(13).font(fonts::SEMIBOLD);
            let line = row![dot, label.wrapping(text::Wrapping::None)].spacing(8).align_y(Center);
            let kind = if mood == chosen { Kind::Selected } else { Kind::Quiet };
            button(container(line).center_y(Fill))
                .kind(kind)
                .padding([0, 10])
                .width(Fill)
                .height(theme::CONTROL_SMALL)
                .on_press(Message::Mood(mood))
        });
        let [online, away, busy, unseen] = moods;
        let label = text(self.t.moods.status).size(12).font(fonts::BOLD);
        let label = label.style(theme::tinted(|c| c.secondary));
        let moods = column![row![online, away].spacing(6), row![busy, unseen].spacing(6)];
        let until = (chosen != Mood::Online).then(|| {
            let menu = Message::Menu(Some(Menu { target: Target::MoodTime, at }));
            small(self.t.moods.how_long, Kind::Secondary, 0.0).width(Fill).on_press(menu)
        });
        let close = |message| Message::Chosen(Box::new(message));
        let configure = small(self.t.settings.configure, Kind::Secondary, 0.0).width(Fill);
        let configure = configure.on_press(close(Message::OpenProfile));
        let ends = row![].push(until).push(configure).spacing(6);
        column![column![label, moods.spacing(6)].spacing(8), ends].spacing(12).into()
    }

    pub fn view(self) -> Element<'a, Message> {
        let top = border::Radius::default().top(theme::RADIUS - 1.0);
        let wide = container(banner(self.banner, self.index, top));
        let wide = wide.width(Fill).height(WIDTH / Shape::Wide.ratio());
        let face = avatar(&self.name, self.index, FACE, Voice::Quiet, self.photo);
        let face = super::halo::halo(face, self.effect);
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
        let content =
            scrollable(column![head, super::halo::front(body)]).style(theme::scroll).height(Shrink);
        container(content).width(WIDTH).padding(1).style(theme::panel).into()
    }

    fn body(self) -> Element<'a, Message> {
        let f = &self.t.friends;
        let name = text(shorten(&self.name, 32)).size(20).font(fonts::BOLD);
        let name = row![name].push(super::hubs::bot_tag(self.t, self.is_bot));
        let name = name.spacing(8).align_y(Center);
        let status = mood_line(self.t, self.mood, f.offline);
        let playing = self.playing.map(|(playing, icon)| playing_line(playing, icon, 170.0));
        let tune = self.listening.map(|(it, cover)| tune(self.t, it, cover));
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
        column![column![name, status].push(playing).spacing(3)]
            .push(tune)
            .push(id)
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
        let talk = wide(self.t.hub.open_chat, kind, send(ProfileMessage::Talk));
        let talk = (!self.is_blocked).then_some(talk);
        Some(column![].push(bond).push(talk).push(watch).spacing(8).into())
    }
}
