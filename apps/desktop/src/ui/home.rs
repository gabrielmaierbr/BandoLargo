//! Tela inicial: à esquerda, os servidores e quem está em cada canal de voz. No centro, entrar ou
//! criar, o que está acontecendo agora e as salas. À direita, os amigos.

use std::collections::HashSet;

use bandolargo_hub::{Member, Phase, VoiceChannel};
use bandolargo_i18n::Texts;
use bandolargo_network::PublicKey;
use bandolargo_storage::{Bond, SavedRoom, SavedServer};
use iced::widget::{column, container, responsive, row, space, text};
use iced::{Center, Element, Fill, Padding};

use super::button::{Button, button, mark};
use super::call::{CallView, hinted};
use super::friends::{FriendsMessage, FriendsView, PANEL};
use super::hubs::{HubView, status, tool};
use super::icons::{self, Icon};
use super::menu::{self, Item, Target};
use super::motion::enter;
use super::shell::{GAP, Mini, Shell, line};
use super::theme::{self, Kind, Voice};
use super::widgets::{action, avatar, caption, card, footer, input, shorten, title};
use super::{fonts, hint, widgets};
use crate::app::{CallPlace, HubDialog, HubLive, HubMessage, HubPage, Hubs, Message};
use crate::chat::Author;
use crate::portraits::Portraits;

/// Abaixo desta largura, a lista da esquerda vira uma faixa só de ícones.
const ROOMY: f32 = 1080.0;
const CENTER: f32 = 880.0;
/// Salas lado a lado, a partir desta largura do centro.
const PAIR: f32 = 560.0;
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
    pub welcome: bool,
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
    /// Nos canais de voz, só quem é amigo aparece.
    pub only_friends: bool,
    pub servers: &'a [SavedServer],
    pub hubs: &'a Hubs,
    /// A chamada em andamento.
    pub mini: Option<Mini<'a>>,
}

/// Conversas à mostra, e linhas ao todo quando são poucas.
const MOST_TALKS: usize = 6;
const MOST_LINES: usize = 6;

/// Uma conversa, com o que há de mais novo primeiro.
struct Talking<'a> {
    face: Element<'a, Message>,
    name: String,
    is_new: bool,
    at: u64,
    lines: Vec<Spoken<'a>>,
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
    container(space()).width(10).height(10).style(theme::dot(true)).into()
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
            shell.around(size, space(), row![].push(middle).push(friends).spacing(GAP))
        });
        body.into()
    }

    /// As páginas de servidor, com o que esta tela já sabe.
    pub fn hub(self, beside: Option<CallView<'a>>) -> HubView<'a> {
        let Self { t, hubs, servers, me, portraits, .. } = self;
        HubView { t, hubs, servers, me, portraits, home: self, beside }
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
                let hub = self.hub(None);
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
        let who = row![self.my_face(36.0), self.my_name()].spacing(10).align_y(Center);
        let who = button(container(who).center_y(Fill))
            .kind(Kind::Quiet)
            .padding([0, 6])
            .width(Fill)
            .height(theme::CONTROL_LARGE)
            .on_press(Message::OpenProfile);
        let who = hint::hint(who, self.t.settings.configure, hint::Side::Above);
        let me = row![who, self.gear()].spacing(6).align_y(Center).padding(9);
        container(me).width(Fill).style(theme::block).into()
    }

    /// Só a foto, onde não há lugar para o nome.
    pub fn my_tile(self) -> Element<'a, Message> {
        let me = button(iced::widget::center(self.my_face(LARGE)))
            .kind(Kind::Quiet)
            .padding(0)
            .width(LARGE + 8.0)
            .height(LARGE + 8.0)
            .on_press(Message::OpenProfile);
        hint::hint(me, self.t.settings.configure, hint::Side::Above)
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
        avatar(self.nickname, 0, size, Voice::Quiet, self.portraits.of(None))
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
        let line = line.on_press_maybe(self.has_name().then_some(Message::Reopen(index)));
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
            .push(self.welcome.then(|| self.greeting()))
            .push((!self.has_name() && !self.welcome).then(|| self.nameless()))
            .push(self.start())
            .push(self.renaming.map(|(index, name)| self.rename(index, name)))
            .push(self.forgetting.and_then(|index| self.forget(index)))
            .push(self.happening())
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

    fn greeting(self) -> Element<'a, Message> {
        let words = column![
            text(self.t.home.welcome).size(18).font(fonts::BOLD),
            widgets::quiet(self.t.home.welcome_text),
        ]
        .spacing(4);
        let head = row![icons::symbol(self.dark, 64.0), words].spacing(16).align_y(Center);
        // Sem nome não dá para entrar: configurar vira o próximo passo.
        let next = (!self.has_name()).then(|| footer(space().width(0), self.configure()));
        card(column![head].push(next).spacing(16)).width(Fill).into()
    }

    fn nameless(self) -> Element<'a, Message> {
        let words = widgets::quiet(self.t.home.nickname_hint).width(Fill);
        card(row![words, self.configure()].spacing(16).align_y(Center)).width(Fill).into()
    }

    /// Entrar com um convite, ou criar uma sala.
    fn start(self) -> Element<'a, Message> {
        let t = &self.t.home;
        let ready = self.has_invite() && self.has_name();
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
        let join = action(t.join, join, theme::MEDIUM)
            .on_press_maybe(ready.then_some(Message::PrepareJoin));
        let create = action(t.create, create, theme::LARGE)
            .on_press_maybe(self.has_name().then_some(Message::PrepareRoom));
        let buttons = row![space::horizontal(), join, create].spacing(10);
        card(column![invite].push(warning).push(buttons).spacing(12)).width(Fill).into()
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
        let (face, name) = if let Some((index, saved)) = place {
            let name = format!("{} · {}", shorten(&saved.name, 24), shorten(room, 20));
            (self.server_face(index, saved, LARGE), name)
        } else {
            let icon = icons::icon(Icon::Sound, 18.0, |c| c.success);
            (container(icon).center(LARGE).into(), shorten(room, 40))
        };
        let others = mini.others.iter().map(|person| person.name.as_str());
        let people = names(std::iter::once(self.t.room.you).chain(others));
        Some(self.now(face, name, people, (self.t.hub.open, Message::PlaceCall(CallPlace::Large))))
    }

    /// Onde há gente conversando: a minha chamada primeiro, e depois canais de voz e salas.
    fn happening(self) -> Element<'a, Message> {
        let join = self.t.home.join;
        let mut rows: Vec<Element<'a, Message>> = self.my_call().into_iter().collect();
        for (index, saved, live) in self.lives() {
            // Onde já estou está em cima.
            let here = self.mini.and_then(|mini| mini.place);
            let voices = self.busy(live).filter(|(voice, _)| here != Some((index, voice.id)));
            for (voice, people) in voices {
                let people = names(people.iter().map(|(_, member)| member.name.as_str()));
                let name = format!("{} · {}", shorten(&saved.name, 24), shorten(&voice.name, 20));
                let press = Message::Hub(HubMessage::JoinVoice(index, voice.id));
                let face = self.server_face(index, saved, LARGE);
                rows.push(self.now(face, name, people, (join, press)));
            }
        }
        for (index, room) in self.rooms.iter().enumerate() {
            if self.open.contains(&room.key) && self.here != Some(&room.key) {
                let icon = if room.favorite { Icon::Star } else { Icon::Clock };
                let face = container(icons::icon(icon, 18.0, |c| c.accent)).center(LARGE);
                // Quem está lá agora só se sabe ao entrar.
                let people = self.t.home.room_open.to_owned();
                let name = shorten(&room.name, 40);
                rows.push(self.now(face.into(), name, people, (join, Message::Reopen(index))));
            }
        }
        let head = title(self.t.home.now);
        if rows.is_empty() {
            return card(column![head, widgets::quiet(self.t.home.quiet)].spacing(8))
                .width(Fill)
                .into();
        }
        let list = rows
            .into_iter()
            .fold(column![head].spacing(12), |list, row| list.push(line()).push(row));
        card(list).width(Fill).into()
    }

    fn now(
        self,
        face: Element<'a, Message>,
        name: String,
        people: String,
        (label, press): (&'a str, Message),
    ) -> Element<'a, Message> {
        let name = text(name).size(14).font(fonts::BOLD);
        let words = column![name, caption(people)].spacing(3).width(Fill);
        let join = widgets::small(label, Kind::Open, theme::SMALL)
            .on_press_maybe(self.has_name().then_some(press));
        row![face, words, join].spacing(12).align_y(Center).into()
    }

    /// O que se escreveu por último, nos servidores e com os amigos. A mais nova vem antes.
    fn talks(self) -> Vec<Talking<'a>> {
        let mut all = Vec::new();
        for (index, saved, live) in self.lives() {
            let unread: Vec<_> = live.unread_channels(saved).map(|channel| channel.id).collect();
            for channel in &live.state.channels {
                let pages = live.state.pages.get(&channel.id);
                let said = pages.into_iter().flat_map(|pages| pages.all.iter().rev());
                let lines: Vec<_> = said
                    .take(MOST_LINES)
                    .map(|said| {
                        let is_mine = Some(said.author) == self.me;
                        let files = said.post.files.iter().map(|file| file.name.as_str());
                        Spoken {
                            who: if is_mine { self.t.room.you } else { &said.name },
                            what: spoken(&said.post.text, files),
                            // O relógio de quem escreveu pode estar adiantado.
                            at: (said.post.at / 1000).min(self.now),
                        }
                    })
                    .collect();
                let is_new = unread.contains(&channel.id);
                if lines.is_empty() && !is_new {
                    continue;
                }
                let name = shorten(&saved.name, 24);
                all.push(Talking {
                    face: self.server_face(index, saved, LARGE),
                    name: format!("{name} · # {}", shorten(&channel.name, 24)),
                    is_new,
                    // Por ler e ainda sem o texto, é novidade de agora.
                    at: lines.first().map_or(self.now, |line| line.at),
                    lines,
                    open: Message::Hub(HubMessage::OpenChannel(index, channel.id)),
                });
            }
        }
        let friends = self.friends.friends.iter().enumerate();
        for (index, friend) in friends.filter(|(_, friend)| friend.bond == Bond::Friends) {
            let Ok(key) = friend.key.parse::<PublicKey>() else { continue };
            let Some(talk) = self.friends.circle.talk(key) else { continue };
            let lines: Vec<_> = talk
                .chat
                .lines
                .iter()
                .rev()
                .take(MOST_LINES)
                .map(|line| Spoken {
                    who: match line.author {
                        Author::Me(_) => self.t.room.you,
                        Author::Peer(_) => &friend.name,
                    },
                    what: spoken(&line.text, line.files.iter().map(|file| file.name.as_str())),
                    at: line
                        .since
                        .unwrap_or_else(|| self.now.saturating_sub(line.at.elapsed().as_secs())),
                })
                .collect();
            let Some(at) = lines.first().map(|line| line.at) else { continue };
            let photo = self.friends.photo(Some(key), self.friends.circle.lives.get(&key));
            all.push(Talking {
                face: avatar(&friend.name, index + 1, LARGE, Voice::Quiet, photo),
                name: shorten(&friend.name, 40),
                is_new: talk.chat.unread > 0,
                at,
                lines,
                open: Message::Friends(FriendsMessage::Open(key)),
            });
        }
        all.sort_by_key(|talk| std::cmp::Reverse(talk.at));
        all.truncate(MOST_TALKS);
        all
    }

    /// As conversas recentes. Com poucas, cada uma mostra mais.
    fn recent_talks(self) -> Option<Element<'a, Message>> {
        let all = self.talks();
        let each = (MOST_LINES / all.len().max(1)).max(1);
        let rows = all.into_iter().map(|talk| {
            let name = text(talk.name).size(14).font(fonts::BOLD).wrapping(text::Wrapping::None);
            let name = container(name).width(Fill).clip(true);
            let head = row![name].push(talk.is_new.then(live_dot)).spacing(8).align_y(Center);
            // Na ordem em que foram escritas.
            let lines: Vec<_> = talk.lines.into_iter().take(each).collect();
            let height = 38.0 + 18.0 * f32::from(u8::try_from(lines.len()).unwrap_or(1));
            let lines = lines.into_iter().rev().map(|line| {
                let words = format!("{}: {}", shorten(line.who, 16), shorten(&line.what, 120));
                let words = caption(words).wrapping(text::Wrapping::None);
                let words = container(words).width(Fill).clip(true);
                row![words, caption(self.moment(line.at))].spacing(12).into()
            });
            let words = column![head].extend(lines).spacing(2).width(Fill);
            let line = row![talk.face, words].spacing(12).align_y(Center);
            button(container(line).center_y(Fill))
                .kind(Kind::Quiet)
                .padding([0, 8])
                .width(Fill)
                .height(height.max(56.0))
                .on_press(talk.open)
                .into()
        });
        let rows: Vec<_> = rows.collect();
        let head = title(self.t.home.talks);
        (!rows.is_empty()).then(|| card(column![head].extend(rows).spacing(8)).width(Fill).into())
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
        items.extend(self.has_name().then_some(Item::Action(label, Message::Reopen(index))));
        items.push(Item::Action(keep, Message::Favorite(index)));
        items.extend(is_mine.then_some(Item::Action(t.rename, Message::AskRename(Some(index)))));
        items.push(Item::Danger(t.forget, Message::AskForget(Some(index))));
        Some((shorten(&room.name, 24), items))
    }
}
