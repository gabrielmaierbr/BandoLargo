//! Tela inicial: à esquerda, os servidores e quem está em cada canal de voz. No centro, entrar ou
//! criar, o que está acontecendo agora e as salas. À direita, os amigos.

use std::collections::HashSet;

use iced::widget::image::Handle;
use iced::widget::{column, container, responsive, row, space, text};
use iced::{Center, Element, Fill, Padding};
use nekoyobu_hub::{Channel, Member, Phase, VoiceChannel};
use nekoyobu_i18n::Texts;
use nekoyobu_network::{Mood, PublicKey};
use nekoyobu_session::MuteState;
use nekoyobu_storage::{Bond, KnownPerson, SavedRoom, SavedServer};

use super::button::{Button, button, mark};
use super::call::hinted;
use super::friends::{self, FriendsMessage, FriendsView, PANEL};
use super::hubs::{HubView, status, tool};
use super::icons::{self, Icon};
use super::menu::{self, Item, Target};
use super::motion::enter;
use super::shell::{GAP, Mini, Shell, clock, line, voice_tools};
use super::theme::{self, Kind, Voice};
use super::veil::{blurred, reveal};
use super::widgets::{action, avatar, caption, card, faces, footer, input, shorten, title};
use super::{dialog, fonts, hint, widgets};
use crate::app::{
    CallPlace, HubDialog, HubLive, HubMessage, HubPage, Hubs, Message, Unread, my_menu,
};
use crate::chat::Author;
use crate::portraits::Portraits;

/// Abaixo desta largura, a lista da esquerda vira uma faixa só de ícones.
const ROOMY: f32 = 1080.0;
const CENTER: f32 = 880.0;
/// Salas lado a lado, e o convite e o botão em uma linha, a partir desta largura do centro.
const PAIR: f32 = 560.0;
/// Entre uma parte da tela e outra.
const APART: f32 = 18.0;
/// De cada pessoa em um lugar com gente, e quantas cabem.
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
    /// Quando algo foi colado no campo.
    pub pasted: Option<std::time::Instant>,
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
    /// A lista de amigos por cima de uma conversa acabou de fechar.
    pub friends_leave: bool,
    /// Como apareço, e se falo e ouço. Fora de uma chamada, vale para a próxima.
    pub mood: Mood,
    /// A frase do meu perfil. Vazia, não há.
    pub phrase: &'a str,
    pub mute: MuteState,
    /// O volume dos sons que o grupo toca, de 0 a 100.
    pub group_volume: u8,
    /// E da música dos bots.
    pub music_volume: u8,
    /// O jogo aberto agora.
    pub game: Option<&'a nekoyobu_video::Game>,
    /// Nos canais de voz, só quem é amigo aparece.
    pub only_friends: bool,
    /// As conversas recentes ficam desfocadas até o mouse chegar.
    pub blurs: bool,
    pub servers: &'a [SavedServer],
    pub hubs: &'a Hubs,
    /// A chamada em andamento.
    pub mini: Option<Mini<'a>>,
    /// Quem já esteve comigo, com o volume de cada um.
    pub known: &'a [KnownPerson],
    /// Quantos estão com o programa aberto, se já se sabe.
    pub online: Option<u32>,
}

/// Conversas à mostra.
const MOST_TALKS: usize = 6;

/// Uma conversa, com o que há de mais novo primeiro.
struct Talking<'a> {
    face: Element<'a, Message>,
    name: String,
    unread: usize,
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

/// Quantas mensagens há por ler, em amarelo.
pub fn badge<'a>(waiting: Unread) -> Option<Element<'a, Message>> {
    waiting.is_some().then(|| widgets::tally(waiting.to_string()))
}

fn live_dot<'a>() -> Element<'a, Message> {
    container(space()).width(10).height(10).style(theme::dot(Some(Mood::Online))).into()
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
        let is_start = self.friends.large().is_none();
        let shell = Shell { home: self, server: None, roomy: ROOMY, is_start };
        let body = responsive(move |size| {
            let center = shell.center(size);
            let has_friends = center - PANEL - GAP >= NARROWEST;
            // Sem lugar para os dois, a conversa aberta fica sempre no meio.
            let is_talking = !is_start || !has_friends;
            let talk = is_talking.then(|| self.friends.middle()).flatten();
            let middle = talk.unwrap_or_else(|| {
                let middle = if has_friends { center - PANEL - GAP } else { center };
                enter(1_u64, widgets::scroll(self.center(middle)))
            });
            let friends = has_friends.then(|| self.friends.beside());
            shell.around(size, self.counter(), row![middle].push(friends).spacing(GAP))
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

    pub fn unread(self, index: usize, saved: &SavedServer) -> Unread {
        let who = (self.me, &self.friends.circle.quiet);
        self.hubs.lives.get(index).map_or(Unread::default(), |live| live.unread(saved, who))
    }

    /// O canal de voz em que estou.
    pub fn voice_place(self) -> Option<(usize, i64)> {
        self.mini?.place
    }

    /// A conversa escrita do canal de voz em que estou: o servidor, o canal, e quanto há por ler.
    pub fn voice_talk(self) -> Option<(usize, &'a Channel, Unread)> {
        let (index, voice) = self.mini?.place?;
        let live = self.hubs.lives.get(index)?;
        let voice = live.state.voices.iter().find(|it| it.id == voice)?;
        let talk = voice.talk.as_ref()?;
        let who = (self.me, &self.friends.circle.quiet);
        Some((index, talk, live.unread_in(self.servers.get(index)?, talk, who)))
    }

    /// Quem está neste canal de voz, com o lugar de cada um entre os membros.
    pub fn talking(live: &'a HubLive, voice: &'a VoiceChannel) -> Vec<(usize, &'a Member)> {
        let members = live.state.members.iter().enumerate();
        members.filter(|(_, member)| voice.people.contains(&member.key)).collect()
    }

    /// Os canais de voz com gente, e quem está neles. Quem escolheu só ver os que têm amigos vê neles
    /// também as outras pessoas.
    fn busy(
        self,
        live: &'a HubLive,
    ) -> impl Iterator<Item = (&'a VoiceChannel, Vec<(usize, &'a Member)>)> {
        let counts =
            move |key| !self.only_friends || Some(key) == self.me || self.friends.knows(key);
        live.state.voices.iter().filter_map(move |voice| {
            let people = Self::talking(live, voice);
            people.iter().any(|(_, member)| counts(member.key)).then_some((voice, people))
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
                // Recolhido, some só a lista de quem está nele.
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
                let members = live.map_or(0, |live| live.state.online());
                caption((self.t.hub.online)(&members.to_string()))
            }
        };
        let detail = detail.wrapping(text::Wrapping::None).into();
        let unread = badge(self.unread(index, saved));
        let quiet = || icons::icon(Icon::BellOff, 14.0, |c| c.secondary).into();
        let end = unread.or_else(|| saved.is_all_quiet().then(quiet));
        let face = self.server_face(index, saved, SMALL);
        let line = Self::line(face, shorten(&saved.name, 20), detail, end)
            .on_press(go(Some(Self::page_of(index, saved))));
        menu::spot(line, Target::Server(index))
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
        menu::spot(room.padding(6).style(theme::panel), target)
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
            let badge = badge(self.unread(index, saved))
                .map(|badge| container(badge).align_right(LARGE + 8.0).align_bottom(LARGE + 8.0));
            let view = iced::widget::stack![view].push(badge);
            rows.push(center(menu::spot(view, Target::Server(index))));
        }
        rows.push(center(self.add(LARGE)));
        widgets::scroll(container(column(rows).spacing(6)).padding([9, 0]))
    }

    // ---------- no centro

    fn center(self, width: f32) -> Element<'a, Message> {
        let content = column![]
            .push((!self.has_name()).then(|| self.nameless()))
            .push(self.start(width >= PAIR))
            .push(self.happening(width >= PAIR))
            .extend(self.saved(if width >= PAIR { 2 } else { 1 }))
            .push(self.recent_talks())
            .spacing(APART)
            .max_width(CENTER);
        container(content).center_x(Fill).padding(Padding::ZERO.bottom(APART)).into()
    }

    /// Uma parte da tela: o nome dela solto em cima, e o que há embaixo.
    fn part(
        name: &'a str,
        beside: Option<Element<'a, Message>>,
        end: Option<Element<'a, Message>>,
        content: impl Into<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        let head = row![title(name)].push(beside).push(space::horizontal()).push(end);
        let head = head.spacing(10).align_y(Center).height(theme::CONTROL_SMALL);
        column![container(head).padding([0, 4]), content.into()].spacing(8).into()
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
            (!is_empty).then(|| Self::part(label, None, None, grid))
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
    /// `is_wide`: tudo cabe em uma linha.
    fn start(self, is_wide: bool) -> Element<'a, Message> {
        let t = &self.t.home;
        let ready = self.has_invite();
        let press = if ready { Message::PrepareJoin } else { Message::PrepareRoom };
        let invite = row![
            input(t.invite_hint, self.invite, Message::Invite).on_submit(press.clone()),
            super::done::done(Icon::Paste, self.pasted, t.paste, theme::CONTROL, Message::Paste),
        ]
        .spacing(8);
        let warning = self.bad_invite.then(|| {
            text(t.bad_invite).size(12).font(fonts::MEDIUM).style(theme::tinted(|c| c.danger))
        });
        // Um botão só: com um convite no campo, entra na sala dele. Sem nada, cria uma.
        let label = if ready { t.join_room } else { t.create };
        let go = action(label, Kind::Primary, if is_wide { theme::MEDIUM } else { theme::LARGE });
        let go = go.on_press(press);
        let content = column![title(t.join_title)];
        let content = if is_wide {
            content.push(invite.push(go)).push(warning)
        } else {
            content.push(invite).push(warning).push(row![space::horizontal(), go])
        };
        card(content.spacing(14)).width(Fill).into()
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
    fn my_call(self, is_wide: bool) -> Option<Element<'a, Message>> {
        let mini = self.mini?;
        let place = mini.place.and_then(|(index, _)| Some((index, self.servers.get(index)?)));
        let room = if mini.room.is_empty() { self.t.room.entering } else { mini.room };
        let mine = if self.mute.is_deafened() || self.mute.is_mic_muted() || !mini.am_speaking {
            Voice::Quiet
        } else {
            Voice::Speaking
        };
        let others = mini.others.iter().enumerate().map(|(index, person)| {
            let voice = super::stage::voice_of(person, mini.heard);
            (person.name.as_str(), index + 1, self.portraits.of(Some(person.id)), voice)
        });
        let me = (self.t.room.you, 0, self.portraits.of(None), mine);
        let people = std::iter::once(me).chain(others).collect();
        let time = clock(mini.lasted);
        let (face, name, detail) = if let Some((index, saved)) = place {
            let detail = format!("{} · {time}", shorten(room, 20));
            (self.server_face(index, saved, LARGE), saved.name.as_str(), detail)
        } else {
            let icon = icons::icon(Icon::Sound, 18.0, |c| c.success);
            (container(icon).center(LARGE).into(), room, time)
        };
        let press = (self.t.hub.back_to_call, Message::PlaceCall(CallPlace::Large));
        Some(self.now((face, name, detail), people, press, is_wide))
    }

    /// Onde há gente conversando: a minha chamada primeiro, e depois canais de voz e salas.
    fn happening(self, is_wide: bool) -> Element<'a, Message> {
        let join = self.t.home.join;
        let mut places: Vec<Element<'a, Message>> = self.my_call(is_wide).into_iter().collect();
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
                    (member.name.as_str(), index + 1, photo, Voice::Quiet)
                });
                let press = Message::Hub(HubMessage::JoinVoice(index, voice.id));
                let face = self.server_face(index, saved, LARGE);
                let words = (face, saved.name.as_str(), shorten(&voice.name, 20));
                places.push(self.now(words, people.collect(), (join, press), is_wide));
            }
        }
        for (index, room) in self.rooms.iter().enumerate() {
            if self.open.contains(&room.key) && self.here != Some(&room.key) {
                let icon = if room.favorite { Icon::Star } else { Icon::Clock };
                let face = container(icons::icon(icon, 18.0, |c| c.accent)).center(LARGE);
                // Quem está lá agora só se sabe ao entrar.
                let detail = self.t.home.room_open.to_owned();
                let words = (face.into(), room.name.as_str(), detail);
                let press = (join, Message::Reopen(index));
                places.push(self.now(words, Vec::new(), press, is_wide));
            }
        }
        let name = self.t.home.now;
        if places.is_empty() {
            let quiet = card(widgets::quiet(self.t.home.quiet)).width(Fill);
            return Self::part(name, None, None, quiet);
        }
        let words = text(self.t.home.live).size(12).font(fonts::SEMIBOLD);
        let dot = container(space()).width(8).height(8);
        let dot = dot.style(|theme: &iced::Theme| container::Style {
            border: iced::border::rounded(2),
            ..theme::plain(|c| c.success)(theme)
        });
        let live = row![dot, widgets::level(words)].spacing(6).align_y(Center);
        let live = container(live).padding([4, 9]).style(theme::badge(|c| c.success));
        Self::part(name, Some(live.into()), None, column(places).spacing(8))
    }

    /// Um lugar com gente: o que é, quem está nele, e como entrar.
    fn now(
        self,
        (face, name, detail): (Element<'a, Message>, &'a str, String),
        people: Vec<widgets::Face<'a>>,
        (label, press): (&'a str, Message),
        is_wide: bool,
    ) -> Element<'a, Message> {
        let name = text(shorten(name, 32)).size(15).font(fonts::BOLD);
        let name = name.wrapping(text::Wrapping::None);
        let words: Element<'a, Message> = if is_wide {
            let soft = |words: String| {
                let words = text(words).size(14).wrapping(text::Wrapping::None);
                words.style(theme::tinted(|c| c.secondary))
            };
            row![name, soft("·".into()), soft(detail)].spacing(6).align_y(Center).into()
        } else {
            column![name, caption(detail).wrapping(text::Wrapping::None)].spacing(1).into()
        };
        let head = row![face, container(words).width(Fill).clip(true)].spacing(12);
        let people = (!people.is_empty()).then(|| {
            let count = match people.len() {
                1 => self.t.home.one_here.to_owned(),
                count => (self.t.home.people_here)(&count.to_string()),
            };
            let count = caption(count).wrapping(text::Wrapping::None);
            row![faces(people, FACE, MOST_FACES), count].spacing(10).align_y(Center)
        });
        let join = widgets::small(label, Kind::Open, theme::MEDIUM).on_press(press);
        let left = column![head.align_y(Center)].push(people).spacing(12).width(Fill);
        let content = container(row![left, join].spacing(12).align_y(Center));
        content.padding([14, 16]).width(Fill).style(theme::panel).into()
    }

    /// O que se escreveu por último em cada conversa particular. A mais nova vem antes.
    fn talks(self) -> Vec<Talking<'a>> {
        let mut all = Vec::new();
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
                what: spoken(
                    &crate::marks::plain(&line.text),
                    line.files.iter().map(|file| file.name.as_str()),
                ),
                at,
            });
            let photo = self.friends.photo(Some(key), self.friends.circle.lives.get(&key));
            let live = self.friends.circle.lives.get(&key).filter(|live| live.is_online());
            let mood = live.and_then(|live| live.mood()).filter(|mood| mood.is_visible());
            let dot = container(space()).width(12).height(12).style(theme::dot(mood));
            let dot = container(dot).align_right(Fill).align_bottom(Fill);
            let face = avatar(&friend.name, index + 1, LARGE, Voice::Quiet, photo);
            let face = container(iced::widget::stack![face, dot]).width(LARGE).height(LARGE);
            all.push(Talking {
                face: face.into(),
                name: shorten(&friend.name, 40),
                unread: talk.chat.unread,
                at,
                last,
                open: Message::Friends(FriendsMessage::Expand(key)),
            });
        }
        all.sort_by_key(|talk| std::cmp::Reverse(talk.at));
        all.truncate(MOST_TALKS);
        all
    }

    /// As conversas recentes, com o que se escreveu por último.
    fn recent_talks(self) -> Option<Element<'a, Message>> {
        let talks = self.talks().into_iter().map(|talk| {
            let when = talk.last.as_ref().map(|line| self.moment(line.at));
            let last = talk
                .last
                .map(|line| format!("{}: {}", shorten(line.who, 16), shorten(&line.what, 80)));
            let head = |name| {
                let when = when.clone().map(|it| caption(it).wrapping(text::Wrapping::None));
                let head = row![name].push(when);
                head.spacing(8).align_y(Center)
            };
            let hidden = self.blurs.then(|| {
                let name = blurred(talk.name.clone(), 14.0, fonts::BOLD, |c| c.text);
                let last =
                    last.clone().map(|last| blurred(last, 12.0, fonts::REGULAR, |c| c.secondary));
                column![head(name)].push(last).spacing(2).width(Fill)
            });
            let name = text(talk.name).size(14).font(fonts::BOLD).wrapping(text::Wrapping::None);
            let last = last.map(|last| {
                let last = caption(last).wrapping(text::Wrapping::None);
                container(last).width(Fill).clip(true)
            });
            let shown = column![head(container(name).width(Fill).clip(true).into())];
            let shown = shown.push(last).spacing(2).width(Fill);
            let words = match hidden {
                Some(hidden) => reveal(hidden, shown),
                None => shown.into(),
            };
            let unread = widgets::count(talk.unread);
            let line = row![talk.face, words].push(unread).spacing(12).align_y(Center);
            button(container(line).center_y(Fill))
                .kind(Kind::Quiet)
                .padding([0, 8])
                .width(Fill)
                .height(TALK)
                .on_press(talk.open)
                .into()
        });
        let talks: Vec<Element<'a, Message>> = talks.collect();
        if talks.is_empty() {
            return None;
        }
        // Uma linha fina entre uma e outra.
        let mut list = column![].spacing(5);
        for (at, talk) in talks.into_iter().enumerate() {
            list = list.push((at > 0).then(line)).push(talk);
        }
        let (icon, hint) = if self.blurs {
            (Icon::EyeOff, self.t.home.talks_show)
        } else {
            (Icon::Eye, self.t.home.talks_blur)
        };
        let blur = super::hubs::tool(icon, Kind::Quiet).on_press(Message::BlurTalks(!self.blurs));
        let blur = super::hint::hint(blur, hint, super::hint::Side::Above);
        let list = container(list).padding(6).width(Fill).style(theme::panel);
        Some(Self::part(self.t.home.talks, None, Some(blur), list))
    }

    /// Hoje, a hora. Antes disso, há quantos dias.
    fn moment(self, at: u64) -> String {
        let t = &self.t.home;
        let day = |at| nekoyobu_window::local_moment(at).map(|it| (it.year, it.month, it.day));
        if day(at) == day(self.now) || at > self.now {
            return nekoyobu_window::local_moment(at)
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
