//! Palco com telas e câmeras: mosaico, uma em destaque e tela cheia.

use std::sync::Arc;

use iced::widget::image::{self, Handle};
use iced::widget::{column, container, mouse_area, responsive, row, space, stack, text};
use iced::{Center, ContentFit, Element, Fill, Padding};
use nekoyobu_i18n::Texts;
use nekoyobu_network::{Feed, PeerId, Person, Snapshot, Stream};
use nekoyobu_session::MuteState;
use nekoyobu_video::{Screen, Stats};

use super::icons::{self, Icon};
use super::menu::{Menu, Target, spot, with_menu};
use super::mosaic::{self, Mosaic};
use super::peek::{Whom, peek};
use super::reach::{Press, reach};
use super::theme::{self, Kind, Pick, Voice};
use super::widgets::{action, avatar, caption, small};
use super::{fonts, screen, widgets};
use crate::app::Message;
use crate::portraits::Portraits;

/// Pessoas embaixo das telas, quando sobra altura.
const STRIP: f32 = 52.0;
const STRIP_GAP: f32 = 8.0;
const ROOM_FOR_STRIP: f32 = 330.0;

/// De quem é o que está no palco. Sem `PeerId`, meu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Owner {
    /// A minha tela.
    Me,
    /// A tela desta pessoa.
    Peer(PeerId),
    Camera(Option<PeerId>),
    /// Sem imagem, ao lado das câmeras.
    Person(Option<PeerId>),
}

#[derive(Debug, Clone)]
pub enum StageMessage {
    /// Destaca uma, ou volta ao mosaico.
    Focus(Option<Owner>),
    /// Troca duas de lugar.
    Swap(Owner, Owner),
    /// Tamanho em relação às outras.
    Size(Owner, f32),
    Watch(Feed, PeerId, bool),
    /// Uma só, na tela inteira.
    Fill(Owner),
    FullScreen(bool),
    /// Som da tela, em porcentagem.
    Volume(PeerId, u16),
    /// Silencia o som da tela sem perder o volume escolhido, ou o traz de volta.
    Hush(PeerId, bool),
    /// O quadro pequeno, com a chamada minimizada: mudou de lugar, ou mostra a próxima tela.
    PlacePip(super::pip::Spot),
    NextPip,
    /// Salva os últimos segundos da tela desta pessoa.
    Keep(PeerId),
    /// O mouse andou na tela cheia.
    Moved,
    /// Abre o perfil desta pessoa. Sem ela, o meu.
    Who(Option<PeerId>),
}

/// Clicar abre o perfil. No teclado, ele está no menu da pessoa.
pub fn known_by<'a>(
    card: impl Into<Element<'a, Message>>,
    id: Option<PeerId>,
) -> Element<'a, Message> {
    let open = Message::Stage(StageMessage::Who(id));
    let card = mouse_area(card).on_press(open);
    peek(card.interaction(iced::mouse::Interaction::Pointer), Whom::Peer(id))
}

/// Quem fala agora. O som de quem se silenciou pode estar chegando atrasado.
pub fn is_talking(person: &Person, speaking: &[PeerId]) -> bool {
    let can = person.connected && !person.mic_muted && !person.deafened;
    can && speaking.contains(&person.id)
}

/// O que esta chamada sabe do som de cada um, além do que cada um conta.
#[derive(Debug, Clone, Copy, Default)]
pub struct Heard<'a> {
    /// Quem fala agora.
    pub speaking: &'a [PeerId],
    /// Quem eu silenciei, só para mim.
    pub silenced: &'a [PeerId],
}

pub fn voice_of(person: &Person, heard: Heard<'_>) -> Voice {
    Status::of(person, heard).voice(is_talking(person, heard.speaking))
}

/// O que cada pessoa fez com o próprio som, e o que eu fiz com o dela.
#[derive(Debug, Clone, Copy, Default)]
pub struct Status {
    pub muted: bool,
    pub deafened: bool,
    /// Em porcentagem.
    pub reduced: u8,
    /// Eu a silenciei, só para mim.
    pub silenced: bool,
}

impl Status {
    pub fn of(person: &Person, heard: Heard<'_>) -> Self {
        let Person { mic_muted: muted, deafened, reduced, .. } = *person;
        Self { muted, deafened, reduced, silenced: heard.silenced.contains(&person.id) }
    }

    pub const fn mine(mute: MuteState) -> Self {
        let (muted, deafened) = (mute.is_mic_muted(), mute.is_deafened());
        Self { muted, deafened, reduced: mute.cut(), silenced: false }
    }

    pub const fn voice(self, speaking: bool) -> Voice {
        // O que eu fiz aparece antes: é o que só eu posso desfazer.
        if self.silenced {
            return Voice::Silenced;
        }
        match self {
            Self { deafened: true, .. } => Voice::Deaf,
            Self { muted: true, .. } => Voice::Muted,
            _ if speaking => Voice::Speaking,
            Self { reduced: 1.., .. } => Voice::Reduced,
            _ => Voice::Quiet,
        }
    }

    /// A cor do microfone cortado, se houver: laranja para quem eu silenciei, e lilás para quem se
    /// silenciou. Sem ouvir, a pessoa também não fala, e o fone cortado já diz tudo.
    pub fn mic(self) -> Option<Pick> {
        if self.silenced {
            Some(|c| c.warning)
        } else {
            (self.muted && !self.deafened).then_some(|c| c.hushed)
        }
    }

    /// Quanto do próprio áudio a pessoa tirou. Sem ouvir nada, isso não importa.
    pub fn cut<'a>(self) -> Option<Element<'a, Message>> {
        (self.reduced > 0 && !self.deafened).then(|| {
            let words = caption(format!("−{}%", self.reduced)).wrapping(text::Wrapping::None);
            let mark = icons::icon(Icon::Headphones, 13.0, |c| c.warning);
            let words = words.style(theme::tinted(|c| c.warning));
            row![mark, words].spacing(3).align_y(Center).into()
        })
    }

    /// Ícone de mudo e quanto foi reduzido, em uma linha pequena.
    pub fn marks<'a>(self) -> Option<Element<'a, Message>> {
        let mark = |icon| icons::icon(icon, 14.0, |c| c.danger);
        let mic = self.mic().map(|color| icons::icon(Icon::MicOff, 14.0, color));
        let all = self.deafened.then(|| mark(Icon::HeadphonesOff));
        let reduced = self.cut();
        (mic.is_some() || all.is_some() || reduced.is_some())
            .then(|| row![].push(reduced).push(mic).push(all).spacing(6).align_y(Center).into())
    }
}

/// Câmera à vista. Sem `id`, a minha.
#[derive(Clone)]
pub struct Face {
    pub id: Option<PeerId>,
    pub screen: Arc<Screen>,
}

/// Uma tela, câmera ou pessoa no palco.
#[derive(Clone)]
pub struct Tile {
    pub owner: Owner,
    pub name: String,
    pub stream: Stream,
    /// `None` quando não estou assistindo, ou quando ainda não há imagem da minha.
    pub screen: Option<Arc<Screen>>,
    /// Imagem parada da minha tela, enquanto ninguém assiste.
    pub picture: Option<Handle>,
    /// Quantas pessoas assistem à minha.
    pub viewers: usize,
    /// Quem assiste. `None` sou eu.
    pub watchers: Vec<Option<PeerId>>,
    /// A minha saiu menor que o escolhido, para a conexão acompanhar.
    pub reduced: bool,
    /// Volume da voz ou do som da tela, em porcentagem. `None` quando não há o que ouvir.
    pub volume: Option<u16>,
    /// O som da tela está silenciado, só para mim.
    pub hushed: bool,
    /// Tamanho em relação às outras.
    pub size: f32,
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

/// De quem assiste, embaixo da imagem, e quantas cabem.
const WATCHER: f32 = 22.0;
const MOST_WATCHERS: usize = 5;
/// Do menu da tela cheia. Cabe o volume, e não muda com os números.
const FULL_MENU: f32 = 248.0;
/// Largura em que não cabe tudo embaixo da imagem.
const TIGHT: f32 = 380.0;

#[derive(Clone, Copy)]
pub struct Stage<'a> {
    pub t: &'a Texts,
    pub nickname: &'a str,
    pub snapshot: &'a Snapshot,
    pub heard: Heard<'a>,
    pub mine_voice: Voice,
    pub mute: MuteState,
    pub portraits: &'a Portraits,
    pub tiles: &'a [Tile],
    pub focus: Option<Owner>,
    /// Volume mais alto que se pode escolher.
    pub limit: u16,
}

impl<'a> Stage<'a> {
    fn focused(self) -> Option<&'a Tile> {
        self.tiles.iter().find(|tile| Some(tile.owner) == self.focus)
    }

    pub fn view(self) -> Element<'a, Message> {
        let focus = self.focused().map(|tile| tile.owner);
        responsive(move |size| {
            // Ao lado das câmeras, as pessoas já estão no mosaico.
            let has_everyone = self
                .tiles
                .iter()
                .all(|tile| matches!(tile.owner, Owner::Camera(_) | Owner::Person(_)));
            let has_strip = !has_everyone && size.height > ROOM_FOR_STRIP;
            let tiles = self.tiles.iter();
            let tiles = tiles
                .map(|tile| (tile.owner, tile.size, self.tile(tile, focus == Some(tile.owner))));
            let strip = has_strip.then(|| {
                let strip = self.strip(size.width - 32.0);
                container(strip).padding(Padding::from([0, 16]).bottom(12)).into()
            });
            let unseen = self.tiles.iter().filter(|tile| tile.screen.is_none());
            let unseen = unseen.filter_map(|tile| match tile.owner {
                Owner::Peer(id) => Some(id),
                _ => None,
            });
            Mosaic::new(tiles, strip, focus).unseen(unseen.collect()).into()
        })
        .into()
    }

    pub fn title(self, owner: Owner, name: &str) -> String {
        match owner {
            Owner::Me => self.t.share.my_screen.to_owned(),
            Owner::Peer(_) => (self.t.share.their_screen)(name),
            Owner::Camera(None) => self.t.camera.mine.to_owned(),
            Owner::Camera(Some(_)) => (self.t.camera.theirs)(name),
            Owner::Person(_) => name.to_owned(),
        }
    }

    fn volume(self, id: PeerId, percent: u16) -> Element<'a, Message> {
        let send = move |percent| Message::Stage(StageMessage::Volume(id, percent));
        row![
            icons::icon(Icon::Sound, 18.0, |c| c.secondary),
            container(widgets::grip(percent, self.limit, send)).width(130),
            widgets::percentage(percent, &send),
        ]
        .spacing(8)
        .align_y(Center)
        .into()
    }

    fn person(self, id: Option<PeerId>) -> Option<&'a Person> {
        self.snapshot.people.iter().find(|person| Some(person.id) == id)
    }

    /// Cor das iniciais, a mesma da tela de voz.
    fn index(self, id: Option<PeerId>) -> usize {
        let found = self.snapshot.people.iter().position(|person| Some(person.id) == id);
        found.map_or(0, |index| index + 1)
    }

    fn voice(self, id: Option<PeerId>) -> Voice {
        match id {
            None => self.mine_voice,
            Some(_) => self.person(id).map_or(Voice::Quiet, |it| voice_of(it, self.heard)),
        }
    }

    fn tile(self, tile: &'a Tile, is_focused: bool) -> Element<'a, Message> {
        let owner = tile.owner;
        let voice = match owner {
            Owner::Camera(id) | Owner::Person(id) => self.voice(id),
            Owner::Me | Owner::Peer(_) => Voice::Quiet,
        };
        let back: Pick = match owner {
            Owner::Person(_) => |c| c.surface,
            _ => |_| iced::Color::BLACK,
        };
        let picture = container(self.picture(tile, is_focused))
            .width(Fill)
            .height(Fill)
            .clip(true)
            .style(theme::plain(back));
        let words: Element<'a, Message> = if tile.watchers.is_empty() {
            self.words(tile, is_focused, f32::INFINITY)
        } else {
            responsive(move |size| {
                container(self.words(tile, is_focused, size.width)).center_y(Fill).into()
            })
            .into()
        };
        let words = container(words).padding([0, 10]).center_y(mosaic::FOOTER - 5.0);
        let card = container(column![picture, words])
            .padding(5)
            .width(Fill)
            .height(Fill)
            .clip(true)
            .style(theme::tile(voice));
        let card = match owner {
            Owner::Person(id) => peek(card, Whom::Peer(id)),
            _ => card.into(),
        };
        if owner == Owner::Person(None) {
            return card;
        }
        let focus = (!is_focused).then_some(owner);
        let use_it = match owner {
            // Também pelo teclado, a que não assisto começa.
            Owner::Peer(id) if tile.screen.is_none() => StageMessage::Watch(Feed::Screen, id, true),
            _ => StageMessage::Focus(focus),
        };
        let use_it = Message::Stage(use_it);
        let menu = Message::Menu(Some(Menu { target: Target::of(owner), at: None }));
        reach(card, move |press| match (press, owner) {
            (Press::Menu, _) | (Press::Use, Owner::Person(_)) => Some(menu.clone()),
            (Press::Use, _) => Some(use_it.clone()),
            _ => None,
        })
        .into()
    }

    /// O que está escrito embaixo de uma imagem.
    fn words(self, tile: &'a Tile, is_focused: bool, width: f32) -> Element<'a, Message> {
        let owner = tile.owner;
        let title = self.title(owner, &tile.name);
        let title = text(title).size(13).font(fonts::SEMIBOLD).wrapping(text::Wrapping::None);
        let status = match owner {
            Owner::Camera(None) | Owner::Person(None) => Status::mine(self.mute),
            Owner::Camera(id) | Owner::Person(id) => {
                self.person(id).map(|it| Status::of(it, self.heard)).unwrap_or_default()
            }
            Owner::Me | Owner::Peer(_) => Status::default(),
        };
        let mark = status.marks();
        let sound = tile.volume.map(|percent| {
            let percent = caption(format!("{percent}%")).wrapping(text::Wrapping::None);
            let icon = if tile.hushed {
                icons::icon(Icon::SoundOff, 14.0, |c| c.danger)
            } else {
                icons::icon(Icon::Sound, 14.0, |c| c.secondary)
            };
            row![icon, percent].spacing(4).align_y(Center)
        });
        // Em pouco espaço, quem assiste vale mais que a qualidade e o volume, que estão no menu.
        let is_tight = width < TIGHT && !tile.watchers.is_empty();
        let detail = self.detail(tile, is_focused).filter(|_| !is_tight);
        let sound = sound.filter(|_| !is_tight);
        let most = if is_tight { 3 } else { MOST_WATCHERS };
        row![container(title).width(Fill).clip(true)]
            .push(self.watchers(tile, most))
            .push(detail.map(|detail| caption(detail).wrapping(text::Wrapping::None)))
            .push(mark)
            .push(sound)
            .push(is_focused.then(|| self.keep(tile)).flatten())
            .spacing(10)
            .align_y(Center)
            .into()
    }

    /// O botão que salva o que acabou de acontecer.
    fn keep(self, tile: &Tile) -> Option<Element<'a, Message>> {
        let (Owner::Peer(id), Some(_)) = (tile.owner, &tile.screen) else { return None };
        let keep =
            super::button::button(iced::widget::center(super::button::mark(Icon::Moment, 15.0)))
                .kind(Kind::Quiet)
                .padding(0)
                .width(26)
                .height(22)
                .on_press(Message::Stage(StageMessage::Keep(id)));
        Some(super::hint::hint(keep, self.t.share.clip, super::hint::Side::Above))
    }

    /// As fotos de quem assiste a esta tela.
    fn watchers(self, tile: &Tile, most: usize) -> Option<Element<'a, Message>> {
        let known = |id: &Option<PeerId>| match id {
            None => Some((self.t.room.you, 0, self.portraits.of(None), Voice::Quiet)),
            Some(_) => {
                let name = self.person(*id)?.name.as_str();
                Some((name, self.index(*id), self.portraits.of(*id), Voice::Quiet))
            }
        };
        let all: Vec<_> = tile.watchers.iter().filter_map(known).collect();
        (!all.is_empty()).then(|| {
            let icon = icons::icon(Icon::Eye, 14.0, |c| c.secondary);
            row![icon, widgets::faces(all, WATCHER, most)].spacing(6).align_y(Center).into()
        })
    }

    fn detail(self, tile: &Tile, is_focused: bool) -> Option<String> {
        let t = &self.t.share;
        Some(match (tile.owner, tile.viewers) {
            (Owner::Person(id), _) => {
                let person = self.person(id).filter(|person| !person.connected)?;
                let t = &self.t.room;
                if person.returning { t.returning } else { t.connecting }.to_owned()
            }
            (Owner::Camera(_), _) if !is_focused => return None,
            (Owner::Me, viewers) => match viewers {
                1.. if tile.reduced => (t.reduced)(&tile.quality(None)),
                0 => tile.quality(None),
                1 => t.one_watching.to_owned(),
                viewers => (t.watching)(&viewers.to_string()),
            },
            _ => {
                let stats = tile.screen.as_ref().map(|screen| screen.stats());
                tile.quality(stats.filter(|_| is_focused))
            }
        })
    }

    fn picture(self, tile: &'a Tile, is_focused: bool) -> Element<'a, Message> {
        let t = &self.t.share;
        match (tile.owner, &tile.screen) {
            (Owner::Person(id), _) => {
                let face = self.portraits.of(id);
                let face = avatar(&tile.name, self.index(id), 68.0, Voice::Quiet, face);
                container(super::halo::halo(face, self.portraits.effect(id)))
                    .center(Fill)
                    .clip(true)
                    .into()
            }
            (Owner::Me, None) => self.mine(tile),
            (Owner::Peer(id), None) => {
                let press = Message::Stage(StageMessage::Watch(Feed::Screen, id, true));
                responsive(move |size| {
                    // Em um quadro estreito, só o ícone.
                    let watch: Element<'a, Message> = if size.width < theme::LARGE + 12.0 {
                        let small = super::hubs::tool(Icon::Play, Kind::Secondary);
                        let small = small.on_press(press.clone());
                        super::hint::hint(small, t.watch, super::hint::Side::Above)
                    } else {
                        action(t.watch, Kind::Secondary, theme::LARGE)
                            .on_press(press.clone())
                            .into()
                    };
                    container(watch).center(Fill).into()
                })
                .into()
            }
            (Owner::Camera(_), None) => space().into(),
            (owner, Some(shown)) => {
                let state = match (shown.failure(), shown.latest()) {
                    (Some(reason), None) => Some((t.cannot_show)(&reason)),
                    (None, None) => Some(t.waiting.to_owned()),
                    _ => None,
                };
                let state = state.map(|state| {
                    container(text(state).size(13).color(iced::Color::WHITE)).center(Fill)
                });
                let view = screen::View::new(shown.clone());
                let view = match owner {
                    // Como em um espelho.
                    Owner::Camera(None) => view.mirrored(),
                    _ => view,
                };
                // No mosaico o rosto preenche o cartão. Em destaque, aparece inteiro.
                let fills = matches!(owner, Owner::Camera(_)) && !is_focused;
                let view = if fills { view.filling() } else { view };
                stack![view.view()].push(state).into()
            }
        }
    }

    /// Enquanto ninguém assiste nada é captado, e a imagem é a de quando comecei.
    fn mine(self, tile: &'a Tile) -> Element<'a, Message> {
        let picture = tile.picture.clone().map(|handle| {
            image::Image::new(handle)
                .width(Fill)
                .height(Fill)
                .content_fit(ContentFit::Contain)
                .opacity(if tile.viewers == 0 { 0.35_f32 } else { 1.0 })
        });
        let idle = (tile.viewers == 0).then(|| {
            responsive(move |size| {
                if size.height < 90.0 {
                    return space().into();
                }
                let words = text(self.t.share.nobody_watching).size(14).center();
                container(words.color(iced::Color::WHITE)).padding(16).center(Fill).into()
            })
        });
        let first = screen::View::nothing().view();
        stack![first].push(picture).push(idle).width(Fill).height(Fill).into()
    }

    /// Quem está na sala, em uma linha.
    fn strip(self, width: f32) -> Element<'a, Message> {
        #[allow(clippy::cast_precision_loss)]
        let count = (self.snapshot.people.len() + 1) as f32;
        let each = ((width + STRIP_GAP) / count - STRIP_GAP).min(180.0);
        let me = (None, self.nickname, self.mine_voice, Status::mine(self.mute));
        let others = self.snapshot.people.iter().map(|person| {
            let voice = voice_of(person, self.heard);
            (Some(person.id), person.name.as_str(), voice, Status::of(person, self.heard))
        });
        let people = std::iter::once(me).chain(others).enumerate();
        let cards = people.map(|(index, (id, name, voice, status))| {
            let words = text(name).size(13).font(fonts::SEMIBOLD).wrapping(text::Wrapping::None);
            let picture = avatar(name, index, 32.0, Voice::Quiet, self.portraits.of(id));
            let content = row![picture, container(words).width(Fill).clip(true)]
                .push(status.marks())
                .spacing(8)
                .align_y(Center);
            let card = container(content)
                .padding([0, 10])
                .center_y(STRIP)
                .width(each)
                .style(theme::tile(voice));
            match id {
                Some(id) => with_menu(known_by(card, Some(id)), Target::Person(id)),
                None => known_by(card, None),
            }
        });
        container(row(cards).spacing(STRIP_GAP)).center_x(Fill).into()
    }

    /// Só a imagem. Os controles aparecem quando o mouse anda.
    pub fn full_screen(self, controls: bool) -> Option<Element<'a, Message>> {
        let tile = self.focused()?;
        let shown = tile.screen.clone()?;
        let view = screen::View::new(shown.clone());
        let view = if tile.owner == Owner::Camera(None) { view.mirrored() } else { view };
        let picture =
            container(view.view()).center(Fill).style(theme::plain(|_| iced::Color::BLACK));
        let bar = controls.then(|| {
            // Um menu pequeno no canto: o que se assiste continua à vista embaixo.
            let title = widgets::shorten(&self.title(tile.owner, &tile.name), 26);
            let title = text(title).size(13).font(fonts::BOLD).wrapping(text::Wrapping::None);
            let detail = caption(tile.quality(Some(shown.stats())));
            let words = column![title, detail.wrapping(text::Wrapping::None)].spacing(2);
            let volume = match tile.owner {
                Owner::Peer(id) => tile.volume.map(|volume| self.volume(id, volume)),
                _ => None,
            };
            let leave = small(self.t.share.leave_full, Kind::Secondary, 0.0)
                .width(Fill)
                .on_press(Message::Stage(StageMessage::FullScreen(false)));
            let keep = match tile.owner {
                Owner::Peer(id) => Some(
                    small(self.t.share.clip_short, Kind::Secondary, 0.0)
                        .width(Fill)
                        .on_press(Message::Stage(StageMessage::Keep(id))),
                ),
                _ => None,
            };
            let content = column![words].push(volume).push(keep).push(leave).spacing(10);
            let menu = container(content).padding(12).width(FULL_MENU).style(theme::panel);
            container(menu).padding(16).align_right(Fill).align_bottom(Fill)
        });
        let all = stack![picture].push(bar);
        let all = mouse_area(all).on_move(|_| Message::Stage(StageMessage::Moved));
        Some(spot(all, Target::Tile(tile.owner)))
    }
}
