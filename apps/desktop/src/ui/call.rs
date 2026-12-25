//! Chamada: quem está na sala, o convite, os avisos e a barra de controles.

use std::collections::HashSet;
use std::time::Duration;

use bandolargo_i18n::Texts;
use bandolargo_network::{
    Action, Feed, Path, PeerId, Person, Phase, Reach, Role, Snapshot, clean_name, code,
};
use bandolargo_session::{CUTS, MuteState};
use bandolargo_storage::{Audio, KnownPerson, Shortcuts, Video};
use iced::widget::image::Handle;
use iced::widget::{column, container, mouse_area, opaque, responsive, row, space, stack, text};
use iced::{Bottom, Center, Element, Fill, Padding, Shrink, Size};

use super::button::{Button, Joint, button, mark};
use super::camera::{CameraMessage, CameraPage, CameraView};
use super::chat::ChatView;
use super::dialog;
use super::files::Files;
use super::float::FloatMessage;
use super::friends::quiet_item;
use super::friends::{self, FriendsView};
use super::hint::{self, hint};
use super::home::Home;
use super::hubs::tool;
use super::icons::{self, Icon};
use super::loader::loader;
use super::menu::{self, Item, Menu, Target, spot, with_menu};
use super::motion::{self, enter, slide, unfold};
use super::reach::behind;
use super::share::ShareMessage;
use super::shell::{self, GAP as SPACE, Shell, block};
use super::stage::{self, Heard, Owner, Stage, StageMessage, Status, voice_of};
use super::theme::{self, Kind, Pick, Voice};
use super::widgets::{action, avatar, caption, card, footer, scroll, small, title, with_icon};
use super::{fonts, widgets};
use crate::app::{CallPlace, Leaving, Message, Question, passing};
use crate::camera::MyCamera;
use crate::chat::Chat;
use crate::film::Showing;
use crate::people::{is_blocked, is_checked, volume_of};
use crate::ping::Pings;
use crate::portraits::Portraits;
use crate::shortcuts::{Action as Shortcut, name};

/// Abaixo desta largura o painel do lado passa por cima do palco.
const NARROW: f32 = 860.0;
const LOW: f32 = 420.0;
/// O gato, enquanto se entra na sala.
const LOADER: f32 = 128.0;
/// A coluna dos servidores inteira, ao lado da chamada, a partir desta largura da janela.
const WHOLE_SIDE: f32 = 1240.0;
/// Da barra de controles, com a folga até o palco.
const DOCK: f32 = theme::CONTROL_LARGE + 18.0 + SPACE;
/// Sair, na barra estreita.
const LEAVE_NARROW: f32 = 94.0;
const ROOM_FOR_INVITE: f32 = 420.0;
const GAP: f32 = 12.0;
/// Do botão de minimizar até a borda do palco.
const MINIMIZE_EDGE: f32 = 6.0;
/// De cada lado do palco, além da que ele já tem: o botão de minimizar cabe nela.
const MARGIN: f32 = 28.0;
/// Botão do menu ao lado de Sair.
const CHEVRON: f32 = 36.0;
/// Das opções de quem está transmitindo.
const SHARE_MENU: f32 = 220.0;
/// Painel de pessoas ou do chat.
const PANEL: f32 = 300.0;
/// A conversa de um canal de voz, com quem escreveu e a hora de cada mensagem.
const VOICE_CHAT: f32 = 360.0;
/// “Participantes” não cabe no tamanho dos outros.
const PEOPLE: f32 = 130.0;
/// Abaixo disto o botão dos amigos fica só com o ícone, para o nome da sala caber.
const ROOMY: f32 = 960.0;

/// “Janela flutuante”, na barra estreita.
pub const FLOAT_NARROW: f32 = 142.0;
/// Da barra de controles até os botões.
const EDGE: f32 = 9.0;
/// Entre eles, e antes de Sair.
const APART: f32 = 8.0;

/// Os tamanhos da barra de controles. O nome de um botão some antes de algum sair da tela.
#[derive(Clone, Copy)]
struct Dock {
    media: f32,
    share: f32,
    camera: f32,
    float: f32,
    leave: f32,
}

impl Dock {
    const ICON: f32 = theme::CONTROL_LARGE;
    const ALL: [Self; 4] = [
        Self {
            media: theme::MEDIA,
            share: theme::MEDIA,
            camera: theme::MEDIA,
            float: theme::MEDIA,
            leave: theme::SMALL,
        },
        Self { camera: theme::MEDIA_NARROW, float: FLOAT_NARROW, ..Self::NARROW },
        Self::NARROW,
        Self { share: Self::ICON, ..Self::NARROW },
    ];
    const NARROW: Self = Self {
        media: theme::MEDIA_NARROW,
        share: theme::SHARE_NARROW,
        camera: Self::ICON,
        float: Self::ICON,
        leave: LEAVE_NARROW,
    };

    /// O maior que cabe com tudo à vista. Assim, transmitir ou alguém chegar não muda os botões.
    fn of(size: Size) -> Self {
        let fits = |it: &Self| it.width(true, true) + 18.0 <= size.width;
        Self::ALL.into_iter().find(fits).unwrap_or(Self::ALL[3])
    }

    fn width(self, has_sound: bool, can_end: bool) -> f32 {
        let sound = if has_sound { theme::CONTROL_LARGE + Joint::GAP } else { 0.0 };
        let end = if can_end { CHEVRON + APART } else { 0.0 };
        let audio = 2.0 * self.media + CHEVRON + Joint::GAP;
        let others = self.camera + self.share + sound + self.float + APART + self.leave + end;
        audio + others + 6.0 * APART
    }
}

/// O que está aberto ao lado do palco.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    People,
    Chat,
    Friends,
    /// Os sons do grupo, em um canal de voz.
    Sounds,
}

#[derive(Clone, Copy)]
pub struct CallView<'a> {
    pub t: &'a Texts,
    pub home: Home<'a>,
    pub dark: bool,
    pub nickname: &'a str,
    /// Há quanto tempo estou nela.
    pub lasted: Duration,
    pub snapshot: &'a Snapshot,
    /// Em um canal de voz, o lugar do servidor na lista. Não há convite, nem anfitrião à mostra.
    pub server: Option<usize>,
    /// A janela flutuante está aberta.
    pub floating: bool,
    /// Pessoas de outras chamadas.
    pub known: &'a [KnownPerson],
    /// Quem usa o nome de outra pessoa conhecida.
    pub doubted: &'a HashSet<PeerId>,
    pub pings: &'a Pings,
    /// O meu código.
    pub code: Option<&'a str>,
    /// Criei esta sala.
    pub is_owner: bool,
    /// O nome que o anfitrião está escrevendo.
    pub room_name: &'a str,
    pub mute: MuteState,
    pub portraits: &'a Portraits,
    pub shortcuts: &'a Shortcuts,
    pub heard: Heard<'a>,
    pub am_speaking: bool,
    pub has_microphone: bool,
    pub copied: bool,
    pub question: Option<Question>,
    /// A tela de trás de um quadro, desfocada.
    pub frost: Option<&'a Handle>,
    pub leave_menu: bool,
    /// Escolhendo quanto reduzir o áudio total.
    pub audio_menu: bool,
    pub share_menu: bool,
    pub side: Option<Side>,
    pub friends: FriendsView<'a>,
    pub chat: &'a Chat,
    /// O vídeo do chat que está tocando.
    pub showing: Option<&'a Showing>,
    /// Um arquivo está sendo arrastado sobre a janela.
    pub dropping: bool,
    pub audio: &'a Audio,
    /// Opções abertas de uma tela ou pessoa.
    /// O menu aberto. Verdadeiro se ele já está saindo.
    pub menu: Option<(Menu, bool)>,
    /// O que acabou de fechar.
    pub leaving: Option<&'a Leaving>,
    /// Telas à vista. Com alguma, o palco muda sozinho.
    pub tiles: &'a [stage::Tile],
    pub focus: Option<Owner>,
    /// A minha câmera está no ar.
    pub camera_on: bool,
    /// Escolhendo a câmera.
    pub camera: Option<&'a CameraPage>,
    pub video: &'a Video,
    /// A prévia dela, ou por que não abriu.
    pub camera_preview: Option<&'a MyCamera>,
    /// Minha tela está sendo compartilhada. Dentro, se o som dela está mudo, quando há som.
    pub sharing: Option<Option<bool>>,
    /// Amigos online que já estiveram nesta sala e não estão nela.
    pub absent: usize,
    /// O que um bot toca aqui: a música, em que ponto está, e se posso pará-la.
    pub music: Option<(&'a bandolargo_hub::Music, u64, bool)>,
    /// Só a tela em destaque. Dentro, se os controles aparecem.
    pub full_screen: Option<bool>,
}

impl<'a> CallView<'a> {
    pub fn view(self) -> Element<'a, Message> {
        if matches!(self.snapshot.phase, Phase::Entering | Phase::Waiting) {
            return self.entering();
        }
        if let Some(controls) = self.full_screen
            && let Some(view) = self.stage().full_screen(controls)
        {
            return stack![behind(self.has_menu(), view)].push(self.options()).into();
        }
        let shell =
            Shell { home: self.home, server: self.server, roomy: WHOLE_SIDE, is_start: false };
        let screen = responsive(move |window| {
            shell.around(window, self.top(window), responsive(move |size| self.page(size)))
        });
        self.layered(screen)
    }

    /// Quem está aqui: sozinho, só vozes, ou com telas e câmeras.
    fn middle(self, size: Size) -> Element<'a, Message> {
        let stage = if self.snapshot.people.is_empty() {
            self.empty(size)
        } else if self.tiles.is_empty() {
            self.people()
        } else {
            self.stage().view()
        };
        // Voz e telas entram com suavidade. Ampliar não: apagaria a imagem de quem transmite.
        let mode = match (self.snapshot.people.is_empty(), self.tiles.is_empty()) {
            (true, _) => 20_u64,
            (_, true) => 21,
            _ => 22,
        };
        container(enter(mode, stage)).height(Fill).into()
    }

    /// O palco, o que está aberto ao lado e a barra de controles.
    fn page(self, size: Size) -> Element<'a, Message> {
        let told = self.chat.preview().map(preview);
        let old = || self.leaving?.preview.as_ref().map(|(who, words)| preview((who, words)));
        let middle = stack![self.middle(size)].push(passing(told, old));
        // Só com o mouse sobre a chamada, ou com o teclado nele.
        let small = tool(Icon::Minimize, Kind::Secondary);
        let small = small.on_press(Message::PlaceCall(CallPlace::Small));
        let small = hint(small, self.t.room.minimize, hint::Side::Below);
        // Na margem da direita, que existe dos dois lados para nada ficar embaixo dele.
        let small = container(small).padding(MINIMIZE_EDGE).align_right(Fill);
        let middle = iced::widget::hover(container(middle).padding([0.0, MARGIN]), small);
        // Sem espaço ao lado, o painel passa por cima do palco. O que abre e fecha entra sempre
        // depois do que já estava: se a árvore mudasse de forma, o palco inteiro piscaria.
        let is_narrow = size.width < NARROW;
        let panel = |side| slide(enter(30 + side as u64, self.panel(side)));
        let beside =
            self.side.filter(|_| !is_narrow).map(|side| motion::passing(false, panel(side)));
        let above = self.side.filter(|_| is_narrow);
        let above = above.map(|side| container(opaque(panel(side))).align_right(Fill).into());
        // Fechado, ele sai por cima do que já tomou o lugar.
        let old = || Some(container(panel(self.leaving?.side?)).align_right(Fill).into());
        let above = passing(above, || old().filter(|_| self.side.is_none()));
        let middle = row![block(middle)].push(beside).spacing(SPACE).height(Fill);
        let page = column![stack![middle].push(above)].push(self.music()).push(self.dock(size));
        let page = page.spacing(SPACE);
        stack![page]
            .push(passing(self.leave_menu.then(|| self.menu()), || {
                self.leaving?.end.map(|()| self.menu())
            }))
            .push(passing(self.audio_menu.then(|| self.reductions(size)), || {
                self.leaving?.audio.map(|()| self.reductions(size))
            }))
            .push(passing(
                (self.share_menu && self.sharing.is_some()).then(|| self.share_options(size)),
                || self.leaving?.share.map(|()| self.share_options(size)),
            ))
            .into()
    }

    /// A música de um bot, em cima dos controles.
    fn music(self) -> Option<Element<'a, Message>> {
        let (music, at, can_stop) = self.music?;
        let live = self.server.and_then(|index| self.home.hubs.lives.get(index))?;
        let by = live.state.members.iter().find(|it| it.key == music.by);
        let by = by.map_or("", |it| it.name.as_str());
        let shown = (by, music.title.as_str(), at, music.lasts);
        Some(self.home.hub().music(shown, can_stop, self.home.music_volume))
    }

    /// O nome da sala, com quem está nela e há quanto tempo.
    fn name(self) -> Element<'a, Message> {
        let name = text(widgets::shorten(&self.snapshot.room, 28)).size(14).font(fonts::BOLD);
        let detail = shell::summary(self.t, self.snapshot.people.len() + 1, self.lasted);
        let words = column![
            name.wrapping(text::Wrapping::None),
            caption(detail).wrapping(text::Wrapping::None)
        ];
        row![icons::icon(Icon::Sound, 18.0, |c| c.success), words]
            .spacing(10)
            .align_y(Center)
            .into()
    }

    /// As perguntas e opções da chamada, por cima da tela inteira.
    pub fn layered(self, screen: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
        // A mesma árvore com e sem pergunta: ao fechar, o foco e a rolagem estão onde estavam.
        let enlarged = self.chat.enlarged.and_then(|id| self.files().enlarged(id));
        let is_asking = self.question.is_some()
            || self.camera.is_some()
            || self.has_menu()
            || enlarged.is_some();
        let enlarged = passing(enlarged, || match self.leaving?.enlarged {
            Some((None, id)) => self.files().enlarged(id),
            _ => None,
        });
        let screen = stack![behind(is_asking, screen.into())];
        if self.dropping {
            let words = row![
                icons::icon(Icon::Clip, 24.0, |c| c.text),
                text(self.t.files.drop).size(18).font(fonts::BOLD)
            ];
            let note = card(words.spacing(12).align_y(Center));
            return screen.push(container(note).center(Fill).style(theme::veil)).into();
        }
        if let Some(question) = self.question {
            return screen.push(self.confirm(question)).into();
        }
        let Some(page) = self.camera else {
            // As opções também servem para o que está ampliado.
            return screen.push(enlarged).push(self.options()).into();
        };
        let choosing = CameraView {
            t: self.t,
            page,
            video: self.video,
            preview: self.camera_preview.map(|camera| camera.screen.clone()),
            trouble: self.camera_preview.and_then(MyCamera::trouble),
            frost: self.frost,
        };
        screen.push(choosing.view()).into()
    }

    /// O que posso fazer aqui. Em um canal, quem manda é a administração do servidor.
    fn role(self) -> Role {
        if self.server.is_some() { Role::Guest } else { self.snapshot.role() }
    }

    fn is_host(self, person: &Person) -> bool {
        person.is_host && self.server.is_none()
    }

    fn my_voice(self) -> Voice {
        Status::mine(self.mute).voice(self.am_speaking)
    }

    fn stage(self) -> Stage<'a> {
        Stage {
            t: self.t,
            nickname: self.nickname,
            snapshot: self.snapshot,
            heard: self.heard,
            mine_voice: self.my_voice(),
            mute: self.mute,
            portraits: self.portraits,
            tiles: self.tiles,
            focus: self.focus,
            limit: self.audio.limit(),
        }
    }

    const fn files(self) -> Files<'a> {
        let Self { t, chat, snapshot, showing, .. } = self;
        Files { t, chat, snapshot, showing, width: super::files::WIDTH }
    }

    /// As opções abertas, por cima de tudo.
    fn options(self) -> Option<Element<'a, Message>> {
        let (menu, is_leaving) = self.menu?;
        // Quem saiu da sala, ou uma tela que acabou, leva as opções junto.
        self.option_list(menu.target)?;
        let view = responsive(move |size| match self.option_list(menu.target) {
            Some((title, items)) => menu::view(title, items, menu.at, size),
            None => space().into(),
        });
        Some(motion::passing(is_leaving, view))
    }

    fn has_menu(self) -> bool {
        self.menu.is_some_and(|(_, is_leaving)| !is_leaving)
    }

    fn who(self, id: PeerId) -> Option<&'a Person> {
        self.snapshot.people.iter().find(|person| person.id == id)
    }

    pub fn option_list(self, target: Target) -> Option<(String, Vec<Item<'a>>)> {
        Some(match target {
            Target::Person(id) => {
                let person = self.who(id)?;
                (person.name.clone(), self.person_options(person))
            }
            Target::Tile(owner) => {
                let tile = self.tiles.iter().find(|tile| tile.owner == owner)?;
                (self.stage().title(owner, &tile.name), self.tile_options(tile))
            }
            Target::File(id) => {
                let file = self.chat.file(id)?;
                let mut options = self.files().options(file);
                let owner = id.owner.and_then(|id| self.who(id));
                options.extend(
                    owner.map(|person| {
                        Item::Danger(self.t.safety.report, Message::Report(person.id))
                    }),
                );
                (widgets::shorten(&file.name, 28), options)
            }
            Target::Said(id) => {
                let person = self.who(id)?;
                (person.name.clone(), self.safety_options(person).into())
            }
            // Quem mostra é a lista deles.
            Target::Friend(_)
            | Target::Quiet(_)
            | Target::QuietChannel(..)
            | Target::QuietServer(_)
            | Target::Server(_)
            | Target::Me
            | Target::MoodTime
            | Target::Room(_)
            | Target::Servers
            | Target::Channels(_)
            | Target::Channel(..)
            | Target::Post(_)
            | Target::Line(..)
            | Target::Remind(_)
            | Target::Style(_)
            | Target::Category(..)
            | Target::Emoji(_)
            | Target::Folder(_)
            | Target::Filing(_)
            | Target::Member(..)
            | Target::Carry(..)
            | Target::Game
            | Target::Sharing => return None,
        })
    }

    /// O volume desta pessoa, e silenciá-la sem perder o que foi escolhido.
    fn person_sound(self, person: &'a Person) -> [Item<'a>; 2] {
        let (id, now) = (person.id, volume_of(self.known, self.audio, person));
        let label = (self.t.room.person_volume)(&widgets::shorten(&person.name, 14));
        let bar = widgets::volume(label, now, self.audio.limit(), move |percent| {
            Message::PersonVolume(id, percent)
        });
        let t = &self.t.room;
        let label = if now == 0 { t.unsilence } else { t.silence };
        [Item::Slider(bar), Item::Action(label, Message::Silence(id, now > 0))]
    }

    fn person_options(self, person: &'a Person) -> Vec<Item<'a>> {
        let t = &self.t.room;
        let mut items: Vec<_> = person.identity.map(Item::Profile).into_iter().collect();
        items.extend(self.person_sound(person));
        items.extend(self.watch_options(person));
        if self.role().can(Action::RemovePerson) {
            if person.connected {
                items.push(Item::Action(t.make_host, Message::MakeHost(person.id)));
            }
            items.push(Item::Danger(t.remove, Message::Ask(Question::Remove(person.id))));
        }
        items.extend(person.identity.map(|key| {
            let is_checked = is_checked(self.known, key);
            let label = if is_checked { t.uncheck } else { t.check };
            Item::Action(label, Message::Checked(key, !is_checked))
        }));
        let circle = self.home.friends.circle;
        items.extend(person.identity.map(|key| quiet_item(self.t, circle, key)));
        items.extend(self.safety_options(person));
        // No canal de um servidor, também o que quem cuida dele pode fazer.
        if let (Some((index, _)), Some(key)) =
            (self.home.mini.and_then(|it| it.place), person.identity)
        {
            items.extend(self.home.hub().member_options(index, key));
        }
        // As que tiram alguém ficam por último.
        items.sort_by_key(|item| matches!(item, Item::Danger(..)));
        items
    }

    /// Bloquear e denunciar.
    fn safety_options(self, person: &'a Person) -> [Item<'a>; 2] {
        let s = &self.t.safety;
        let block = if is_blocked(self.known, person) {
            Item::Action(s.unblock, Message::Unblock(person.id))
        } else {
            Item::Danger(s.block, Message::Ask(Question::Block(person.id)))
        };
        [block, Item::Danger(s.report, Message::Report(person.id))]
    }

    /// Ver ou deixar de ver a tela e a câmera desta pessoa.
    fn watch_options(self, person: &'a Person) -> impl Iterator<Item = Item<'a>> {
        let (id, watched) = (person.id, person.watched);
        let watch = move |feed, on| Message::Stage(StageMessage::Watch(feed, id, on));
        let (s, c) = (&self.t.share, &self.t.camera);
        let screen = person.stream.screen.map(|_| {
            let label = if watched.screen { s.unwatch } else { s.watch };
            Item::Action(label, watch(Feed::Screen, !watched.screen))
        });
        let camera = person.stream.camera.map(|_| {
            let label = if watched.camera { c.hide } else { c.show };
            Item::Action(label, watch(Feed::Camera, !watched.camera))
        });
        let tile = self.tiles.iter().find(|tile| tile.owner == Owner::Peer(id));
        let hush = tile.filter(|tile| tile.volume.is_some()).map(|tile| {
            let hush = Message::Stage(StageMessage::Hush(id, !tile.hushed));
            Item::Check(s.hush, tile.hushed, hush)
        });
        screen.into_iter().chain(hush).chain(camera)
    }

    fn tile_options(self, tile: &'a stage::Tile) -> Vec<Item<'a>> {
        let (t, owner) = (&self.t.share, tile.owner);
        let stage = Message::Stage;
        let mut items = Vec::new();
        if let Owner::Camera(Some(id)) = owner
            && let Some(person) = self.snapshot.people.iter().find(|person| person.id == id)
        {
            items.extend(person.identity.map(Item::Profile));
            items.extend(self.person_sound(person));
        }
        if matches!(owner, Owner::Camera(None) | Owner::Person(None)) {
            items.extend(self.home.hub().me.map(Item::Profile));
        }
        if let (Owner::Peer(id), Some(volume)) = (owner, tile.volume) {
            items.push(Item::Slider(widgets::volume(
                t.volume,
                volume,
                self.audio.limit(),
                move |percent| Message::Stage(StageMessage::Volume(id, percent)),
            )));
            let hush = Message::Stage(StageMessage::Hush(id, !tile.hushed));
            items.push(Item::Check(t.hush, tile.hushed, hush));
        }
        let is_full = self.full_screen.is_some();
        if is_full {
            items.push(Item::Action(t.leave_full, stage(StageMessage::FullScreen(false))));
        } else if self.focus == Some(owner) {
            items.push(Item::Action(t.mosaic, stage(StageMessage::Focus(None))));
        } else {
            items.push(Item::Action(t.expand, stage(StageMessage::Focus(Some(owner)))));
        }
        // A minha em tela cheia mostraria a si mesma sem fim.
        if !is_full && owner != Owner::Me && tile.screen.is_some() {
            items.push(Item::Action(t.full, stage(StageMessage::Fill(owner))));
        }
        if !is_full && self.focus.is_none() && (tile.size - 1.0).abs() > 0.02 {
            items.push(Item::Action(t.usual_size, stage(StageMessage::Size(owner, 1.0))));
        }
        match owner {
            Owner::Me => {
                items.push(Item::Action(t.change, Message::Share(ShareMessage::Open)));
                if let Some(muted) = self.sharing.flatten() {
                    let label = if muted { t.sound_on } else { t.sound_off };
                    items.push(Item::Action(label, Message::Share(ShareMessage::ToggleSound)));
                }
                items.push(Item::Danger(t.stop, Message::Share(ShareMessage::Stop)));
            }
            Owner::Peer(id) => {
                let on = tile.screen.is_none();
                let label = if on { t.watch } else { t.unwatch };
                if !on {
                    items.push(Item::Action(t.clip, stage(StageMessage::Keep(id))));
                }
                let watch = StageMessage::Watch(Feed::Screen, id, on);
                items.push(Item::Action(label, stage(watch)));
            }
            Owner::Camera(None) => {
                let off = Message::Camera(CameraMessage::Toggle);
                items.push(Item::Danger(self.t.camera.turn_off, off));
            }
            Owner::Camera(Some(id)) => {
                let hide = StageMessage::Watch(Feed::Camera, id, false);
                items.push(Item::Action(self.t.camera.hide, stage(hide)));
            }
            Owner::Person(_) => {}
        }
        items
    }

    /// Compartilhar, e o som da tela ao lado enquanto ele estiver sendo enviado.
    fn share(self, width: f32) -> Element<'a, Message> {
        let t = &self.t.share;
        let (label, kind) = if self.sharing.is_some() {
            (t.sharing, Kind::Selected)
        } else {
            (t.button, Kind::Media)
        };
        let joint = if self.sharing.flatten().is_some() { Joint::Start } else { Joint::Alone };
        // Já no ar, o que se quer pode ser só parar: abre as opções em vez da tela inteira.
        let press = if self.sharing.is_some() {
            Message::ShareMenu
        } else {
            Message::Share(ShareMessage::Open)
        };
        let share =
            named(Icon::Screen, label, kind, width, |button| button.joint(joint).on_press(press));
        // Mesclado ao outro, mas de outra cor: um mexe na transmissão, e o outro, só no som dela.
        let sound = self.sharing.flatten().map(|muted| {
            let (icon, kind, why) = if muted {
                (Icon::SoundOff, Kind::Muted, t.unmute_sound)
            } else {
                (Icon::Sound, Kind::Media, t.mute_sound)
            };
            let face = iced::widget::center(mark(icon, 18.0));
            let button = button(face)
                .kind(kind)
                .joint(Joint::End)
                .padding(0)
                .width(theme::CONTROL_LARGE)
                .height(theme::CONTROL_LARGE)
                .on_press(Message::Share(ShareMessage::ToggleSound));
            hinted(button, why)
        });
        row![share].push(sound).spacing(Joint::GAP).into()
    }

    fn entering(self) -> Element<'a, Message> {
        let shell =
            Shell { home: self.home, server: self.server, roomy: WHOLE_SIDE, is_start: false };
        let wait = move || enter(24_u64, block(container(self.waiting()).center(Fill)));
        responsive(move |size| shell.around(size, space(), wait())).into()
    }

    fn waiting(self) -> Element<'a, Message> {
        column![
            loader(LOADER),
            title(if self.snapshot.phase == Phase::Waiting {
                self.t.room.waiting
            } else {
                self.t.room.entering
            }),
            action(self.t.actions.cancel, Kind::Secondary, theme::MEDIUM).on_press(Message::Leave),
        ]
        .spacing(16)
        .align_x(Center)
        .into()
    }

    fn top(self, size: Size) -> Element<'a, Message> {
        let t = &self.t.room;
        let copy = with_icon(
            if self.copied { Icon::Check } else { Icon::Link },
            if self.copied { t.copied } else { t.invite },
            (12.0, 6.0),
            Kind::Secondary,
            (theme::SMALL, theme::CONTROL_SMALL),
        );
        let copy = self.server.is_none().then(|| copy.on_press(Message::CopyInvite));
        let is_roomy = size.width >= ROOMY;
        let side = |icon, label: &'a str, count, side| {
            let kind = if self.side == Some(side) { Kind::Selected } else { Kind::Secondary };
            let width = if side == Side::People { PEOPLE } else { theme::SMALL };
            if side == Side::People && !is_roomy {
                let small = tool(icon, kind).on_press(Message::ToggleSide(side));
                return hint(small, label, hint::Side::Below);
            }
            widgets::with_count(icon, label, count, kind, (width, theme::CONTROL_SMALL))
                .on_press(Message::ToggleSide(side))
                .into()
        };
        let has_news = self.home.voice_talk().is_some_and(|(.., is_new)| is_new);
        // Na conversa de um canal, o servidor só diz que há algo novo.
        let unread = if has_news {
            Some(widgets::tally("•".to_owned()))
        } else {
            widgets::count(self.chat.unread)
        };
        let (is_friends, open) =
            (self.side == Some(Side::Friends), Message::ToggleSide(Side::Friends));
        let sounds = self
            .home
            .hub()
            .has_sounds()
            .then(|| side(Icon::Music, self.t.hub.sounds, None, Side::Sounds));
        row![self.name(), space::horizontal()]
            .push(sounds)
            .push(side(Icon::Chat, self.t.chat.button, unread, Side::Chat))
            .push(side(Icon::People, t.people_button, None, Side::People))
            .push(friends::toggle(self.t, self.friends.waiting(), is_friends, is_roomy, open))
            .push(copy)
            .spacing(8)
            .align_y(Center)
            .into()
    }

    /// Só quando o convite não alcança quem está em outra rede.
    fn unreachable(self) -> Option<&'a str> {
        let t = &self.t.room;
        match self.snapshot.reach {
            Reach::Checking | Reach::Meeting => None,
            Reach::MeetingDown => Some(t.reach_meeting_down),
            Reach::MeetingLost => Some(t.reach_meeting_lost),
        }
    }

    /// Logo depois de criar, até alguém entrar.
    fn empty(self, size: Size) -> Element<'a, Message> {
        let t = &self.t.room;
        if self.server.is_some() {
            let alone = column![icons::symbol(self.dark, 72.0), title(t.only_you)];
            return container(alone.spacing(14).align_x(Center)).center(Fill).into();
        }
        let invite = self.snapshot.invite.as_ref();
        let code = invite.map_or_else(|| "…".to_owned(), ToString::to_string);
        // Com vários endereços o convite é longo.
        let size_of_code = if code.len() > 48 { 13 } else { 16 };
        let warning = self.unreachable();
        let again = self.absent;
        let content = move || {
            let mut content = column![].spacing(14).align_x(Center);
            if size.height > LOW {
                content = content.push(icons::symbol(self.dark, 72.0));
            }
            let content = content
                .push(title(t.empty_title))
                .push(
                    container(
                        text(code.clone())
                            .size(size_of_code)
                            .font(fonts::SEMIBOLD)
                            .wrapping(text::Wrapping::Glyph),
                    )
                    .padding(12)
                    .center_x(Fill)
                    .style(theme::inset),
                )
                .push(footer(
                    action(t.renew, Kind::Secondary, theme::LARGE).on_press(Message::RenewInvite),
                    action(
                        if self.copied { t.copied } else { t.copy },
                        Kind::Primary,
                        theme::LARGE,
                    )
                    .on_press_maybe(invite.is_some().then_some(Message::CopyInvite)),
                ))
                .push((again > 0).then(|| self.call_all()))
                .push(warning.map(|it| caption(it).style(theme::tinted(|c| c.warning)).center()));
            card(content).padding(24).max_width(560)
        };
        // Com espaço, no meio do palco. Sem ele, rola.
        responsive(move |stage| {
            if stage.height > ROOM_FOR_INVITE {
                container(content()).padding(16).center(Fill).into()
            } else {
                scroll(container(content()).padding(16).center_x(Fill).center_y(Shrink))
            }
        })
        .into()
    }

    /// Chama de novo quem já esteve nesta sala.
    fn call_all(self) -> Element<'a, Message> {
        let words = (self.t.friends.call_all)(&self.absent.to_string());
        let size = (0.0, theme::CONTROL);
        with_icon(Icon::Bell, words, (14.0, 8.0), Kind::Open, size)
            .width(Fill)
            .on_press(Message::CallAll)
            .into()
    }

    fn people(self) -> Element<'a, Message> {
        responsive(move |size| {
            let count = self.snapshot.people.len() + 1;
            let tile = tile_size(count, size);
            let mut tiles = vec![self.me(tile)];
            for (index, person) in self.snapshot.people.iter().enumerate() {
                tiles.push(self.person(index + 1, person, tile));
            }
            let grid = row(tiles).spacing(GAP).wrap().vertical_spacing(GAP).align_x(Center);
            container(grid).padding(16).center(Fill).into()
        })
        .into()
    }

    fn me(self, size: Size) -> Element<'a, Message> {
        with_menu(self.my_card(size), Target::Me)
    }

    fn my_card(self, size: Size) -> Element<'a, Message> {
        let host = (self.snapshot.is_host && self.server.is_none()).then_some(self.t.room.host);
        let status = Status::mine(self.mute);
        let cut = status.reduced.to_string();
        Tile {
            name: self.nickname,
            index: 0,
            voice: self.my_voice(),
            photo: self.portraits.of(None),
            badge: host,
            ping: None,
            waiting: None,
            status,
            reduced: (status.reduced > 0).then(|| (self.t.room.reduced_me)(&cut)),
            size,
            volume: None,
        }
        .view()
    }

    fn person(self, index: usize, person: &'a Person, size: Size) -> Element<'a, Message> {
        let card = Tile {
            name: &person.name,
            index,
            voice: voice_of(person, self.heard),
            photo: self.portraits.of(Some(person.id)),
            badge: self.is_host(person).then_some(self.t.room.host),
            ping: self.pings.of(person.id).map(|ping| (ping, self.t.room.ping_hint)),
            waiting: (!person.connected).then_some(if person.returning {
                self.t.room.returning
            } else {
                self.t.room.connecting
            }),
            status: Status::of(person, self.heard),
            reduced: (person.reduced > 0)
                .then(|| (self.t.room.reduced_them)(&person.reduced.to_string())),
            size,
            volume: Some((volume_of(self.known, self.audio, person), self.t.room.volume_hint)),
        };
        with_menu(stage::known_by(card.view(), Some(person.id)), Target::Person(person.id))
    }

    fn dock(self, size: Size) -> Element<'a, Message> {
        let t = &self.t.room;
        let dock = Dock::of(size);
        let width = dock.media;
        let media = |icon, label, kind| {
            with_icon(icon, label, (13.0, 8.0), kind, (width, theme::CONTROL_LARGE))
        };
        let deafened = self.mute.is_deafened();
        let mic = if deafened {
            hinted(media(Icon::MicOff, t.mic_locked, Kind::Locked), t.locked_hint)
        } else if self.mute.is_hushed() {
            hinted(media(Icon::MicOff, t.mic_locked, Kind::Locked), t.hushed_hint)
        } else if !self.has_microphone {
            media(Icon::MicOff, t.mic_missing, Kind::Muted).on_press(Message::OpenVoice).into()
        } else if let Some(held) = self.mute.push_to_talk().filter(|_| !self.mute.is_mic_muted()) {
            let k = &self.t.keys;
            let (label, kind) =
                if held { (k.talking, Kind::Selected) } else { (k.waiting, Kind::Media) };
            let key = Shortcut::Talk.combo(self.shortcuts);
            let hint =
                key.map_or_else(|| k.missing.to_owned(), |key| (k.hold)(&name(&key, self.t)));
            hinted(media(Icon::Mic, label, kind).on_press(Message::ToggleMic), hint)
        } else if self.mute.sends_voice() {
            media(Icon::Mic, t.mic, Kind::Media).on_press(Message::ToggleMic).into()
        } else {
            media(Icon::MicOff, t.mic_muted, Kind::Muted).on_press(Message::ToggleMic).into()
        };
        let cut = self.mute.cut();
        let (icon, label, kind) = if deafened {
            (Icon::HeadphonesOff, t.all_muted.to_owned(), Kind::Muted)
        } else if cut > 0 {
            (Icon::Headphones, (t.all_reduced)(&cut.to_string()), Kind::Reduced)
        } else {
            (Icon::Headphones, t.all.to_owned(), Kind::Media)
        };
        let all = with_icon(icon, label, (13.0, 8.0), kind, (width, theme::CONTROL_LARGE));
        let more = button(iced::widget::center(mark(Icon::ChevronUp, 16.0)))
            .kind(if cut > 0 { Kind::Reduced } else { kind })
            .joint(Joint::End)
            .padding(0)
            .width(CHEVRON)
            .height(theme::CONTROL_LARGE)
            .on_press(Message::AudioMenu);
        let more: Element<'_, Message> =
            if self.audio_menu { more.into() } else { hinted(more, t.reduce_more) };
        let all = all.joint(Joint::Start).on_press(Message::ToggleDeafen);
        let all = row![all, more].spacing(Joint::GAP);
        let (camera, kind) = if self.camera_on {
            (self.t.camera.button_on, Kind::Selected)
        } else {
            (self.t.camera.button, Kind::Media)
        };
        let camera = named(Icon::Camera, camera, kind, dock.camera, |button| {
            button.on_press(Message::Camera(CameraMessage::Toggle))
        });
        let kind = if self.floating { Kind::Selected } else { Kind::Media };
        let float = named(Icon::Float, t.float, kind, dock.float, |button| {
            button.on_press(Message::Float(FloatMessage::Toggle))
        });
        let leave = action(t.leave, Kind::Danger, dock.leave).height(theme::CONTROL_LARGE);
        let more = self.can_end().then(|| {
            button(iced::widget::center(mark(Icon::ChevronUp, 16.0)))
                .kind(Kind::Media)
                .padding(0)
                .width(CHEVRON)
                .height(theme::CONTROL_LARGE)
                .on_press(Message::LeaveMenu)
        });
        // Sair fica longe do que se usa toda hora.
        let controls = row![
            mic,
            all,
            camera,
            self.share(dock.share),
            float,
            space::horizontal(),
            leave.on_press(Message::Leave),
        ];
        let controls = controls.push(more).spacing(APART).align_y(Center);
        container(controls).padding(EDGE).width(Fill).style(theme::block).into()
    }

    /// Sozinho, sair já encerra.
    fn can_end(self) -> bool {
        self.role().can(Action::CloseRoom) && !self.snapshot.people.is_empty()
    }

    /// Fica logo acima de Sair.
    fn menu(self) -> Element<'a, Message> {
        let end = action(self.t.room.end, Kind::Danger, theme::LARGE)
            .on_press(Message::Ask(Question::EndRoom));
        let menu = opaque(unfold(1.0, container(end).padding(8).style(theme::panel)));
        Self::above_dock(container(menu).align_right(Fill).into(), Message::LeaveMenu)
    }

    /// Menu logo acima da barra. Clicar fora fecha.
    fn above_dock(place: Element<'a, Message>, close: Message) -> Element<'a, Message> {
        let place = container(place)
            .width(Fill)
            .align_bottom(Fill)
            .padding(Padding::from([0.0, EDGE]).bottom(DOCK));
        mouse_area(place).on_press(close).into()
    }

    /// Reduzir o áudio total sem silenciar, logo acima dele.
    fn reductions(self, size: Size) -> Element<'a, Message> {
        let t = &self.t.room;
        let cut = self.mute.cut();
        let item = |label: String, kind, by| {
            let label = text(label).size(13).font(fonts::SEMIBOLD).wrapping(text::Wrapping::None);
            button(container(label).center_y(Fill))
                .kind(kind)
                .padding([0, 12])
                .width(Fill)
                .height(34)
                .on_press(Message::Reduce(by))
                .into()
        };
        let choices = CUTS.map(|by| {
            let kind = if by == cut { Kind::Reduced } else { Kind::Quiet };
            item((t.reduce)(&by.to_string()), kind, by)
        });
        let usual = (cut > 0).then(|| item(t.reduce_off.to_owned(), Kind::Quiet, 0));
        let list = column(choices.into_iter().chain(usual)).spacing(2);
        let media = Dock::of(size).media;
        let width = media + Joint::GAP + CHEVRON;
        let menu = container(list).padding(6).width(width).style(theme::panel);
        let menu = opaque(unfold(1.0, menu));
        let place = container(menu).padding(Padding::ZERO.left(media + APART));
        Self::above_dock(place.into(), Message::AudioMenu)
    }

    /// Mudar ou parar a transmissão, logo acima do botão dela.
    fn share_options(self, size: Size) -> Element<'a, Message> {
        let t = &self.t.share;
        let item = |label: &'a str, ends: bool, press| {
            let label = text(label).size(13).font(fonts::SEMIBOLD).wrapping(text::Wrapping::None);
            let label = if ends { label.style(theme::tinted(|c| c.danger)) } else { label };
            button(container(label).center_y(Fill))
                .kind(Kind::Quiet)
                .padding([0, 12])
                .width(Fill)
                .height(34)
                .on_press(Message::Share(press))
        };
        let list = column![
            item(t.change, false, ShareMessage::Open),
            item(t.stop, true, ShareMessage::Stop)
        ];
        let menu = container(list.spacing(2)).padding(6).width(SHARE_MENU).style(theme::panel);
        let menu = opaque(unfold(1.0, menu));
        let dock = Dock::of(size);
        let left = dock.media + APART + dock.media + Joint::GAP + CHEVRON + APART + dock.camera;
        let place = container(menu).padding(Padding::ZERO.left(left + APART));
        Self::above_dock(place.into(), Message::ShareMenu)
    }

    fn panel(self, side: Side) -> Element<'a, Message> {
        let content = match side {
            Side::People => self.list(),
            Side::Friends => return self.friends.view(),
            Side::Sounds => return self.home.hub().sounds(),
            // Em um canal de voz, a conversa é a dele, que fica no servidor.
            Side::Chat if self.home.voice_talk().is_some() => {
                let talk = self.home.hub().voice_chat();
                let talk = container(talk).width(VOICE_CHAT).height(Fill).clip(true);
                return talk.style(theme::block).into();
            }
            Side::Chat => {
                let Self { t, chat, snapshot, showing, .. } = self;
                ChatView {
                    t,
                    chat,
                    snapshot,
                    showing,
                    wish: super::menu::Wish::Room,
                    friend: None,
                    later: None,
                    width: super::files::WIDTH,
                    members: &[],
                    dark: self.dark,
                }
                .view()
            }
        };
        container(content).width(PANEL).height(Fill).clip(true).style(theme::block).into()
    }

    /// Quem está na sala, como está a conexão e o que o anfitrião pode fazer.
    fn list(self) -> Element<'a, Message> {
        let t = &self.t.room;
        let role = self.role();
        let approval = role.can(Action::ReviewArrivals).then(|| {
            widgets::option(t.approval, t.approval_hint, self.snapshot.approval, Message::Approval)
        });
        let renew = role.can(Action::RenewInvite).then(|| {
            small(t.renew, Kind::Secondary, theme::LARGE).width(Fill).on_press(Message::RenewInvite)
        });
        let name = role.can(Action::RenameRoom).then(|| {
            let changed = clean_name(self.room_name);
            let changed = !changed.is_empty() && changed != self.snapshot.room;
            let save = changed.then_some(Message::RenameRoom);
            let name = widgets::input(&self.snapshot.room, self.room_name, Message::RoomName)
                .on_submit_maybe(save.clone());
            let save = action(t.save_name, Kind::Secondary, 84.0).on_press_maybe(save);
            widgets::field(t.room_name, row![name, save].spacing(8))
        });
        let claim = (self.is_owner && !self.snapshot.is_host).then(|| {
            let claim = small(t.claim, Kind::Secondary, theme::LARGE);
            let claim = claim.width(Fill).on_press(Message::ClaimRoom);
            column![claim, caption(t.claim_hint)].spacing(6)
        });
        let code = self
            .code
            .map(|code| column![caption((t.my_code)(code)), caption(t.code_hint)].spacing(2));
        let below =
            |content: Element<'a, Message>| container(content).padding(Padding::default().top(12));
        let people = self.snapshot.people.iter().enumerate();
        let people = people.map(|(index, person)| self.entry(index + 1, person));
        let count = (self.snapshot.people.len() + 1).to_string();
        let content = column![title(t.people_button), caption((t.people)(&count))]
            .spacing(4)
            .push(space::vertical().height(8))
            .push(column(people).spacing(8))
            .push((self.absent > 0).then(|| below(self.call_all())))
            .push(name.map(|field| below(field.into())))
            .push(claim.map(|claim| below(claim.into())))
            .push(approval.map(below))
            .push(renew.map(|button| below(button.into())))
            .push(code.map(|code| below(code.into())));
        scroll(container(content).padding(16))
    }

    fn entry(self, index: usize, person: &'a Person) -> Element<'a, Message> {
        let t = &self.t.room;
        let state = match person.path {
            Some(path) if person.connected => {
                let path = match path {
                    Path::Local => t.path_local,
                    Path::Internet => t.path_internet,
                    Path::Relayed => t.path_relayed,
                };
                (t.quality)(
                    path,
                    &self
                        .pings
                        .of(person.id)
                        .map_or_else(|| "…".to_owned(), |ping| ping.to_string()),
                    &format!("{:.0}", person.loss()),
                )
            }
            _ if person.returning => t.returning.to_owned(),
            _ => t.connecting.to_owned(),
        };
        let is_owner = person.identity.is_some() && person.identity == self.snapshot.owner;
        let percent = volume_of(self.known, self.audio, person);
        let doubt = self
            .doubted
            .contains(&person.id)
            .then(|| caption(t.doubt_short).style(theme::tinted(|c| c.warning)));
        let blocked = is_blocked(self.known, person)
            .then(|| caption(self.t.safety.is_blocked).style(theme::tinted(|c| c.danger)));
        let code = person.identity.map(|key| caption((t.their_code)(&code(key))));
        let checked = person.identity.filter(|key| is_checked(self.known, *key));
        let checked = checked.map(|_| caption(t.checked).style(theme::tinted(|c| c.success)));
        let unproven =
            person.unproven.then(|| caption(t.unproven_short).style(theme::tinted(|c| c.warning)));
        let name = row![text(&person.name).size(14).font(fonts::BOLD)]
            .push(self.is_host(person).then(|| caption(t.host)))
            .push(is_owner.then(|| caption(t.owner)))
            .push((person.reduced > 0).then(|| {
                caption(format!("−{}%", person.reduced)).style(theme::tinted(|c| c.warning))
            }))
            .push(space::horizontal())
            .push(icons::icon(Icon::Sound, 13.0, |c| c.secondary))
            .push(caption(format!("{percent}%")))
            .spacing(6)
            .align_y(Center);
        let voice = voice_of(person, self.heard);
        let who = row![
            avatar(&person.name, index, 36.0, voice, self.portraits.of(Some(person.id))),
            column![name, caption(state)]
                .push(code)
                .push(checked)
                .push(unproven)
                .push(doubt)
                .push(blocked)
                .spacing(2)
        ]
        .spacing(10)
        .align_y(Center);
        let role = self.role();
        let screen = person.stream.screen.map(|_| {
            let label =
                if person.watched.screen { self.t.share.unwatch } else { self.t.share.watch };
            let watch = StageMessage::Watch(Feed::Screen, person.id, !person.watched.screen);
            small(label, Kind::Secondary, 0.0).width(Fill).on_press(Message::Stage(watch))
        });
        let camera = person.stream.camera.map(|_| {
            let t = &self.t.camera;
            let label = if person.watched.camera { t.hide } else { t.show };
            let watch = StageMessage::Watch(Feed::Camera, person.id, !person.watched.camera);
            small(label, Kind::Secondary, 0.0).width(Fill).on_press(Message::Stage(watch))
        });
        let actions = role.can(Action::RemovePerson).then(|| {
            let make_host = person.connected.then_some(Message::MakeHost(person.id));
            row![
                small(t.remove, Kind::Secondary, 96.0)
                    .on_press(Message::Ask(Question::Remove(person.id))),
                small(t.make_host, Kind::Secondary, 0.0).width(Fill).on_press_maybe(make_host),
            ]
            .spacing(8)
        });
        let target = Target::Person(person.id);
        let who = stage::known_by(container(who).width(Fill), Some(person.id));
        let who = with_menu(who, target);
        let content = column![who].push(screen).push(camera).push(actions).spacing(10);
        spot(container(content).padding(10).width(Fill).style(theme::panel), target)
    }

    fn confirm(self, question: Question) -> Element<'a, Message> {
        let t = &self.t.room;
        let (heading, detail, yes) = match question {
            Question::EndRoom => (t.end_title.to_owned(), t.end_text, t.end),
            Question::Remove(id) => {
                let name = self.who(id).map_or("", |person| &person.name);
                ((t.remove_title)(name), t.remove_text, t.remove)
            }
            Question::Block(id) => {
                let s = &self.t.safety;
                let name = self.who(id).map_or("", |person| &person.name);
                ((s.block_title)(name), s.block_text, s.block)
            }
        };
        let heading = row![
            icons::icon(Icon::Warning, 24.0, |c| c.danger),
            text(heading).size(18).font(fonts::BOLD)
        ];
        let content = column![
            heading.spacing(10).align_y(Center),
            widgets::quiet(detail),
            footer(
                action(self.t.actions.cancel, Kind::Secondary, theme::MEDIUM)
                    .on_press(Message::Never),
                action(yes, Kind::Danger, theme::LARGE).on_press(Message::Confirm),
            ),
        ]
        .spacing(16);
        dialog::over(self.frost, card(content).max_width(480), Some(Message::Never))
    }
}

/// Mensagem que acabou de chegar, no canto, sem empurrar nada. Clicar abre o chat.
fn preview<'a>((who, words): (&'a str, &'a str)) -> Element<'a, Message> {
    let who = row![
        icons::icon(Icon::Chat, 14.0, |c| c.info),
        text(who).size(12).font(fonts::BOLD).wrapping(text::Wrapping::None)
    ]
    .spacing(6)
    .align_y(Center);
    let words = text(words).size(13).wrapping(text::Wrapping::WordOrGlyph);
    let note = container(column![who, words].spacing(3)).padding([10, 12]).width(PANEL).clip(true);
    let note = mouse_area(note.style(theme::panel))
        .on_press(Message::ToggleSide(Side::Chat))
        .interaction(iced::mouse::Interaction::Pointer);
    let note = opaque(unfold(1.0, note));
    container(note).padding(16).align_right(Fill).align_bottom(Fill).into()
}

/// Botão com explicação ao passar o mouse.
/// Um botão da barra de controles. Sem espaço, fica só com o ícone, e o nome aparece com o mouse em
/// cima.
fn named<'a>(
    icon: Icon,
    label: &'a str,
    kind: Kind,
    width: f32,
    finish: impl FnOnce(Button<'a, Message>) -> Button<'a, Message>,
) -> Element<'a, Message> {
    if width > Dock::ICON {
        let size = (width, theme::CONTROL_LARGE);
        return finish(with_icon(icon, label, (13.0, 8.0), kind, size)).into();
    }
    let small = button(iced::widget::center(mark(icon, 18.0))).kind(kind).padding(0);
    hinted(finish(small.width(Dock::ICON).height(Dock::ICON)), label)
}

pub fn hinted<'a>(
    button: Button<'a, Message>,
    why: impl text::IntoFragment<'a>,
) -> Element<'a, Message> {
    hint(button, why, hint::Side::Above)
}

struct Tile<'a> {
    name: &'a str,
    index: usize,
    voice: Voice,
    photo: Option<&'a Handle>,
    badge: Option<&'a str>,
    /// Latência em milissegundos, e o que ela quer dizer.
    ping: Option<(u32, &'a str)>,
    waiting: Option<&'a str>,
    status: Status,
    /// O que quer dizer a redução, se houver.
    reduced: Option<String>,
    size: Size,
    /// Dos outros, e como mudar. O meu fica em Opções.
    volume: Option<(u16, &'a str)>,
}

/// Até aqui, conversar é como estar ao lado. Daqui ao segundo, dá para notar. Acima, atrapalha.
const GOOD_PING: u32 = 80;
const BAD_PING: u32 = 180;

impl<'a> Tile<'a> {
    fn view(self) -> Element<'a, Message> {
        let small = self.size.height < 150.0;
        let tiny = self.size.height < 90.0;
        let label = |text: &'a str, color: Pick| {
            let words = widgets::caption(text).style(theme::tinted(color));
            container(words).padding([4, 8]).style(theme::badge(color))
        };
        let status = |icon, color: Pick| {
            let mark = icons::icon(icon, 14.0, color);
            container(mark).padding(5).style(theme::badge(color))
        };
        let Status { deafened, reduced, .. } = self.status;
        let reduced = self.reduced.map(|why| {
            let words = caption(format!("−{reduced}%")).style(theme::tinted(|c| c.warning));
            let mark = icons::icon(Icon::Headphones, 14.0, |c| c.warning);
            let badge = row![].push((!tiny).then_some(mark)).push(widgets::level(words));
            let badge = container(badge.spacing(5).align_y(Center)).padding([4, 7]);
            hint(badge.style(theme::badge(|c| c.warning)), why, hint::Side::Above)
        });
        let ping = self.ping.filter(|_| !tiny).map(|(ping, why)| {
            let color: Pick = match ping {
                0..GOOD_PING => |c| c.success,
                GOOD_PING..BAD_PING => |c| c.warning,
                _ => |c| c.danger,
            };
            let words = caption(format!("{ping} ms")).style(theme::tinted(color));
            let ping = container(words).padding([4, 7]).style(theme::badge(color));
            hint(ping, why, hint::Side::Above)
        });
        let top = row![]
            .push(ping)
            .push((!tiny).then(|| self.badge.map(|badge| label(badge, |c| c.secondary))).flatten())
            .push(space::horizontal())
            .push((!small).then(|| self.waiting.map(|text| label(text, |c| c.warning))).flatten())
            .push((small && self.waiting.is_some()).then(|| status(Icon::Pulse, |c| c.warning)));
        // No cartão pequeno não cabe. Ali o volume fica em Pessoas.
        let volume = self.volume.filter(|_| !small).map(|(percent, why)| {
            let percent = caption(format!("{percent}%")).style(theme::tinted(|c| c.text));
            let sound = icons::icon(Icon::Sound, 14.0, |c| c.text);
            let badge = row![sound, widgets::level(percent)].spacing(5).align_y(Center);
            let badge = container(badge).padding([4, 8]).style(theme::badge(|c| c.secondary));
            hint(badge, why, hint::Side::Above)
        });
        let top = top.push(volume).spacing(6);
        let name = text(self.name)
            .size(if tiny { 12 } else { 14 })
            .font(fonts::BOLD)
            .wrapping(text::Wrapping::None);
        let name = row![name, space::horizontal(),]
            .push(reduced)
            .push(self.status.mic().map(|color| status(Icon::MicOff, color)))
            .push(deafened.then(|| status(Icon::HeadphonesOff, |c| c.danger)))
            .spacing(6)
            .align_y(Bottom);
        let initials = {
            let face = avatar(
                self.name,
                self.index,
                if tiny {
                    26.0
                } else if small {
                    40.0
                } else {
                    // Acompanha o cartão, que cresce com a janela.
                    (self.size.height * 0.33).clamp(56.0, 96.0)
                },
                // Quem mostra a voz é o contorno do cartão.
                Voice::Quiet,
                self.photo,
            );
            // No menor cartão, o apelido precisa da parte de baixo só para ele.
            if tiny {
                container(face).center_x(Fill).height(Fill)
            } else {
                container(face).center(Fill)
            }
        };
        let words = column![top, space::vertical(), name].width(Fill).height(Fill);
        let content = stack![initials, words];
        let content = container(content).padding(if small { 5 } else { 9 });
        container(content)
            .padding(3)
            .width(self.size.width)
            .height(self.size.height)
            .clip(true)
            .style(theme::tile(self.voice))
            .into()
    }
}

/// Maior cartão que deixa todos à vista, sem passar do tamanho confortável.
#[allow(clippy::cast_precision_loss)]
fn tile_size(count: usize, area: Size) -> Size {
    const LARGEST: f32 = 460.0;
    const SMALLEST: f32 = 80.0;
    const SHAPE: f32 = 0.65;
    let (width, height) = (area.width - 32.0, area.height - 32.0);
    let fit = |columns: usize| {
        let rows = count.div_ceil(columns);
        let by_width = (width - GAP * (columns - 1) as f32) / columns as f32;
        let by_height = (height - GAP * (rows - 1) as f32) / rows as f32 / SHAPE;
        by_width.min(by_height)
    };
    let best = (1..=count).map(fit).fold(0.0, f32::max).clamp(SMALLEST, LARGEST).floor();
    Size::new(best, (best * SHAPE).floor())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everyone_fits_on_the_stage() {
        // Palcos da menor à maior janela.
        for area in [
            Size::new(824.0, 200.0),
            Size::new(840.0, 290.0),
            Size::new(1092.0, 390.0),
            Size::new(1280.0, 620.0),
        ] {
            for count in 1..=15_usize {
                let tile = tile_size(count, area);
                let columns = ((area.width - 32.0 + GAP) / (tile.width + GAP)).floor();
                #[allow(clippy::cast_precision_loss)]
                let rows = (count as f32 / columns).ceil();
                let height = rows * tile.height + (rows - 1.0) * GAP;
                assert!(height <= area.height - 32.0, "{count} em {area:?}: {tile:?}");
            }
        }
    }
}
