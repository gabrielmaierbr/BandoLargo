//! Tela inicial: à esquerda, os servidores e quem está em cada canal de voz. No centro, entrar ou
//! criar, o que está acontecendo agora e as salas. À direita, os amigos.

use std::collections::HashSet;

use bandolargo_hub::{Channel, Member, Phase, VoiceChannel};
use bandolargo_i18n::Texts;
use bandolargo_network::{Mood, PublicKey};
use bandolargo_session::MuteState;
use bandolargo_storage::{Bond, KnownPerson, SavedRoom, SavedServer};
use iced::widget::image::Handle;
use iced::widget::{column, container, responsive, row, space, text};
use iced::{Center, Element, Fill, Padding};

use super::button::{Button, button, mark};
use super::call::hinted;
use super::friends::{self, FriendsMessage, FriendsView, PANEL};
use super::hubs::{HubView, status, tool};
use super::icons::{self, Icon};
use super::menu::{self, Item, Target};
use super::motion::enter;
use super::shell::{GAP, Mini, Shell, clock, voice_tools};
use super::theme::{self, Kind, Voice};
use super::widgets::{action, avatar, caption, card, faces, footer, input, shorten, title};
use super::{dialog, fonts, hint, widgets};
use crate::app::{CallPlace, HubDialog, HubLive, HubMessage, HubPage, Hubs, Message, my_menu};
use crate::chat::Author;
use crate::portraits::Portraits;

/// Abaixo desta largura, a lista da esquerda vira uma faixa só de ícones.
const ROOMY: f32 = 1080.0;
const CENTER: f32 = 880.0;
/// Salas lado a lado, a partir desta largura do centro.
const PAIR: f32 = 560.0;
/// Lugares com gente, três por linha, a partir desta.
const TRIO: f32 = 600.0;
/// De cada pessoa neles, e quantas cabem.
const FACE: f32 = 28.0;
const MOST_FACES: usize = 5;
/// Altura de uma conversa recente.
const TALK: f32 = 56.0;
/// Sem isto no centro, a lista de amigos dá lugar.
const NARROWEST: f32 = 400.0;
/// De cada servidor na faixa, e na lista.
const LARGE: f32 = 40.0;
const SMALL: f32 = 32.0;

#[derive(Clone, Copy)]
pub struct Home<'a> {
    pub t: &'a Texts,
    pub dark: bool,
    pub nickname: &'a str,
    pub portraits: &'a Portraits,
    pub invite: &'a str,
    pub bad_invite: bool,
    pub rooms: &'a [SavedRoom],
    /// Segundos desde 1970.
    pub now: u64,
    /// Sala que a pessoa talvez queira esquecer.
    pub forgetting: Option<usize>,
    /// Sala com o nome sendo trocado, e o que já foi escrito.
    pub renaming: Option<(usize, &'a str)>,
    /// Quem eu sou: só dou nome às salas que criei.
    pub me: Option<PublicKey>,
    /// Salas com gente agora, pela chave.
    pub open: &'a HashSet<String>,
    /// A sala em que estou, pela chave.
    pub here: Option<&'a str>,
    pub friends: FriendsView<'a>,
    /// Como apareço, e se falo e ouço. Fora de uma chamada, vale para a próxima.
    pub mood: Mood,
    /// A frase do meu perfil. Vazia, não há.
    pub phrase: &'a str,
    pub mute: MuteState,
    /// O volume dos sons que o grupo toca, de 0 a 100.
    pub group_volume: u8,
    /// O jogo aberto agora.
    pub game: Option<&'a bandolargo_video::Game>,
    /// Nos canais de voz, só quem é amigo aparece.
    pub only_friends: bool,
    pub servers: &'a [SavedServer],
    pub hubs: &'a Hubs,
    /// A chamada em andamento.
    pub mini: Option<Mini<'a>>,
    /// Quem já esteve comigo, com o volume de cada um.
    pub known: &'a [KnownPerson],
    /// Quantos estão com o programa aberto, se já se sabe.
    pub online: Option<u32>,
}

/// Conversas à mostra, duas por linha.
const MOST_TALKS: usize = 6;

/// Uma conversa, com o que há de mais novo primeiro.
struct Talking<'a> {
    face: Element<'a, Message>,
    name: String,
    is_new: bool,
    at: u64,
    /// O que se escreveu por último.
    last: Option<Spoken<'a>>,
    open: Message,
}

struct Spoken<'a> {
    who: &'a str,
    what: String,
    /// Segundos desde 1970.
    at: u64,
}

/// O texto em uma linha só ou, sem ele, os nomes dos arquivos.
fn spoken<'a>(text: &str, files: impl Iterator<Item = &'a str>) -> String {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.is_empty() { files.collect::<Vec<_>>().join(", ") } else { words }
}

const fn go(page: Option<HubPage>) -> Message {
    Message::Hub(HubMessage::Go(page))
}

const fn open(dialog: HubDialog) -> Message {
    Message::Hub(HubMessage::Open(Some(dialog)))
}

fn badge<'a>(count: usize) -> Element<'a, Message> {
    let count = if count > 99 { "99+".to_owned() } else { count.to_string() };
    container(text(count).size(11).font(fonts::BOLD))
        .padding([2, 6])
        .style(theme::badge(|c| c.accent))
        .into()
}

fn live_dot<'a>() -> Element<'a, Message> {
    container(space()).width(10).height(10).style(theme::dot(Some(Mood::Online))).into()
}

/// A última mensagem que vi neste canal.
pub fn seen(saved: &SavedServer, channel: i64) -> i64 {
    saved.seen.get(&channel.to_string()).copied().unwrap_or(0)
}

/// Os nomes que cabem, e quantos faltam.
fn names<'a>(all: impl Iterator<Item = &'a str>) -> String {
    const SHOWN: usize = 4;
    let all: Vec<_> = all.collect();
    let shown: Vec<_> = all.iter().take(SHOWN).map(|name| shorten(name, 16)).collect();
    let more = all.len().saturating_sub(SHOWN);
    let more = if more > 0 { format!(" +{more}") } else { String::new() };
    format!("{}{more}", shown.join(", "))
}

impl<'a> Home<'a> {
    pub fn view(self) -> Element<'a, Message> {
        let shell = Shell { home: self, server: None, roomy: ROOMY, is_start: true };
        let body = responsive(move |size| {
            let center = shell.center(size);
            let has_friends = center - PANEL - GAP >= NARROWEST;
            let middle = self.center(if has_friends { center - PANEL - GAP } else { center });
            let middle = widgets::scroll(middle);
            // Sem lugar para os dois, a conversa aberta fica no lugar do centro.
            let is_talking = !has_friends && self.friends.circle.open.is_some();
            let friends = (has_friends || is_talking).then(|| self.friends.view());
            let middle = (!is_talking).then(|| enter(1_u64, middle));
            shell.around(size, self.counter(), row![].push(middle).push(friends).spacing(GAP))
        });
        body.into()
    }

    /// Quantos estão com o programa aberto agora. Só o número.
    fn counter(self) -> Element<'a, Message> {
        let Some(count) = self.online else { return space().into() };
        let dot = container(space()).width(10).height(10).style(theme::dot(Some(Mood::Online)));
        let words = widgets::caption((self.t.hub.online)(&count.to_string()));
        let words = words.wrapping(text::Wrapping::None);
        let counter = row![dot, widgets::level(words)].spacing(7).align_y(Center);
        counter.into()
    }

    /// As páginas de servidor, com o que esta tela já sabe.
    pub fn hub(self) -> HubView<'a> {
        let Self { t, hubs, servers, me, portraits, .. } = self;
        HubView { t, hubs, servers, me, portraits, home: self }
    }

    // ---------- à esquerda

    fn server_face(self, index: usize, saved: &SavedServer, size: f32) -> Element<'a, Message> {
        let key = self.hubs.lives.get(index).and_then(|live| live.state.key);
        let photo = key.and_then(|key| self.portraits.of_member(key));
        avatar(&saved.name, index + 1, size, Voice::Quiet, photo)
    }

    /// Sem endereço ainda não há o que abrir.
    fn page_of(index: usize, saved: &SavedServer) -> HubPage {
        if saved.address.is_empty() { HubPage::Manage(index) } else { HubPage::Talk(index) }
    }

    fn unread(self, index: usize, saved: &SavedServer) -> usize {
        self.hubs.lives.get(index).map_or(0, |live| live.unread(saved))
    }

    /// O canal de voz em que estou.
    pub fn voice_place(self) -> Option<(usize, i64)> {
        self.mini?.place
    }

    /// A conversa escrita do canal de voz em que estou: o servidor, o canal, e se há algo por ler.
    pub fn voice_talk(self) -> Option<(usize, &'a Channel, bool)> {
        let (index, voice) = self.mini?.place?;
        let live = self.hubs.lives.get(index)?;
        let voice = live.state.voices.iter().find(|it| it.id == voice)?;
        let talk = voice.talk.as_ref()?;
        Some((index, talk, talk.last > seen(self.servers.get(index)?, talk.id)))
    }

    /// Quem está neste canal de voz, com o lugar de cada um entre os membros.
    pub fn talking(live: &'a HubLive, voice: &'a VoiceChannel) -> Vec<(usize, &'a Member)> {
        let members = live.state.members.iter().enumerate();
        members.filter(|(_, member)| voice.people.contains(&member.key)).collect()
    }

    /// Os canais de voz com gente, e quem está neles. Quem escolheu só ver amigos não vê os outros.
    fn busy(
        self,
        live: &'a HubLive,
    ) -> impl Iterator<Item = (&'a VoiceChannel, Vec<(usize, &'a Member)>)> {
        let is_shown =
            move |key| !self.only_friends || Some(key) == self.me || self.friends.knows(key);
        live.state.voices.iter().filter_map(move |voice| {
            let mut people = Self::talking(live, voice);
            people.retain(|(_, member)| is_shown(member.key));
            (!people.is_empty()).then_some((voice, people))
        })
    }

    /// Os servidores, e quem está conversando em cada um.
    pub fn list(self) -> Element<'a, Message> {
        let label = text(self.t.hub.title).size(12).font(fonts::BOLD);
        let label = label.style(theme::tinted(|c| c.secondary));
        let head = row![label, space::horizontal(), self.add(theme::CONTROL_SMALL)];
        let head = container(head.align_y(Center)).padding(Padding::from([0, 8]).top(2));
        let mut rows = vec![head.into()];
        if self.servers.is_empty() {
            let choices =
                [(self.t.hub.join, HubDialog::Enter), (self.t.hub.create, HubDialog::Create)];
            let choices = choices.map(|(label, page)| {
                let choice = widgets::small(label, Kind::Secondary, 0.0).width(Fill);
                choice.on_press(open(page)).into()
            });
            rows.push(container(column(choices).spacing(8)).padding(8).into());
        }
        for (index, saved) in self.servers.iter().enumerate() {
            rows.push(self.server(index, saved));
            let live = self.hubs.lives.get(index).filter(|live| live.state.phase == Phase::Open);
            let voices = live.into_iter().flat_map(|live| {
                let hub = self.hub();
                self.busy(live).map(move |(voice, people)| hub.voice(index, voice, people, false))
            });
            let voices: Vec<_> = voices.collect();
            if !voices.is_empty() {
                rows.push(container(column(voices)).padding(Padding::ZERO.left(26)).into());
            }
        }
        widgets::scroll(container(column(rows).spacing(4)).padding(10))
    }

    /// Embaixo de tudo, do começo ao fim da coluna.
    pub fn me(self) -> Element<'a, Message> {
        let status = if self.phrase.is_empty() {
            friends::mood_line(self.t, Some(self.mood), "")
        } else {
            friends::phrase_line(self.phrase, 20)
        };
        let words = container(column![self.my_name(), status].spacing(1)).width(Fill).clip(true);
        let who = row![self.my_face(36.0), words].spacing(10).align_y(Center);
        let who = button(container(who).center_y(Fill))
            .kind(Kind::Quiet)
            .padding([0, 6])
            .width(Fill)
            .height(theme::CONTROL_LARGE)
            .on_press(my_menu());
        let who = menu::opener(who, Target::Me);
        let [mic, all] = voice_tools(self.t, self.mute).map(|(tool, label)| hinted(tool, label));
        let tools = row![mic, all, self.gear()].spacing(2);
        let me = row![who, tools].spacing(4).align_y(Center).padding(9);
        container(me).width(Fill).style(theme::block).into()
    }

    /// Só a foto, onde não há lugar para o nome.
    pub fn my_tile(self) -> Element<'a, Message> {
        let me = button(iced::widget::center(self.my_face(LARGE)))
            .kind(Kind::Quiet)
            .padding(0)
            .width(LARGE + 8.0)
            .height(LARGE + 8.0)
            .on_press(my_menu());
        menu::opener(me, Target::Me)
    }

    fn add(self, size: f32) -> Element<'a, Message> {
        let add =
            button(iced::widget::center(mark(Icon::Plus, 16.0)))
                .kind(Kind::Quiet)
                .padding(0)
                .width(size)
                .height(size)
                .on_press_maybe((self.servers.len() < SavedServer::MOST).then_some(Message::Menu(
                    Some(menu::Menu { target: Target::Servers, at: None }),
                )));
        let add = hinted(add, self.t.hub.add);
        if self.servers.len() < SavedServer::MOST {
            menu::opener(add, Target::Servers)
        } else {
            add
        }
    }

    /// Entrar em um que já existe, ou criar o meu.
    pub fn server_options(self) -> (String, Vec<Item<'a>>) {
        let t = &self.t.hub;
        let items = vec![
            Item::Action(t.join, open(HubDialog::Enter)),
            Item::Action(t.create, open(HubDialog::Create)),
        ];
        (t.title.to_owned(), items)
    }

    pub fn gear(self) -> Element<'a, Message> {
        let gear = tool(Icon::Gear, Kind::Quiet).on_press(Message::OpenSettings);
        hinted(gear, self.t.home.settings)
    }

    fn my_face(self, size: f32) -> Element<'a, Message> {
        let face = avatar(self.nickname, 0, size, Voice::Quiet, self.portraits.of(None));
        let dot = container(space()).width(12).height(12).style(theme::dot(Some(self.mood)));
        let dot = container(dot).align_right(Fill).align_bottom(Fill);
        container(iced::widget::stack![face, dot]).width(size).height(size).into()
    }

    fn my_name(self) -> Element<'a, Message> {
        let name = if self.has_name() { self.nickname } else { self.t.settings.no_name };
        text(shorten(name, 16)).size(14).font(fonts::BOLD).wrapping(text::Wrapping::None).into()
    }

    /// Uma linha da lista: imagem ou ícone, nome e detalhe.
    fn line(
        face: Element<'a, Message>,
        name: String,
        detail: Element<'a, Message>,
        end: Option<Element<'a, Message>>,
    ) -> Button<'a, Message> {
        let name = text(name).size(13).font(fonts::SEMIBOLD).wrapping(text::Wrapping::None);
        let words = container(column![name, detail].spacing(1)).width(Fill).clip(true);
        let line = row![face, words].push(end).spacing(10).align_y(Center);
        button(container(line).center_y(Fill))
            .kind(Kind::Quiet)
            .padding([0, 8])
            .width(Fill)
            .height(theme::CONTROL_LARGE)
    }

    fn server(self, index: usize, saved: &'a SavedServer) -> Element<'a, Message> {
        let live = self.hubs.lives.get(index);
        let detail = match status(self.t, saved, live) {
            Some((words, color)) => caption(shorten(words, 26)).style(theme::tinted(color)),
            None => {
                let members = live.map_or(0, |live| {
                    live.state.members.iter().filter(|member| member.online).count()
                });
                caption((self.t.hub.online)(&members.to_string()))
            }
        };
        let detail = detail.wrapping(text::Wrapping::None).into();
        let unread = Some(self.unread(index, saved)).filter(|unread| *unread > 0).map(badge);
        let face = self.server_face(index, saved, SMALL);
        Self::line(face, shorten(&saved.name, 20), detail, unread)
            .on_press(go(Some(Self::page_of(index, saved))))
            .into()
    }

    fn room(self, index: usize, room: &'a SavedRoom) -> Element<'a, Message> {
        let (icon, color): (_, theme::Pick) =
            if room.favorite { (Icon::Star, |c| c.accent) } else { (Icon::Clock, |c| c.secondary) };
        let icon = container(icons::icon(icon, 15.0, color)).center(SMALL);
        let is_open = self.open.contains(&room.key);
        let detail = if is_open || room.people.is_empty() {
            self.ago(room)
        } else {
            format!("{} · {}", self.ago(room), names(room.people.iter().map(String::as_str)))
        };
        let detail = caption(shorten(&detail, 24)).wrapping(text::Wrapping::None);
        let line =
            Self::line(icon.into(), shorten(&room.name, 23), detail.into(), is_open.then(live_dot));
        let line = line.on_press(Message::Reopen(index));
        let target = Target::Room(index);
        let more = tool(Icon::More, Kind::Quiet)
            .on_press(Message::Menu(Some(menu::Menu { target, at: None })));
        let more = menu::opener(hinted(more, self.t.home.more), target);
        let room = container(row![line, more].spacing(4).align_y(Center));
        menu::spot(room.padding(4).style(theme::inset), target)
    }

    /// Só os ícones: na janela estreita, e ao lado dos canais.
    pub fn rail(self, shown: Option<usize>) -> Element<'a, Message> {
        let center = |content: Element<'a, Message>| container(content).center_x(Fill).into();
        let tile = |face: Element<'a, Message>, is_shown, name: String, press: Option<Message>| {
            let tile = button(iced::widget::center(face))
                .kind(if is_shown { Kind::Selected } else { Kind::Quiet })
                .padding(0)
                .width(LARGE + 8.0)
                .height(LARGE + 8.0)
                .on_press_maybe(press);
            hint::hint(tile, name, hint::Side::Below)
        };
        let mut rows: Vec<Element<'a, Message>> = Vec::new();
        for (index, saved) in self.servers.iter().enumerate() {
            let face = self.server_face(index, saved, LARGE);
            let press = Some(go(Some(Self::page_of(index, saved))));
            let view = tile(face, shown == Some(index), shorten(&saved.name, 40), press);
            let unread = self.unread(index, saved);
            let badge = (unread > 0).then(|| {
                container(badge(unread)).align_right(LARGE + 8.0).align_bottom(LARGE + 8.0)
            });
            rows.push(center(iced::widget::stack![view].push(badge).into()));
        }
        rows.push(center(self.add(LARGE)));
        widgets::scroll(container(column(rows).spacing(6)).padding([9, 0]))
    }

    // ---------- no centro

    fn center(self, width: f32) -> Element<'a, Message> {
        let content = column![]
            .push((!self.has_name()).then(|| self.nameless()))
            .push(self.start())
            .push(self.happening(if width >= TRIO { 3 } else { 2 }))
            .extend(self.saved(if width >= PAIR { 2 } else { 1 }))
            .push(self.recent_talks())
            .spacing(GAP)
            .max_width(CENTER);
        container(content).center_x(Fill).into()
    }

    /// As salas fixadas e as recentes.
    fn saved(self, columns: usize) -> impl Iterator<Item = Element<'a, Message>> {
        let groups = [(true, self.t.home.fixed), (false, self.t.home.recent)];
        groups.into_iter().filter_map(move |(favorite, label)| {
            let some = self.rooms.iter().enumerate().filter(|(_, room)| room.favorite == favorite);
            let some: Vec<_> = some.map(|(index, room)| self.room(index, room)).collect();
            let grid = iced::widget::grid(some)
                .columns(columns)
                .spacing(8)
                .height(iced::widget::grid::Sizing::EvenlyDistribute(iced::Shrink));
            let is_empty = self.rooms.iter().all(|room| room.favorite != favorite);
            let rooms = card(column![title(label), grid].spacing(10)).width(Fill);
            (!is_empty).then(|| rooms.into())
        })
    }

    fn configure(self) -> Element<'a, Message> {
        let configure = action(self.t.settings.configure, Kind::Primary, theme::LARGE);
        configure.on_press(Message::OpenProfile).into()
    }

    fn nameless(self) -> Element<'a, Message> {
        let words = widgets::quiet(self.t.home.nickname_hint).width(Fill);
        card(row![words, self.configure()].spacing(16).align_y(Center)).width(Fill).into()
    }

    /// Entrar com um convite, ou criar uma sala.
    fn start(self) -> Element<'a, Message> {
        let t = &self.t.home;
        let ready = self.has_invite();
        let invite = row![
            input(t.invite_hint, self.invite, Message::Invite)
                .on_submit_maybe(ready.then_some(Message::PrepareJoin)),
            action(t.paste, Kind::Secondary, theme::SMALL).on_press(Message::Paste),
        ]
        .spacing(8);
        let warning = self.bad_invite.then(|| {
            text(t.bad_invite).size(12).font(fonts::MEDIUM).style(theme::tinted(|c| c.danger))
        });
        // A principal é a que dá para fazer agora.
        let (join, create) = if self.has_invite() {
            (Kind::Primary, Kind::Secondary)
        } else {
            (Kind::Secondary, Kind::Primary)
        };
        let join = action(t.join_room, join, theme::LARGE)
            .on_press_maybe(ready.then_some(Message::PrepareJoin));
        let create = action(t.create, create, theme::LARGE).on_press(Message::PrepareRoom);
        let buttons = row![space::horizontal(), join, create].spacing(10);
        let content = column![title(t.join_title), invite].push(warning).push(buttons);
        card(content.spacing(12)).width(Fill).into()
    }

    /// Esquecer uma sala ou trocar o nome dela, no meio da tela.
    pub fn question(self, frost: Option<&Handle>) -> Option<Element<'a, Message>> {
        let (card, close) = match (self.forgetting, self.renaming) {
            (Some(index), _) => (self.forget(index)?, Message::AskForget(None)),
            (_, Some((index, name))) => (self.rename(index, name), Message::AskRename(None)),
            _ => return None,
        };
        Some(dialog::over(frost, container(card).width(440), Some(close)))
    }

    fn rename(self, index: usize, name: &'a str) -> Element<'a, Message> {
        let t = &self.t.home;
        let ready = (!name.trim().is_empty()).then_some(Message::RenameSaved);
        let old = self.rooms.get(index).map_or("", |room| &room.name);
        let field = input(t.rename, name, Message::SavedName).on_submit_maybe(ready.clone());
        let buttons = footer(
            action(self.t.actions.cancel, Kind::Secondary, theme::MEDIUM)
                .on_press(Message::AskRename(None)),
            action(self.t.hub.save, Kind::Primary, theme::MEDIUM).on_press_maybe(ready),
        );
        card(column![title(old), field, buttons].spacing(14)).width(Fill).into()
    }

    fn forget(self, index: usize) -> Option<Element<'a, Message>> {
        let t = &self.t.home;
        let room = self.rooms.get(index)?;
        let buttons = footer(
            action(self.t.actions.cancel, Kind::Secondary, theme::MEDIUM)
                .on_press(Message::AskForget(None)),
            action(t.forget, Kind::Danger, theme::MEDIUM).on_press(Message::Forget(index)),
        );
        let words = widgets::quiet(t.forget_text);
        Some(card(column![title(&room.name), words, buttons].spacing(14)).width(Fill).into())
    }

    /// Os servidores ligados, com o lugar de cada um na lista.
    fn lives(self) -> impl Iterator<Item = (usize, &'a SavedServer, &'a HubLive)> {
        let all = self.servers.iter().zip(&self.hubs.lives).enumerate();
        all.map(|(index, (saved, live))| (index, saved, live))
            .filter(|(_, _, live)| live.state.phase == Phase::Open)
    }

    /// A chamada em que estou, e quem está comigo.
    fn my_call(self) -> Option<Element<'a, Message>> {
        let mini = self.mini?;
        let place = mini.place.and_then(|(index, _)| Some((index, self.servers.get(index)?)));
        let room = if mini.room.is_empty() { self.t.room.entering } else { mini.room };
        let others = mini.others.iter().enumerate().map(|(index, person)| {
            (person.name.as_str(), index + 1, self.portraits.of(Some(person.id)))
        });
        let people = std::iter::once((self.t.room.you, 0, self.portraits.of(None))).chain(others);
        let people = faces(people.collect(), FACE, MOST_FACES);
        let (face, name, detail) = if let Some((index, saved)) = place {
            (self.server_face(index, saved, LARGE), saved.name.as_str(), shorten(room, 20))
        } else {
            let icon = icons::icon(Icon::Sound, 18.0, |c| c.success);
            (container(icon).center(LARGE).into(), room, clock(mini.lasted))
        };
        let press = (self.t.hub.open, Message::PlaceCall(CallPlace::Large));
        Some(self.now((face, name, detail), people, press))
    }

    /// Onde há gente conversando: a minha chamada primeiro, e depois canais de voz e salas.
    fn happening(self, columns: usize) -> Element<'a, Message> {
        let join = self.t.home.join;
        let mut places: Vec<Element<'a, Message>> = self.my_call().into_iter().collect();
        for (index, saved, live) in self.lives() {
            // Onde já estou está em cima.
            let here = self.mini.and_then(|mini| mini.place);
            let voices = self.busy(live).filter(|(voice, _)| here != Some((index, voice.id)));
            for (voice, people) in voices {
                let people = people.into_iter().map(|(index, member)| {
                    let photo = if Some(member.key) == self.me {
                        self.portraits.of(None)
                    } else {
                        self.portraits.of_member(member.key)
                    };
                    (member.name.as_str(), index + 1, photo)
                });
                let press = Message::Hub(HubMessage::JoinVoice(index, voice.id));
                let face = self.server_face(index, saved, LARGE);
                let words = (face, saved.name.as_str(), shorten(&voice.name, 20));
                places.push(self.now(
                    words,
                    faces(people.collect(), FACE, MOST_FACES),
                    (join, press),
                ));
            }
        }
        for (index, room) in self.rooms.iter().enumerate() {
            if self.open.contains(&room.key) && self.here != Some(&room.key) {
                let icon = if room.favorite { Icon::Star } else { Icon::Clock };
                let face = container(icons::icon(icon, 18.0, |c| c.accent)).center(LARGE);
                // Quem está lá agora só se sabe ao entrar.
                let detail = self.t.home.room_open.to_owned();
                let words = (face.into(), room.name.as_str(), detail);
                let nobody = space().into();
                places.push(self.now(words, nobody, (join, Message::Reopen(index))));
            }
        }
        let head = title(self.t.home.now);
        if places.is_empty() {
            return card(column![head, widgets::quiet(self.t.home.quiet)].spacing(8))
                .width(Fill)
                .into();
        }
        let grid = iced::widget::grid(places)
            .columns(columns)
            .spacing(8)
            .height(iced::widget::grid::Sizing::EvenlyDistribute(iced::Shrink));
        card(column![head, grid].spacing(12)).width(Fill).into()
    }

    /// Um lugar com gente: o que é, quem está nele, e como entrar.
    fn now(
        self,
        (face, name, detail): (Element<'a, Message>, &'a str, String),
        people: Element<'a, Message>,
        (label, press): (&'a str, Message),
    ) -> Element<'a, Message> {
        let name = text(name).size(14).font(fonts::BOLD).wrapping(text::Wrapping::None);
        let detail = caption(detail).wrapping(text::Wrapping::None);
        let words = column![name, detail].spacing(2);
        let head = row![face, container(words).width(Fill).clip(true)].spacing(10);
        let people = container(people).center_y(FACE);
        let join = widgets::small(label, Kind::Open, 0.0).width(Fill);
        let join = join.on_press(press);
        let content = column![head.align_y(Center), people, join].spacing(10);
        container(content).padding(10).width(Fill).style(theme::panel).into()
    }

    /// O que se escreveu por último, nos servidores e com os amigos. A mais nova vem antes.
    fn talks(self) -> Vec<Talking<'a>> {
        let mut all = Vec::new();
        for (index, saved, live) in self.lives() {
            let unread: Vec<_> = live.unread_channels(saved).map(|channel| channel.id).collect();
            for channel in &live.state.channels {
                let pages = live.state.pages.get(&channel.id);
                let mut said = pages.into_iter().flat_map(|pages| pages.all.iter().rev());
                let last = said.next().map(|said| {
                    let is_mine = Some(said.author) == self.me;
                    let files = said.post.files.iter().map(|file| file.name.as_str());
                    Spoken {
                        who: if is_mine { self.t.room.you } else { &said.name },
                        what: spoken(said.text(), files),
                        // O relógio de quem escreveu pode estar adiantado.
                        at: (said.post.at / 1000).min(self.now),
                    }
                });
                let is_new = unread.contains(&channel.id);
                if last.is_none() && !is_new {
                    continue;
                }
                let name = shorten(&saved.name, 24);
                all.push(Talking {
                    face: self.server_face(index, saved, LARGE),
                    name: format!("{name} · # {}", shorten(&channel.name, 24)),
                    is_new,
                    // Por ler e ainda sem o texto, é novidade de agora.
                    at: last.as_ref().map_or(self.now, |line| line.at),
                    last,
                    open: Message::Hub(HubMessage::OpenChannel(index, channel.id)),
                });
            }
        }
        let friends = self.friends.friends.iter().enumerate();
        for (index, friend) in friends.filter(|(_, friend)| friend.bond == Bond::Friends) {
            let Ok(key) = friend.key.parse::<PublicKey>() else { continue };
            let Some(talk) = self.friends.circle.talk(key) else { continue };
            let Some(line) = talk.chat.lines.last() else { continue };
            let at =
                line.since.unwrap_or_else(|| self.now.saturating_sub(line.at.elapsed().as_secs()));
            let last = Some(Spoken {
                who: match line.author {
                    Author::Me(_) => self.t.room.you,
                    Author::Peer(_) => &friend.name,
                },
                what: spoken(&line.text, line.files.iter().map(|file| file.name.as_str())),
                at,
            });
            let photo = self.friends.photo(Some(key), self.friends.circle.lives.get(&key));
            all.push(Talking {
                face: avatar(&friend.name, index + 1, LARGE, Voice::Quiet, photo),
                name: shorten(&friend.name, 40),
                is_new: talk.chat.unread > 0,
                at,
                last,
                open: Message::Friends(FriendsMessage::Open(key)),
            });
        }
        all.sort_by_key(|talk| std::cmp::Reverse(talk.at));
        all.truncate(MOST_TALKS);
        all
    }

    /// As conversas recentes, duas por linha, com o que se escreveu por último.
    fn recent_talks(self) -> Option<Element<'a, Message>> {
        let talks = self.talks().into_iter().map(|talk| {
            let name = text(talk.name).size(14).font(fonts::BOLD).wrapping(text::Wrapping::None);
            let when = talk
                .last
                .as_ref()
                .map(|line| caption(self.moment(line.at)).wrapping(text::Wrapping::None));
            let head = row![container(name).width(Fill).clip(true)]
                .push(when)
                .push(talk.is_new.then(live_dot))
                .spacing(8)
                .align_y(Center);
            let last = talk.last.map(|line| {
                let words = format!("{}: {}", shorten(line.who, 16), shorten(&line.what, 80));
                let words = caption(words).wrapping(text::Wrapping::None);
                container(words).width(Fill).clip(true)
            });
            let words = column![head].push(last).spacing(2).width(Fill);
            let line = row![talk.face, words].spacing(10).align_y(Center);
            button(container(line).center_y(Fill))
                .kind(Kind::Quiet)
                .padding([0, 8])
                .width(Fill)
                .height(TALK)
                .on_press(talk.open)
                .into()
        });
        let talks: Vec<_> = talks.collect();
        if talks.is_empty() {
            return None;
        }
        let grid = iced::widget::grid(talks)
            .columns(2)
            .spacing(8)
            .height(iced::widget::grid::Sizing::EvenlyDistribute(iced::Shrink));
        let head = title(self.t.home.talks);
        Some(card(column![head, grid].spacing(10)).width(Fill).into())
    }

    /// Hoje, a hora. Antes disso, há quantos dias.
    fn moment(self, at: u64) -> String {
        let t = &self.t.home;
        let day = |at| bandolargo_window::local_moment(at).map(|it| (it.year, it.month, it.day));
        if day(at) == day(self.now) || at > self.now {
            return bandolargo_window::local_moment(at)
                .map_or_else(String::new, |it| format!("{:02}:{:02}", it.hour, it.minute));
        }
        match (self.now - at) / 86_400 {
            0 | 1 => t.day_ago.to_owned(),
            days => (t.days_ago)(&days.to_string()),
        }
    }

    fn ago(self, room: &SavedRoom) -> String {
        let t = &self.t.home;
        let hours = self.now.saturating_sub(room.last) / 3600;
        match (hours, hours / 24) {
            (0, _) => t.just_now.to_owned(),
            (hours, 0) => (t.hours_ago)(&hours.to_string()),
            (_, 1) => t.day_ago.to_owned(),
            (_, days) => (t.days_ago)(&days.to_string()),
        }
    }

    fn has_name(self) -> bool {
        !self.nickname.trim().is_empty()
    }

    fn has_invite(self) -> bool {
        !self.invite.trim().is_empty()
    }

    /// O que dá para fazer com uma sala da lista.
    pub fn room_options(self, index: usize) -> Option<(String, Vec<Item<'a>>)> {
        let t = &self.t.home;
        let room = self.rooms.get(index)?;
        let is_open = self.open.contains(&room.key);
        let label = if is_open || room.is_locked() { t.join } else { t.reopen };
        let owner = room.owner.as_ref().and_then(|owner| owner.parse::<PublicKey>().ok());
        // Com gente lá, o nome é o que a sala já tem.
        let is_mine = owner.is_some() && owner == self.me && !is_open;
        let keep = if room.favorite { t.unfavorite } else { t.favorite };
        let mut items = Vec::new();
        items.push(Item::Action(label, Message::Reopen(index)));
        items.push(Item::Action(keep, Message::Favorite(index)));
        items.extend(is_mine.then_some(Item::Action(t.rename, Message::AskRename(Some(index)))));
        items.push(Item::Danger(t.forget, Message::AskForget(Some(index))));
        Some((shorten(&room.name, 24), items))
    }
}
