//! Lista de amigos, à direita, e a conversa com cada um no mesmo lugar.

use std::collections::HashMap;

use iced::widget::image::{Handle, Image};
use iced::widget::{column, container, row, space, stack, text};
use iced::{Center, Element, Fill, Padding};
use nekoyobu_i18n::Texts;
use nekoyobu_network::{Listening, Mood, Playing, PublicKey};
use nekoyobu_storage::{Bond, Folder, Friend};

use super::button::{button, mark};
use super::call::hinted;
use super::chat::{ChatView, Pair};
use super::fonts;
use super::icons::Icon;
use super::menu::{Item, Target, spot, with_menu};
use super::peek::{Whom, peek};
use super::theme::{self, Kind, Pick, Voice};
use super::widgets::{
    action, avatar, caption, card, footer, input, quiet, scroll, shorten, small, title, with_count,
};
use crate::app::{Message, ProfileMessage, mood_name, to_friend};
use crate::friends::{Circle, Doubt, Live, Naming, Trouble};
use crate::past::Past;
use crate::portraits::Portraits;

/// O mesmo dos painéis da chamada.
pub const PANEL: f32 = 300.0;
const FACE: f32 = 36.0;
/// O máximo de uma imagem na conversa do meio da tela.
const LARGE: f32 = 400.0;
pub const FOLDER_FIELD: &str = "pasta";
/// Aceitar e Recusar, lado a lado.
pub const ANSWER: f32 = 126.0;

/// Silenciar as mensagens de alguém, ou trazê-las de volta.
pub fn quiet_item<'a>(t: &'a Texts, circle: &Circle, key: PublicKey) -> Item<'a> {
    if circle.quiet.contains(&key) {
        Item::Action(t.friends.unquiet, send(FriendsMessage::Quiet(key, None)))
    } else {
        Item::More(t.friends.quiet, Target::Quiet(key))
    }
}

/// O pedido de amizade no meio da tela. Um clique fora deixa para depois.
pub fn request<'a>(
    t: &'a Texts,
    (index, friend): (usize, &'a Friend),
    frost: Option<&Handle>,
) -> Element<'a, Message> {
    let f = &t.friends;
    let answer = |yes| send(FriendsMessage::Answer(friend.code.clone(), yes));
    let words = column![
        text(shorten(&friend.name, 26)).size(18).font(fonts::BOLD),
        quiet(f.wants),
        caption(&friend.code)
    ]
    .spacing(3);
    let who = row![avatar(&friend.name, index + 1, 64.0, Voice::Quiet, None), words.width(Fill)];
    let buttons = footer(
        action(f.refuse, Kind::Secondary, theme::MEDIUM).on_press(answer(false)),
        action(f.accept, Kind::Primary, theme::MEDIUM).on_press(answer(true)),
    );
    let content = column![who.spacing(14).align_y(Center), buttons].spacing(20);
    let later = send(FriendsMessage::Later(friend.code.clone()));
    super::dialog::over(frost, card(content).max_width(400), Some(later))
}

#[derive(Debug, Clone)]
pub enum FriendsMessage {
    /// O ID que a pessoa está escrevendo.
    Draft(String),
    Add,
    /// Atende os amigos neste computador, no lugar do outro.
    UseHere,
    /// Alguém de um servidor.
    AddKey(PublicKey),
    CopyId,
    /// Aceita ou recusa o pedido de quem tem este ID.
    Answer(String, bool),
    /// Mostra o pedido de quem tem este ID, para responder.
    Consider(String),
    /// Responde depois, pela lista.
    Later(String),
    /// Abre a conversa, no lugar da lista.
    Open(PublicKey),
    /// Abre a conversa no meio da tela inicial.
    Expand(PublicKey),
    Close,
    /// Pergunta antes de algo sem volta, ou desiste.
    Ask(Option<(String, Doubt)>),
    Remove(String),
    Block(String),
    Report(PublicKey),
    /// Apaga a conversa deste computador.
    Erase(String),
    Erased(bool),
    /// As conversas de antes, da conta com esta chave.
    Recalled(PublicKey, HashMap<PublicKey, Past>),
    /// Chama para a sala em que estou.
    Invite(PublicKey),
    /// Chama para falar agora, em uma sala nova se eu não estiver em uma.
    Call(PublicKey),
    /// Silencia as mensagens por tantos segundos, ou as traz de volta.
    Quiet(PublicKey, Option<u64>),
    /// Prende no alto da lista, ou solta.
    Pin(PublicKey, bool),
    /// Avisar quando ele ficar online.
    Tell(PublicKey, bool),
    /// Põe em uma pasta, pelo nome dela, ou tira.
    File(PublicKey, Option<String>),
    /// Pergunta o nome de uma pasta, nova ou não, ou desiste.
    Name(Option<Naming>),
    FolderName(String),
    SaveFolder,
    /// Abre ou fecha esta pasta.
    Fold(usize),
    /// Quem está nela continua na lista.
    DropFolder(usize),
    /// Liga ou desliga a lista.
    Enable(bool),
}

fn send(message: FriendsMessage) -> Message {
    Message::Friends(message)
}

#[derive(Clone, Copy)]
pub struct FriendsView<'a> {
    pub t: &'a Texts,
    pub is_on: bool,
    /// O meu ID.
    pub code: Option<&'a str>,
    pub portraits: &'a Portraits,
    pub friends: &'a [Friend],
    pub folders: &'a [Folder],
    pub circle: &'a Circle,
    /// Estou em uma sala, e dá para chamar alguém.
    pub can_invite: bool,
    /// Outro computador meu atende os amigos.
    pub elsewhere: bool,
}

/// “Seu ID:”, o ID em destaque e o botão que o copia, em uma linha.
pub fn id_line<'a>(
    t: &'a Texts,
    code: &'a str,
    copied: Option<std::time::Instant>,
    side: f32,
) -> Element<'a, Message> {
    let f = &t.friends;
    let words = text(format!("{}:", f.your_id)).size(13).style(theme::tinted(|c| c.secondary));
    let code = text(code).size(15).font(fonts::BOLD).style(theme::tinted(|c| c.accent));
    let words = row![words, code.wrapping(text::Wrapping::None)].spacing(8).align_y(Center);
    let copy = super::done::done(Icon::Copy, copied, f.copy, side, send(FriendsMessage::CopyId));
    row![words.width(Fill), copy].spacing(8).align_y(Center).into()
}

/// O nome de uma pasta, no meio da tela.
pub fn naming<'a>(
    t: &'a Texts,
    naming: &'a Naming,
    frost: Option<&Handle>,
) -> Element<'a, Message> {
    let f = &t.friends;
    let name = naming.name.trim();
    let is_new = !name.is_empty() && naming.old.as_deref() != Some(name);
    let ready = is_new.then(|| send(FriendsMessage::SaveFolder));
    let field = input(f.folder_name, &naming.name, |name| send(FriendsMessage::FolderName(name)))
        .id(FOLDER_FIELD)
        .on_submit_maybe(ready.clone());
    let head = if naming.old.is_some() { f.folder_rename } else { f.folder_new };
    let close = send(FriendsMessage::Name(None));
    let buttons = footer(
        action(t.actions.cancel, Kind::Secondary, theme::MEDIUM).on_press(close.clone()),
        action(t.hub.save, Kind::Primary, theme::MEDIUM).on_press_maybe(ready),
    );
    let content = column![title(head), field, buttons].spacing(18);
    super::dialog::over(frost, card(content).max_width(400), Some(close))
}

/// Para o movimento saber quando a conversa é outra.
fn number(key: PublicKey) -> u64 {
    key.0.iter().fold(2, |all, it| all * 31 % 1_000_003 + u64::from(*it))
}

impl<'a> FriendsView<'a> {
    /// Mensagens por ler e pedidos de amizade à espera.
    pub fn waiting(self) -> usize {
        self.circle.unread() + wants(self.friends)
    }

    /// Já somos amigos.
    pub fn knows(self, key: PublicKey) -> bool {
        let key = key.to_string();
        self.friends.iter().any(|friend| friend.bond == Bond::Friends && friend.key == key)
    }

    /// Já está na lista, aceito ou não.
    pub fn has(self, key: PublicKey) -> bool {
        let code = nekoyobu_network::code(key);
        self.friends.iter().any(|friend| friend.code == code)
    }

    pub fn view(self) -> Element<'a, Message> {
        let open = self.circle.open.and_then(|key| Some((key, self.circle.lives.get(&key)?)));
        // Abrir e fechar uma conversa troca o que há no painel.
        let (number, content) = match open {
            _ if !self.is_on => (0, self.off()),
            Some((key, live)) => (number(key), self.talk(key, live, false)),
            None => (1, self.list()),
        };
        let content = super::motion::enter(number, content);
        container(content).width(PANEL).height(Fill).clip(true).style(theme::block).into()
    }

    /// A conversa no meio da tela, se houver uma.
    pub fn large(self) -> Option<PublicKey> {
        let open = self.circle.open.filter(|_| self.circle.is_large && self.is_on);
        open.filter(|key| self.circle.lives.contains_key(key))
    }

    /// Na tela inicial: com uma conversa no meio, a lista continua aqui.
    pub fn beside(self) -> Element<'a, Message> {
        if self.large().is_none() {
            return self.view();
        }
        let content = super::motion::enter(1_u64, self.list());
        container(content).width(PANEL).height(Fill).clip(true).style(theme::block).into()
    }

    /// A conversa aberta, ocupando o meio da tela.
    pub fn middle(self) -> Option<Element<'a, Message>> {
        let key = self.circle.open.filter(|_| self.is_on)?;
        let live = self.circle.lives.get(&key)?;
        let talk = super::motion::enter(number(key), self.talk(key, live, true));
        Some(container(talk).width(Fill).height(Fill).clip(true).style(theme::block).into())
    }

    fn off(self) -> Element<'a, Message> {
        let t = &self.t.friends;
        let on = action(t.switch_on, Kind::Secondary, theme::MEDIUM)
            .on_press(send(FriendsMessage::Enable(true)));
        column![title(t.title), quiet(t.off), on].spacing(16).padding(16).into()
    }

    fn live(self, friend: &Friend) -> Option<(PublicKey, &'a Live)> {
        let key = friend.key.parse().ok()?;
        Some((key, self.circle.lives.get(&key)?))
    }

    /// A foto que veio dele ou, sem ligação agora, a de um servidor em que estamos os dois.
    pub fn photo(self, key: Option<PublicKey>, live: Option<&Live>) -> Option<&'a Handle> {
        let photo = live.and_then(|live| self.portraits.of(Some(live.peer?)));
        photo.or_else(|| self.portraits.of_member(key?))
    }

    fn face(
        self,
        name: &str,
        index: usize,
        key: Option<PublicKey>,
        live: Option<&Live>,
        mood: Option<Mood>,
    ) -> Element<'a, Message> {
        let photo = self.photo(key, live);
        let face = avatar(name, index, FACE, Voice::Quiet, photo);
        let dot = container(space()).width(12).height(12).style(theme::dot(mood));
        let dot = container(dot).align_right(Fill).align_bottom(Fill);
        container(stack![face, dot]).width(FACE).height(FACE).into()
    }

    /// Quem eu sou, como adicionar alguém, e todos.
    fn list(self) -> Element<'a, Message> {
        let t = &self.t.friends;
        let circle = self.circle;
        let id = self.code.map(|code| id_line(self.t, code, circle.copied, theme::CONTROL_SMALL));
        let ready = (!circle.draft.trim().is_empty()).then(|| send(FriendsMessage::Add));
        let field = input(t.add_hint, &circle.draft, |text| send(FriendsMessage::Draft(text)));
        let add = row![
            field.on_submit_maybe(ready.clone()),
            action(t.add, Kind::Secondary, theme::SMALL).on_press_maybe(ready),
        ];
        let trouble = circle.trouble.map(|trouble| {
            caption(match trouble {
                Trouble::BadId => t.bad_id,
                Trouble::OwnId => t.own_id,
                Trouble::Already => t.already,
                Trouble::Full => t.full,
            })
            .style(theme::tinted(|c| c.warning))
        });
        let elsewhere = self.elsewhere.then(|| {
            let here = small(t.use_here, Kind::Primary, theme::SMALL);
            let here = here.on_press(send(FriendsMessage::UseHere));
            let words = text(t.elsewhere).size(13).width(Fill);
            let content = row![words, here].spacing(8).align_y(Center);
            container(content).padding(10).width(Fill).style(theme::panel)
        });
        let folder = super::hubs::tool(Icon::Folder, Kind::Quiet)
            .on_press(send(FriendsMessage::Name(Some(Naming::default()))));
        let head = row![title(t.title), space::horizontal(), hinted(folder, t.folder_new)];
        let top = column![head.align_y(Center)]
            .push(elsewhere)
            .push(id)
            .push(column![add.spacing(8)].push(trouble).spacing(6))
            .spacing(14)
            .padding(16);
        let edge = container(space()).width(Fill).height(1).style(theme::plain(|c| c.edge));

        let all = || self.friends.iter().enumerate();
        let with = |bond| all().filter(move |(_, friend)| friend.bond == bond);
        let wants: Vec<_> =
            with(Bond::Wants).map(|(index, friend)| self.wants(index, friend)).collect();
        let asked: Vec<_> = with(Bond::Asked).map(|(_, friend)| self.asked(friend)).collect();
        let is_online =
            |friend: &Friend| self.live(friend).is_some_and(|(_, live)| live.is_online());
        // Os de cada parte, quem está aberto primeiro e, entre iguais, pelo nome.
        let sorted = |wants: &dyn Fn(&Friend) -> bool| {
            let mut some: Vec<_> = with(Bond::Friends).filter(|(_, it)| wants(it)).collect();
            some.sort_by_key(|(_, it)| (!is_online(it), crate::emoji::flat(&it.name)));
            some
        };
        let shown = |some: Vec<(usize, &'a Friend)>| -> Vec<_> {
            some.into_iter().map(|(index, friend)| self.friend(index, friend)).collect()
        };
        // Um fixado aparece uma vez só, no alto, mesmo que esteja em uma pasta.
        let is_loose =
            |it: &Friend| !it.pinned && self.folders.iter().all(|folder| folder.name != it.folder);
        let requests: Vec<_> = wants.into_iter().chain(asked).collect();
        let pinned = shown(sorted(&|it| it.pinned));
        let online = shown(sorted(&|it| is_loose(it) && is_online(it)));
        let offline = shown(sorted(&|it| is_loose(it) && !is_online(it)));
        let head = |name: &'a str, count: String| {
            let name = text(name).size(12).font(fonts::BOLD).style(theme::tinted(|c| c.secondary));
            row![name.wrapping(text::Wrapping::None), caption(count)].spacing(6)
        };
        let part = |name: &'a str, rows: Vec<Element<'a, Message>>| {
            (!rows.is_empty()).then(|| {
                let head = container(head(name, rows.len().to_string()));
                column![head.padding(Padding::ZERO.left(8)), column(rows).spacing(2)].spacing(6)
            })
        };
        let folders = self.folders.iter().enumerate().map(|(index, folder)| {
            let inside = sorted(&|it| !it.pinned && it.folder == folder.name);
            let open = inside.iter().filter(|(_, it)| is_online(it)).count();
            let icon = if folder.folded { Icon::Forward } else { Icon::ChevronDown };
            let icon = super::icons::icon(icon, 11.0, |c| c.secondary);
            let count = format!("{open}/{}", inside.len());
            let line = row![icon, head(&folder.name, count)].spacing(6).align_y(Center);
            let line = button(line)
                .kind(Kind::Quiet)
                .padding([4, 8])
                .width(Fill)
                .on_press(send(FriendsMessage::Fold(index)));
            let rows = container(column(shown(inside)).spacing(2)).padding(Padding::ZERO.top(4));
            let rows = super::motion::fold(folder.folded, rows);
            column![spot(line, Target::Folder(index)), rows].into()
        });
        let is_empty = self.friends.iter().all(|friend| friend.bond == Bond::Refused);
        let list = column![].push(part(t.requests, requests)).push(part(t.pinned, pinned));
        let list = list.extend(folders).push(part(t.online, online)).push(part(t.offline, offline));
        let list = list.spacing(16);
        let list = list.push(is_empty.then(|| container(quiet(t.none)).padding([0, 8])));
        column![top, edge, scroll(container(list).padding([12, 8]))].into()
    }

    /// Alguém quer entrar na lista.
    fn wants(self, index: usize, friend: &'a Friend) -> Element<'a, Message> {
        let t = &self.t.friends;
        let answer = |yes| send(FriendsMessage::Answer(friend.code.clone(), yes));
        let words = column![self.name(&friend.name), caption(t.wants), caption(&friend.code)];
        let who = row![
            avatar(&friend.name, index + 1, FACE, Voice::Quiet, None),
            words.spacing(2).width(Fill)
        ];
        let buttons = footer(
            small(t.refuse, Kind::Secondary, ANSWER).on_press(answer(false)),
            small(t.accept, Kind::Primary, ANSWER).on_press(answer(true)),
        );
        let content = column![who.spacing(10).align_y(Center), buttons].spacing(10);
        container(content).padding(8).width(Fill).style(theme::panel).into()
    }

    /// Pedi, e falta a pessoa aceitar.
    fn asked(self, friend: &'a Friend) -> Element<'a, Message> {
        let t = &self.t.friends;
        let has_arrived = self.circle.delivered.contains(&friend.code);
        let status = if has_arrived { t.waiting_answer } else { t.waiting_open };
        let give_up = button(iced::widget::center(mark(Icon::Close, 11.0)))
            .kind(Kind::Quiet)
            .padding(0)
            .width(theme::CONTROL_SMALL)
            .height(theme::CONTROL_SMALL)
            .on_press(send(FriendsMessage::Remove(friend.code.clone())));
        // De quem só se tem o ID, não há nome nem como escrever antes de ela aceitar.
        let name = if friend.name.is_empty() { &friend.code } else { &friend.name };
        let words = column![self.name(name), caption(status)].spacing(2);
        let talk = self.live(friend).map(|(key, _)| self.talk_with(key));
        row![words.width(Fill)]
            .push(talk)
            .push(hinted(give_up, self.t.actions.cancel))
            .spacing(8)
            .padding(8)
            .align_y(Center)
            .into()
    }

    fn name(self, name: &str) -> Element<'a, Message> {
        let name = text(shorten(name, 22)).size(14).font(fonts::BOLD);
        name.wrapping(text::Wrapping::None).into()
    }

    fn friend(self, index: usize, friend: &'a Friend) -> Element<'a, Message> {
        let t = &self.t.friends;
        if let Some((_, doubt)) =
            self.circle.asking.as_ref().filter(|(code, _)| *code == friend.code)
        {
            return self.doubt(friend, *doubt);
        }
        let live = self.live(friend);
        let is_online = live.is_some_and(|(_, live)| live.is_online());
        let mood = live.and_then(|(_, live)| live.mood()).filter(|mood| mood.is_visible());
        let icon = live.and_then(|(key, _)| self.portraits.icon(Some(key)));
        let status = match live.and_then(|(_, live)| live.playing()) {
            Some(playing) => playing_line(playing, icon, 118.0),
            None => match live.and_then(|(_, live)| live.listening()) {
                Some(tune) => tune_line(tune),
                None => {
                    let phrase = live.and_then(|(_, live)| live.phrase());
                    let mood = || mood_line(self.t, mood, t.offline);
                    phrase.map_or_else(mood, |it| phrase_line(it, 28))
                }
            },
        };
        let unread = live.map_or(0, |(_, live)| live.talk.chat.unread);
        let unread = super::widgets::count(unread);
        let words = column![self.name(&friend.name), status].spacing(1).width(Fill);
        let key = friend.key.parse::<PublicKey>().ok();
        let face = self.face(&friend.name, index + 1, key, live.map(|(_, live)| live), mood);
        let quiet = key.filter(|key| self.circle.quiet.contains(key));
        let quiet = quiet.map(|_| super::icons::icon(Icon::BellOff, 14.0, |c| c.secondary));
        let content = row![face, words].push(quiet).push(unread).spacing(10).align_y(Center);
        // O perfil fica no botão direito. De quem ainda não há conversa, só há o perfil.
        let open = key.map(|key| match live {
            Some(_) => send(FriendsMessage::Expand(key)),
            None => Message::Profile(ProfileMessage::Open(key)),
        });
        let talk = live.map(|(key, _)| self.talk_with(key));
        let is_open = key.is_some() && key == self.large();
        let entry = button(container(content).center_y(Fill))
            .kind(if is_open { Kind::Selected } else { Kind::Quiet })
            .padding([0, 8])
            .width(Fill)
            .height(52)
            .on_press_maybe(open);
        let invite = live.filter(|_| is_online && self.can_invite).map(|(key, _)| self.invite(key));
        let entry = match live {
            Some((key, _)) => spot(entry, Target::Friend(key)),
            None => entry.into(),
        };
        let entry = match key {
            Some(key) => peek(entry, Whom::Key(key)),
            None => entry,
        };
        row![entry].push(talk).push(invite).spacing(4).align_y(Center).into()
    }

    fn talk_with(self, key: PublicKey) -> Element<'a, Message> {
        let talk = button(iced::widget::center(mark(Icon::Chat, 16.0)))
            .kind(Kind::Quiet)
            .padding(0)
            .width(theme::CONTROL_SMALL)
            .height(theme::CONTROL_SMALL)
            .on_press(send(FriendsMessage::Open(key)));
        hinted(talk, self.t.friends.message)
    }

    fn invite(self, key: PublicKey) -> Element<'a, Message> {
        let invite = button(iced::widget::center(mark(Icon::Friend, 16.0)))
            .kind(Kind::Open)
            .padding(0)
            .width(theme::CONTROL_SMALL)
            .height(theme::CONTROL_SMALL)
            .on_press(send(FriendsMessage::Invite(key)));
        hinted(invite, self.t.friends.invite)
    }

    /// Remover ou bloquear, no lugar de quem é.
    fn doubt(self, friend: &'a Friend, doubt: Doubt) -> Element<'a, Message> {
        let t = &self.t.friends;
        let (name, code) = (shorten(&friend.name, 22), friend.code.clone());
        let (words, yes, message) = match doubt {
            Doubt::Remove => ((t.remove_text)(&name), t.yes_remove, FriendsMessage::Remove(code)),
            Doubt::Erase => ((t.erase_text)(&name), t.yes_erase, FriendsMessage::Erase(code)),
            Doubt::Block => {
                ((t.block_text)(&name), self.t.safety.block, FriendsMessage::Block(code))
            }
        };
        let buttons = footer(
            small(self.t.actions.cancel, Kind::Secondary, ANSWER)
                .on_press(send(FriendsMessage::Ask(None))),
            small(yes, Kind::Danger, ANSWER).on_press(send(message)),
        );
        let content = column![text(words).size(14), buttons].spacing(10);
        container(content).padding(8).width(Fill).style(theme::panel).into()
    }

    /// `is_large`: no meio da tela, com espaço para a foto de cada um.
    fn talk(self, key: PublicKey, live: &'a Live, is_large: bool) -> Element<'a, Message> {
        let t = &self.t.friends;
        let hex = key.to_string();
        let index = self.friends.iter().position(|friend| friend.key == hex).unwrap_or(0);
        let friend = self.friends.iter().find(|friend| friend.key == hex);
        let stranger = self.circle.stranger.as_ref().map_or("", |(_, name)| name.as_str());
        let name = friend.map_or(stranger, |friend| friend.name.as_str());
        let is_online = live.is_online();
        let (away, later) = match friend.map(|friend| friend.bond) {
            Some(Bond::Friends) => (t.offline, t.talk_offline),
            Some(Bond::Asked) => (t.waiting_answer, t.talk_asked),
            _ => (t.stranger, t.talk_stranger),
        };
        let mood = live.mood().filter(|mood| mood.is_visible());
        let status = match live.playing() {
            Some(playing) => {
                let width = if is_large { 240.0 } else { 95.0 };
                playing_line(playing, self.portraits.icon(Some(key)), width)
            }
            None => {
                let phrase = live.phrase().map(|it| phrase_line(it, 28));
                phrase.unwrap_or_else(|| mood_line(self.t, mood, away))
            }
        };
        let back = button(iced::widget::center(mark(Icon::Back, 16.0)))
            .kind(Kind::Quiet)
            .padding(0)
            .width(theme::CONTROL_SMALL)
            .height(theme::CONTROL_SMALL)
            .on_press(send(FriendsMessage::Close));
        let who = row![
            self.face(name, index + 1, Some(key), Some(live), mood),
            column![self.name(name), status].spacing(1).width(Fill),
        ];
        let who = with_menu(who.spacing(10).align_y(Center), Target::Friend(key));
        let who = peek(who, Whom::Key(key));
        let invite = (is_online && self.can_invite).then(|| self.invite(key));
        let expand = (!is_large).then(|| {
            let expand = button(iced::widget::center(mark(Icon::Expand, 15.0)))
                .kind(Kind::Quiet)
                .padding(0)
                .width(theme::CONTROL_SMALL)
                .height(theme::CONTROL_SMALL)
                .on_press(send(FriendsMessage::Expand(key)));
            hinted(expand, self.t.hub.open_chat)
        });
        let head = row![back, who].push(invite).push(expand).spacing(6);
        let head = head.padding([10, 6]).align_y(Center);
        let edge = container(space()).width(Fill).height(1).style(theme::plain(|c| c.edge));
        let chat = ChatView {
            t: self.t,
            chat: &live.talk.chat,
            snapshot: &live.snapshot,
            showing: live.talk.showing.as_ref(),
            wish: super::menu::Wish::Friend(key),
            friend: Some(name),
            later: Some(later),
            width: if is_large { LARGE } else { super::files::WIDTH },
            members: &[],
            dark: true,
            pair: is_large.then(|| Pair {
                mine: (&self.circle.name, 0, self.portraits.of(None)),
                theirs: (name, index + 1, self.photo(Some(key), Some(live))),
            }),
        };
        let chat = chat.view().map(move |message| to_friend(key, message));
        column![head, edge, space().height(12), chat].into()
    }
}

/// Como alguém aparece, com a cor de cada status. `away` quando está fora.
pub fn mood_line<'a>(t: &'a Texts, mood: Option<Mood>, away: &'a str) -> Element<'a, Message> {
    match mood {
        Some(mood) => {
            let color = theme::mood_color(Some(mood));
            caption(mood_name(t, mood)).style(theme::tinted(color)).into()
        }
        None => caption(away).into(),
    }
}

/// A frase do perfil, no lugar do status: a cor dele já está ao lado da foto.
pub fn phrase_line<'a>(phrase: &str, letters: usize) -> Element<'a, Message> {
    caption(shorten(phrase, letters)).wrapping(text::Wrapping::None).into()
}

/// A faixa que ele ouve, em uma linha.
pub fn tune_line<'a>(tune: &Listening) -> Element<'a, Message> {
    let name = caption(tune.title.clone()).wrapping(text::Wrapping::None);
    let name = container(name.style(theme::tinted(|c| c.success))).clip(true).width(Fill);
    let mark = super::icons::icon(Icon::Music, 12.0, |c| c.success);
    row![mark, name].spacing(6).align_y(Center).into()
}

/// Há quanto tempo se joga, sem contar os segundos.
pub fn played(playing: &Playing) -> String {
    let minutes = playing.since.elapsed().as_secs() / 60;
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{} min", minutes.max(1)),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// O ícone do jogo. De quem está em uma versão antiga, ou em um jogo sem um, o controle.
pub fn game_mark<'a>(icon: Option<&Handle>, size: f32, usual: Pick) -> Element<'a, Message> {
    match icon {
        Some(icon) => Image::new(icon.clone()).width(size).height(size).into(),
        None => super::icons::icon(Icon::Game, size, usual).into(),
    }
}

/// O jogo aberto e o tempo. O nome cede lugar antes do tempo, a partir de `width`.
pub fn playing_line<'a>(
    playing: &Playing,
    icon: Option<&Handle>,
    width: f32,
) -> Element<'a, Message> {
    let name = caption(playing.name.clone()).wrapping(text::Wrapping::None);
    let name = container(name.style(theme::tinted(|c| c.success))).clip(true);
    let time = caption(played(playing)).wrapping(text::Wrapping::None);
    let size = if icon.is_some() { 16.0 } else { 13.0 };
    row![game_mark(icon, size, |c| c.success), name.max_width(width), time]
        .spacing(6)
        .align_y(Center)
        .into()
}

/// Quantos pedidos de amizade esperam a minha resposta.
pub fn wants(friends: &[Friend]) -> usize {
    friends.iter().filter(|friend| friend.bond == Bond::Wants).count()
}

/// O botão que abre a lista durante uma chamada. Fica rosa quando há algo por ler ou responder, e
/// diz quanto.
pub fn toggle<'a>(
    t: &'a Texts,
    waiting: usize,
    is_open: bool,
    is_named: bool,
    open: Message,
) -> Element<'a, Message> {
    let title = t.friends.title;
    let kind = match (is_open, waiting) {
        (true, _) => Kind::Selected,
        (false, 0) => Kind::Secondary,
        (false, _) => Kind::Primary,
    };
    let count = super::widgets::count(waiting);
    if is_named {
        let size = (theme::SMALL, theme::CONTROL_SMALL);
        return with_count(Icon::Friend, title, count, kind, size).on_press(open).into();
    }
    let button = button(iced::widget::center(mark(Icon::Friend, 16.0)))
        .kind(kind)
        .padding(0)
        .width(theme::CONTROL_SMALL)
        .height(theme::CONTROL_SMALL)
        .on_press(open);
    // Sem lugar para o nome, o número fica no canto.
    let button = iced::widget::stack![button].push(count.map(|count| {
        container(count).align_right(theme::CONTROL_SMALL + 6.0).padding(Padding::ZERO)
    }));
    super::hint::hint(button, title, super::hint::Side::Below)
}
