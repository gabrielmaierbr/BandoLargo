//! O que o programa faz com os amigos.

use std::time::Instant;

use iced::widget::{operation, responsive, space, stack};
use iced::{Element, Task, clipboard};
use nekoyobu_audio::Cue;
use nekoyobu_network::{
    Book, Contact, End, Event, FriendEvent, Friends, Mood, Network, Online, Person, PublicKey,
    Room, clean_name, code, read_code,
};
use nekoyobu_storage::{Bond, Folder, Friend};

use super::alerts::{Lead, Topic};
use super::leaving::{passing, slot};
use super::{
    App, HubMessage, HubPage, Message, MoreMessage, ProfileMessage, Stage, TERMS, Which,
    in_background, line,
};
use crate::chat::{Author, ChatMessage, Line, Recipient};
use crate::friends::{Doubt, Live, Naming, Other, Talk, Trouble};
use crate::journal::now;
use crate::marks;
use crate::past::{erase, recall};
use crate::ui::call::Side;
use crate::ui::chat::TO_FRIEND;
use crate::ui::dialog;
use crate::ui::files::{self, Files};
use crate::ui::friends::FOLDER_FIELD;
use crate::ui::friends::{FriendsMessage, FriendsView, quiet_item};
use crate::ui::menu::{self, Item, Menu, Target};
use crate::ui::reach::behind;
use crate::ui::safety::SafetyMessage;
use crate::ui::share::ShareMessage;
use crate::ui::widgets::shorten;

/// Pedidos à espera de resposta. Quem tem o meu ID poderia mandar sem parar.
const MOST_WANTS: usize = 20;

/// O que a conversa pede vai para a deste amigo, e não para a da sala.
pub fn to_friend(key: PublicKey, message: Message) -> Message {
    match message {
        Message::Chat(message) => Message::Friend(key, message),
        Message::Chosen(message) => Message::Chosen(Box::new(to_friend(key, *message))),
        Message::Menu(Some(Menu { target: Target::Said(_), at })) => {
            Message::Menu(Some(Menu { target: Target::Friend(key), at }))
        }
        message => message,
    }
}

/// O mesmo, para qualquer conversa.
pub fn to_other(other: Other, message: Message) -> Message {
    match (other, message) {
        (Other::Friend(key), message) => to_friend(key, message),
        (Other::Hub(key), Message::Chat(message)) => Message::Hub(HubMessage::Chat(key, message)),
        (Other::Hub(_), Message::Chosen(message)) => {
            Message::Chosen(Box::new(to_other(other, *message)))
        }
        (Other::Hub(_), message) => message,
    }
}

/// Uma mensagem que espera pela outra pessoa.
fn waiting_line(text: String, name: String, time: Option<(u16, u16)>) -> Line {
    Line {
        author: Author::Me(0),
        waits_for: Some(name.clone()),
        seems_late: None,
        name,
        private: true,
        text,
        time,
        since: None,
        at: Instant::now(),
        files: Vec::new(),
        number: 0,
        preview: None,
    }
}

fn key_of(friend: &Friend) -> Option<PublicKey> {
    friend.key.parse().ok()
}

impl App {
    pub(super) fn wants_circle(&self) -> bool {
        self.settings.interface.friends
            && self.settings.interface.terms >= TERMS
            && self.identity.is_some()
            && !self.settings.interface.nickname.trim().is_empty()
    }

    /// A conversa à vista, se for com um amigo.
    pub(super) fn visible_friend(&self) -> Option<PublicKey> {
        let has_panel = match self.stage {
            Stage::Home => true,
            Stage::Lobby(..) => false,
            Stage::Call(_) => !self.is_call_large() || self.side == Some(Side::Friends),
        };
        let is_hub = self.is_hub_shown() && !self.has_friends_beside();
        let is_covered = self.tab.is_some() || self.page.is_some() || is_hub;
        self.circle.open.filter(|_| has_panel && !is_covered)
    }

    /// A lista de amigos está aberta ao lado da conversa de um servidor.
    fn has_friends_beside(&self) -> bool {
        self.hubs.friends && matches!(self.hubs.page, Some(HubPage::Talk(_)))
    }

    /// As conversas à vista. A de um amigo vem antes: ao lado da de um servidor, foi a última a ser
    /// aberta.
    pub(super) fn visible_others(&self) -> impl Iterator<Item = Other> {
        let hub = self.visible_hub().and_then(|index| self.hubs.lives[index].state.key);
        let friend = self.visible_friend().map(Other::Friend);
        friend.into_iter().chain(hub.map(Other::Hub))
    }

    /// Para onde vai o que se cola ou solta na janela.
    pub(super) fn visible_other(&self) -> Option<Other> {
        self.visible_others().next()
    }

    pub(super) fn talk_of(&self, other: Other) -> Option<&Talk> {
        match other {
            Other::Friend(key) => self.circle.talk(key),
            Other::Hub(key) => self.hub_talk(key),
        }
    }

    /// A conversa em `talk` está à vista.
    pub(super) fn is_chat_open(&self) -> bool {
        match self.talking {
            Some(other) => self.visible_others().any(|visible| visible == other),
            None => self.side == Some(Side::Chat) && self.is_call_large(),
        }
    }

    /// Faz algo com esta conversa no lugar da conversa da sala.
    pub(super) fn with_other<T>(&mut self, other: Other, run: impl FnOnce(&mut Self) -> T) -> T {
        let swap = |app: &mut Self| {
            let talk = match other {
                Other::Friend(key) => app.circle.lives.get_mut(&key).map(|live| &mut live.talk),
                Other::Hub(key) => {
                    let index = app.hub_index(key);
                    index.map(|index| &mut app.hubs.lives[index].talk)
                }
            };
            if let Some(talk) = talk {
                std::mem::swap(&mut app.talk, talk);
            }
        };
        swap(self);
        let before = self.talking.replace(other);
        let result = run(self);
        self.talking = before;
        swap(self);
        result
    }

    fn with_friend<T>(&mut self, key: PublicKey, run: impl FnOnce(&mut Self) -> T) -> T {
        self.with_other(Other::Friend(key), run)
    }

    pub(super) fn with_line(&self, run: impl FnOnce(&Room)) {
        if let Some((Some(room), _)) = line(&self.stage, (&self.circle, &self.hubs), self.talking) {
            run(room);
        }
    }

    pub(super) fn write_to(&mut self, other: Other, message: ChatMessage) -> Task<Message> {
        // Só na sala se escolhe a quem mandar.
        if self.talk_of(other).is_none() || matches!(message, ChatMessage::To(_)) {
            return Task::none();
        }
        let task = self.with_other(other, |app| app.write(message));
        task.map(move |message| to_other(other, message))
    }

    /// Anota no registro quem está do outro lado. Só quando há o que registrar: estar online não é
    /// uma conversa.
    pub(super) fn witness(&mut self) {
        if self.talking.is_none() {
            return;
        }
        let place = self.record_title();
        let Some((_, snapshot)) = line(&self.stage, (&self.circle, &self.hubs), self.talking)
        else {
            return;
        };
        self.talk.journal.start();
        self.talk.journal.follow(&place, &snapshot.people);
    }

    /// Conta à rede quem está na lista, e esquece a conversa de quem saiu dela.
    pub(super) fn sync_friends(&mut self) {
        let all = &self.settings.friends;
        let friends: Vec<_> = all
            .iter()
            .filter(|friend| friend.bond == Bond::Friends)
            .filter_map(|friend| Some((key_of(friend)?, friend.mailbox.parse().ok()?)))
            .collect();
        let asked = all.iter().filter(|friend| friend.bond == Bond::Asked);
        let book = Book {
            asked: asked.map(|friend| friend.code.clone()).collect(),
            blocked: self.blocked.iter().map(|(key, _)| *key).collect(),
            friends: friends.clone(),
        };
        // Também quem ainda não aceitou, e quem só está com a conversa aberta.
        let asked = all.iter().filter(|friend| friend.bond == Bond::Asked).filter_map(key_of);
        let stranger = self.circle.stranger.as_ref().map(|(key, _)| *key);
        let keys: Vec<_> =
            friends.iter().map(|(key, _)| *key).chain(asked).chain(stranger).collect();
        self.circle.lives.retain(|key, _| keys.contains(key));
        for key in keys {
            if self.circle.lives.contains_key(&key) {
                continue;
            }
            let mut talk = Talk::new(self.talk.journal.another());
            let friend = self.settings.friends.iter().find(|friend| key_of(friend) == Some(key));
            if let Some(past) = self.circle.past.get(&key) {
                talk.chat.precede(&past.lines);
            }
            // O que ficou esperando da última vez que o programa esteve aberto.
            for text in friend.into_iter().flat_map(|friend| &friend.waiting) {
                let name = friend.map(|friend| friend.name.clone()).unwrap_or_default();
                talk.chat.add(waiting_line(text.clone(), name, None));
            }
            self.circle.lives.insert(key, Live { talk, ..Live::default() });
        }
        self.circle.open = self.circle.open.filter(|key| self.circle.lives.contains_key(key));
        if let Some(desk) = &self.circle.desk {
            desk.set_book(book);
        }
        let known = self.known();
        self.with_room(|room| room.set_known(known.clone()));
        let close = self.close_ones();
        self.with_room(|room| room.set_close(close.clone()));
    }

    /// Lê do registro as conversas de antes de agora.
    pub(super) fn recall(&mut self) -> Task<Message> {
        self.circle.past.clear();
        let me = self.identity.as_ref().map(|identity| identity.key());
        let (Some(record), Some(me)) = (self.talk.journal.record.clone(), me) else {
            return Task::none();
        };
        let before = now();
        in_background(move || {
            record.renew();
            recall(&record, me, before)
        })
        .and_then(move |past| Task::done(Message::Friends(FriendsMessage::Recalled(me, past))))
    }

    /// Apaga daqui a conversa com um amigo: da tela, do que espera por ele e do registro.
    fn erase_talk(&mut self, key: PublicKey) -> Task<Message> {
        self.circle.past.remove(&key);
        self.circle.erased.insert(key);
        if let Some(friend) = self.settings.friends.iter_mut().find(|it| key_of(it) == Some(key)) {
            friend.waiting.clear();
        }
        let journal = self.talk.journal.another();
        if let Some(live) = self.circle.lives.get_mut(&key) {
            let old = std::mem::replace(&mut live.talk, Talk::new(journal));
            (live.talk.chat.to, live.talk.chat.draft) = (old.chat.to, old.chat.draft);
        }
        self.persist();
        let me = self.identity.as_ref().map(|identity| identity.key());
        let (Some(record), Some(me)) = (self.talk.journal.record.clone(), me) else {
            return Task::none();
        };
        in_background(move || erase(&record, me, key).is_ok())
            .map(|done| Message::Friends(FriendsMessage::Erased(done == Some(true))))
    }

    /// Esta conta é um bot em todos os servidores em que está agora. Um só não basta: quem cuida dele
    /// pode ter marcado por engano.
    pub(super) fn am_bot(&self) -> bool {
        let Some(me) = self.identity.as_ref().map(|identity| identity.key()) else { return false };
        let open =
            || self.hubs.lives.iter().filter(|live| live.state.phase == nekoyobu_hub::Phase::Open);
        open().next().is_some() && open().all(|live| live.state.is_bot(me))
    }

    /// Fica online, se for para ficar, e acompanha cada conversa.
    pub(super) fn follow_friends(&mut self) -> Task<Message> {
        // Quem não quer ficar online também não é contado, nem um bot.
        if !self.wants_circle() || self.am_bot() {
            self.online = None;
        } else if self.online.is_none() {
            self.online = self.servers.first().cloned().map(Online::open);
        }
        if !self.wants_circle() {
            if self.circle.desk.is_some() {
                self.circle.close();
                self.computers.elsewhere = false;
            }
            return Task::none();
        }
        let name = clean_name(&self.settings.interface.nickname);
        if self.circle.desk.is_none() {
            let presence = self.standing().clone();
            let network = Network { presence, ..self.network() };
            self.circle.desk = Friends::open(&name, network, Book::default());
            self.circle.name.clone_from(&name);
            self.sync_friends();
        } else if self.circle.name != name {
            self.circle.set_me(&name, &self.portraits);
        }
        while let Some(event) = self.circle.desk.as_ref().and_then(Friends::poll) {
            match event {
                FriendEvent::Wants(contact) => self.wanted_by(&contact),
                FriendEvent::Accepted(contact) => self.befriended(&contact),
                FriendEvent::Delivered(code) => _ = self.circle.delivered.insert(code),
                FriendEvent::Elsewhere(on) => self.computers.elsewhere = on,
                FriendEvent::Linked { key, link, room } => {
                    let name = self.name_of(key);
                    if let Some(live) = self.circle.lives.get_mut(&key) {
                        live.relink(Some((link, room)), &name);
                    }
                }
            }
        }
        let keys: Vec<_> = self.circle.lives.keys().copied().collect();
        let mut tasks = Vec::new();
        for key in keys {
            self.follow_friend(key);
            if self.circle.talk(key).is_some_and(Talk::is_busy) {
                let task = self
                    .with_friend(key, |app| Task::batch([app.follow_files(), app.open_pictures()]));
                tasks.push(task.map(move |message| to_friend(key, message)));
            }
        }
        Task::batch(tasks)
    }

    pub(super) fn name_of(&self, key: PublicKey) -> String {
        let key = key.to_string();
        let friend = self.settings.friends.iter().find(|friend| friend.key == key);
        friend.map(|friend| friend.name.clone()).unwrap_or_default()
    }

    fn follow_friend(&mut self, key: PublicKey) {
        let name = self.name_of(key);
        let Some(live) = self.circle.lives.get_mut(&key) else { return };
        let Some((link, room)) = &live.link else { return };
        let link = *link;
        let was_here = live.is_online() && live.mood().is_some_and(Mood::is_visible);
        // Nesta ordem, o retrato nunca é mais velho que o que aconteceu.
        let events: Vec<_> = std::iter::from_fn(|| room.poll()).collect();
        let mut snapshot = room.snapshot();
        // Só vale quem provou ter a chave do meu amigo.
        snapshot.people.retain(|person| person.identity == Some(key));
        snapshot.people.truncate(1);
        live.snapshot = snapshot;
        if live.is_online() {
            for line in live.talk.chat.lines.iter_mut().filter(|line| line.seems_late.is_some()) {
                line.seems_late = None;
            }
        }
        let person = live.snapshot.people.first().cloned();
        if let Some(person) = person.filter(|person| live.peer != Some(person.id)) {
            live.peer = Some(person.id);
            self.met_friend(key, &person);
        }
        let peer = self.circle.lives.get(&key).and_then(|live| live.peer);
        self.tell_online(key, was_here);
        for event in events {
            let is_theirs = match &event {
                Event::Said { from, .. } | Event::Previewed { from, .. } | Event::Typing(from) => {
                    Some(*from) == peer
                }
                Event::FileOffered { id, .. } => id.owner == peer,
                Event::Called { invite, room } if peer.is_some() => {
                    self.ring(key, invite.clone(), room.clone());
                    continue;
                }
                Event::Ringing => {
                    self.rang(key);
                    continue;
                }
                Event::Declined => {
                    self.declined(key);
                    continue;
                }
                Event::CallOff => {
                    self.missed(key);
                    continue;
                }
                Event::Listed(key, roster) => {
                    self.heard_list(*key, (**roster).clone());
                    continue;
                }
                Event::Unlinked(roster) => {
                    self.heard_unlinked(roster);
                    continue;
                }
                Event::Over(end) => {
                    self.missed(key);
                    if let Some(desk) = &self.circle.desk {
                        desk.ended(key, link, peer.is_some(), *end == End::Closed);
                    }
                    let place = self.t().friends.room;
                    if let Some(live) = self.circle.lives.get_mut(&key) {
                        live.talk.journal.leave(place);
                        live.relink(None, &name);
                    }
                    return;
                }
                _ => true,
            };
            if is_theirs {
                let is_talk = matches!(
                    event,
                    Event::Said { .. }
                        | Event::Spoke { .. }
                        | Event::FileOffered { .. }
                        | Event::FileProven { .. }
                );
                self.with_friend(key, |app| {
                    if is_talk {
                        app.witness();
                    }
                    app.hear(event);
                });
            }
        }
    }

    /// Ligados, e ele provou quem é.
    fn met_friend(&mut self, key: PublicKey, person: &Person) {
        let hex = key.to_string();
        if let Some(friend) = self.settings.friends.iter_mut().find(|friend| friend.key == hex)
            && friend.name != person.name
        {
            friend.name.clone_from(&person.name);
            self.persist();
        }
        let Some(live) = self.circle.lives.get_mut(&key) else { return };
        let Some((_, room)) = &live.link else { return };
        let to = Recipient { id: Some(person.id), name: person.name.clone() };
        live.talk.chat.choose(to);
        // O que ficou pelo caminho na ligação anterior.
        for line in live.talk.chat.lines.iter_mut().filter(|line| line.waits_for.is_some()) {
            line.waits_for = None;
            line.number = room.say(Some(person.id), line.text.clone());
            line.author = Author::Me(line.number);
        }
        let mut all = self.settings.friends.iter_mut();
        if let Some(friend) = all.find(|it| it.key == hex && !it.waiting.is_empty()) {
            friend.waiting.clear();
            self.persist();
        }
    }

    /// A conversa aberta é com um amigo que não está aqui agora, ou com quem ainda não aceitou.
    pub(super) fn is_writing_ahead(&self) -> bool {
        let Some(Other::Friend(key)) = self.talking else { return false };
        self.circle.lives.get(&key).is_some_and(|live| live.snapshot.people.is_empty())
    }

    /// O amigo desta conversa está invisível.
    pub(super) fn hides_from_me(&self) -> bool {
        let Some(Other::Friend(key)) = self.talking else { return false };
        self.circle.lives.get(&key).and_then(Live::mood) == Some(Mood::Invisible)
    }

    /// Guarda a mensagem até os dois se ligarem. Para quem não é amigo, manda também o pedido.
    pub(super) fn say_later(&mut self) -> Task<Message> {
        let (Some(Other::Friend(key)), Some(text)) = (self.talking, self.talk.chat.for_later())
        else {
            return Task::none();
        };
        let id = code(key);
        let bond = |app: &Self| {
            let mut all = app.settings.friends.iter();
            all.find(|friend| friend.code == id).map(|friend| friend.bond)
        };
        if !matches!(bond(self), Some(Bond::Friends | Bond::Asked)) {
            if let Some(Trouble::Full) = self.ask_friend(id.clone()) {
                self.news = Topic::Trouble.tell(self.t().friends.full);
                return Task::none();
            }
            self.know_friend(key);
        }
        let friend = self.settings.friends.iter_mut().find(|friend| friend.code == id);
        let Some(friend) = friend.filter(|it| it.waiting.len() < Friend::MOST_WAITING) else {
            self.news = Topic::Trouble.tell(self.t().friends.too_many);
            return Task::none();
        };
        friend.waiting.push(text.clone());
        let line = waiting_line(text, friend.name.clone(), nekoyobu_window::local_time());
        self.talk.chat.add(line);
        self.talk.chat.draft.clear();
        self.persist();
        operation::focus(TO_FRIEND)
    }

    /// De quem está em um servidor comigo, já se sabe a chave e o nome antes de aceitar.
    fn know_friend(&mut self, key: PublicKey) {
        let name = self.known_name(key).unwrap_or_default();
        let id = code(key);
        let friend = self.settings.friends.iter_mut().find(|friend| friend.code == id);
        if let Some(friend) = friend.filter(|friend| friend.key.is_empty()) {
            (friend.key, friend.name) = (key.to_string(), name);
        }
        self.circle.stranger = self.circle.stranger.take().filter(|(it, _)| *it != key);
        self.sync_friends();
        self.persist();
    }

    /// Abre a conversa com qualquer pessoa de um servidor.
    pub(super) fn talk_to(&mut self, key: PublicKey) -> Task<Message> {
        let id = code(key);
        // Quem já tinha pedido pelo ID ainda não tem a chave na lista.
        let is_asked =
            self.settings.friends.iter().any(|it| it.code == id && it.bond == Bond::Asked);
        if is_asked {
            self.know_friend(key);
        }
        if !self.circle.lives.contains_key(&key) {
            let name = self.known_name(key).unwrap_or(id);
            self.circle.stranger = Some((key, name));
            self.sync_friends();
        }
        self.friends(FriendsMessage::Open(key))
    }

    /// Fecha a conversa. A de quem não está na lista acaba aqui.
    pub(super) fn close_talk(&mut self) {
        (self.circle.open, self.circle.is_large) = (None, false);
        if self.circle.stranger.take().is_some() {
            self.sync_friends();
        }
    }

    fn wanted_by(&mut self, contact: &Contact) {
        let code = code(contact.key);
        let all = &self.settings.friends;
        let wants = all.iter().filter(|friend| friend.bond == Bond::Wants).count();
        // Quem recusei não volta a aparecer, e quem já está na lista a rede resolve.
        if all.iter().any(|friend| friend.code == code)
            || wants >= MOST_WANTS
            || all.len() >= Friend::MOST
        {
            return;
        }
        self.circle.fresh.push(code.clone());
        self.settings.friends.push(Friend {
            code,
            key: contact.key.to_string(),
            mailbox: contact.mailbox.to_string(),
            name: contact.name.clone(),
            bond: Bond::Wants,
            ..Friend::default()
        });
        self.persist();
        self.is_calling |= !self.focused;
        self.play(Cue::FriendRequest);
    }

    /// O aviso some. O pedido continua na lista de amigos.
    fn seen_request(&mut self, code: &str) {
        self.circle.fresh.retain(|fresh| fresh != code);
        if self.circle.considering.as_deref() == Some(code) {
            self.circle.considering = None;
        }
    }

    /// Quem espera resposta e tem este ID, com a cor das iniciais que tem na lista.
    pub(super) fn request(&self, code: &str) -> Option<(usize, &Friend)> {
        let mut all = self.settings.friends.iter().enumerate();
        all.find(|(_, friend)| friend.code == code && friend.bond == Bond::Wants)
    }

    fn befriended(&mut self, contact: &Contact) {
        let code = code(contact.key);
        if let Some(friend) = self.settings.friends.iter_mut().find(|friend| friend.code == code) {
            friend.key = contact.key.to_string();
            friend.mailbox = contact.mailbox.to_string();
            friend.name.clone_from(&contact.name);
            friend.bond = Bond::Friends;
            self.news = Topic::Friend
                .lead((self.t().friends.now_friends)(&contact.name), Lead::Friend(contact.key));
            self.play(Cue::FriendRequest);
            self.persist();
        }
        // Se desisti do pedido enquanto isso, a rede fica sabendo.
        self.sync_friends();
    }

    /// Pede amizade a quem tem o ID escrito.
    fn add_friend(&mut self) -> Option<Trouble> {
        let Some(code) = read_code(&self.circle.draft) else { return Some(Trouble::BadId) };
        let trouble = self.ask_friend(code);
        if trouble.is_none() {
            self.circle.draft.clear();
        }
        trouble
    }

    fn ask_friend(&mut self, code: String) -> Option<Trouble> {
        if self.code.as_ref() == Some(&code) {
            return Some(Trouble::OwnId);
        }
        // Pedir a alguém bloqueado é mudar de ideia.
        let blocked = self.blocked.iter().map(|(key, _)| *key).find(|key| self::code(*key) == code);
        if let Some(key) = blocked {
            self.set_blocked(key, "", false);
        }
        let is_full = self.settings.friends.len() >= Friend::MOST;
        let known = self.settings.friends.iter_mut().find(|friend| friend.code == code);
        match known {
            // Ela já tinha pedido: basta aceitar.
            Some(friend) if matches!(friend.bond, Bond::Wants | Bond::Refused) => {
                friend.bond = Bond::Friends;
            }
            Some(_) => return Some(Trouble::Already),
            None if is_full => return Some(Trouble::Full),
            None => {
                let asked = Friend { code, bond: Bond::Asked, ..Friend::default() };
                self.settings.friends.push(asked);
            }
        }
        self.sync_friends();
        self.persist();
        None
    }

    fn friend_mut(&mut self, key: PublicKey) -> Option<&mut Friend> {
        self.settings.friends.iter_mut().find(|it| key_of(it) == Some(key))
    }

    /// Cria a pasta, ou troca o nome dela. Com o nome de uma que já existe, vira aquela.
    fn save_folder(&mut self) {
        let Some(naming) = self.circle.naming.take() else { return };
        let name = clean_name(&naming.name);
        if name.is_empty() {
            return;
        }
        let folders = &mut self.settings.folders;
        let is_known = folders.iter().any(|it| it.name == name);
        if let Some(old) = &naming.old {
            if is_known {
                folders.retain(|it| it.name != *old || it.name == name);
            } else if let Some(folder) = folders.iter_mut().find(|it| it.name == *old) {
                folder.name.clone_from(&name);
            }
            for friend in self.settings.friends.iter_mut().filter(|it| it.folder == *old) {
                friend.folder.clone_from(&name);
            }
        } else if !is_known && folders.len() < Folder::MOST {
            folders.push(Folder { name: name.clone(), folded: false });
        }
        if let Some(code) = naming.friend
            && let Some(friend) = self.settings.friends.iter_mut().find(|it| it.code == code)
        {
            friend.folder = name;
        }
        self.persist();
    }

    pub(super) fn friends(&mut self, message: FriendsMessage) -> Task<Message> {
        match message {
            FriendsMessage::Draft(text) => {
                (self.circle.draft, self.circle.trouble) = (text, None);
            }
            FriendsMessage::UseHere => {
                if let Some(desk) = &self.circle.desk {
                    desk.claim();
                }
                self.computers.elsewhere = false;
            }
            FriendsMessage::Add => self.circle.trouble = self.add_friend(),
            FriendsMessage::AddKey(key) => {
                if self.ask_friend(code(key)).is_none() {
                    self.know_friend(key);
                    self.news = Topic::Friend.tell(self.t().friends.asked);
                }
            }
            FriendsMessage::CopyId => {
                if let Some(code) = &self.code {
                    self.circle.copied = Some(Instant::now());
                    return clipboard::write(code.clone());
                }
            }
            FriendsMessage::Answer(code, yes) => {
                let mut all = self.settings.friends.iter_mut();
                if let Some(friend) = all.find(|it| it.code == code && it.bond == Bond::Wants) {
                    friend.bond = if yes { Bond::Friends } else { Bond::Refused };
                }
                self.seen_request(&code);
                self.sync_friends();
                self.persist();
            }
            FriendsMessage::Consider(code) => {
                // Só o que ainda espera uma resposta.
                let all = &self.settings.friends;
                let is_waiting = all.iter().any(|it| it.code == code && it.bond == Bond::Wants);
                self.seen_request(&code);
                self.circle.considering = is_waiting.then_some(code);
            }
            FriendsMessage::Later(code) => self.seen_request(&code),
            FriendsMessage::Open(key) => {
                if self.circle.stranger.as_ref().is_some_and(|(stranger, _)| *stranger != key) {
                    self.close_talk();
                }
                // Com uma no meio da tela, a outra toma o lugar dela.
                self.circle.is_large &= self.circle.open.is_some();
                self.circle.open = Some(key).filter(|key| self.circle.lives.contains_key(key));
                if let Some(live) = self.circle.lives.get_mut(&key) {
                    live.talk.chat.read();
                }
                return operation::focus(TO_FRIEND);
            }
            FriendsMessage::Expand(key) => {
                let home = if self.circle.is_large && self.is_home_seen() {
                    Task::none()
                } else {
                    // Sem fechar a que está ao lado: ela só muda de lugar.
                    self.circle.is_large = false;
                    self.hub(HubMessage::Go(None))
                };
                let talk = self.talk_to(key);
                self.circle.is_large = self.circle.open.is_some();
                return Task::batch([home, talk]);
            }
            FriendsMessage::Pin(key, on) => {
                if let Some(friend) = self.friend_mut(key) {
                    friend.pinned = on;
                    self.persist();
                }
            }
            FriendsMessage::Tell(key, on) => {
                if let Some(friend) = self.friend_mut(key) {
                    friend.tells = on;
                    self.persist();
                }
            }
            FriendsMessage::File(key, folder) => {
                if let Some(friend) = self.friend_mut(key) {
                    friend.folder = folder.unwrap_or_default();
                    self.persist();
                }
            }
            FriendsMessage::Name(naming) => {
                let opens = naming.is_some();
                self.circle.naming = naming;
                if opens {
                    return operation::focus(FOLDER_FIELD);
                }
            }
            FriendsMessage::FolderName(name) => {
                if let Some(naming) = &mut self.circle.naming {
                    naming.name = name.chars().take(32).collect();
                }
            }
            FriendsMessage::SaveFolder => self.save_folder(),
            FriendsMessage::Fold(index) => {
                if let Some(folder) = self.settings.folders.get_mut(index) {
                    folder.folded = !folder.folded;
                    self.persist();
                }
            }
            FriendsMessage::DropFolder(index) => {
                if index < self.settings.folders.len() {
                    let gone = self.settings.folders.remove(index).name;
                    let inside = self.settings.friends.iter_mut().filter(|it| it.folder == gone);
                    inside.for_each(|it| it.folder.clear());
                    self.persist();
                }
            }
            FriendsMessage::Close => self.close_talk(),
            FriendsMessage::Ask(doubt) => {
                // A pergunta fica na lista.
                self.close_talk();
                self.circle.asking = doubt;
            }
            FriendsMessage::Remove(code) => {
                self.seen_request(&code);
                self.circle.asking = None;
                self.circle.delivered.remove(&code);
                self.settings.friends.retain(|friend| friend.code != code);
                self.sync_friends();
                self.persist();
            }
            FriendsMessage::Block(code) => {
                self.circle.asking = None;
                let friend = self.settings.friends.iter().find(|friend| friend.code == code);
                let known = friend.and_then(|friend| Some((key_of(friend)?, friend.name.clone())));
                if let Some((key, name)) = known {
                    self.set_blocked(key, &name, true);
                }
            }
            FriendsMessage::Erase(code) => {
                self.circle.asking = None;
                let friend = self.settings.friends.iter().find(|friend| friend.code == code);
                if let Some(key) = friend.and_then(key_of) {
                    return self.erase_talk(key);
                }
            }
            FriendsMessage::Erased(done) => {
                let t = &self.t().friends;
                let words = if done { t.erased } else { t.erase_failed };
                self.news = Topic::done(done).tell(words);
            }
            FriendsMessage::Recalled(me, mut past) => {
                // A conta pode ter mudado enquanto isso.
                if self.identity.as_ref().is_some_and(|identity| identity.key() == me) {
                    past.retain(|key, _| !self.circle.erased.contains(key));
                    for (key, live) in &mut self.circle.lives {
                        if let Some(past) = past.get(key) {
                            live.talk.chat.precede(&past.lines);
                        }
                    }
                    self.circle.past = past;
                }
            }
            FriendsMessage::Invite(key) => self.call_friend(key),
            FriendsMessage::Call(key) => self.ring_friend(key),
            FriendsMessage::Quiet(key, time) => self.quiet(key, time),
            FriendsMessage::Report(key) => {
                let call = self.circle.talk(key).map_or(0, |talk| talk.journal.call);
                // Sem nada escrito hoje, vale a última conversa.
                let last = || self.circle.past.get(&key).map_or(0, |past| past.call);
                let call = if call == 0 { last() } else { call };
                return self.safety(SafetyMessage::Report(call, None));
            }
            FriendsMessage::Enable(on) => {
                self.settings.interface.friends = on;
                self.persist();
                return self.follow_friends();
            }
        }
        Task::none()
    }

    /// Esc volta da conversa para a lista. Devolve se havia o que fechar.
    pub(super) fn leave_friend(&mut self) -> bool {
        let Some(key) = self.visible_friend() else {
            return self.circle.asking.take().is_some();
        };
        let live = self.circle.lives.get_mut(&key);
        if live.is_none_or(|live| live.talk.chat.enlarged.take().is_none()) {
            self.close_talk();
        }
        true
    }

    pub(super) fn friends_view(&self) -> FriendsView<'_> {
        FriendsView {
            t: self.t(),
            is_on: self.settings.interface.friends,
            code: self.code.as_deref(),
            portraits: &self.portraits,
            friends: &self.settings.friends,
            folders: &self.settings.folders,
            circle: &self.circle,
            elsewhere: self.computers.elsewhere,
            can_invite: self.voice.is_none()
                && matches!(&self.stage, Stage::Call(call) if call.snapshot.invite.is_some()),
        }
    }

    /// As opções abertas são de um amigo, ou de um arquivo da conversa com ele.
    pub(super) fn is_of_friends(&self, target: Target) -> bool {
        match target {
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
            | Target::Folder(_)
            | Target::Filing(_)
            | Target::Member(..)
            | Target::Carry(..)
            | Target::Game
            | Target::Sharing => true,
            Target::File(_) => self.visible_other().is_some(),
            _ => false,
        }
    }

    fn files_of(&self, other: Other) -> Option<Files<'_>> {
        let (_, snapshot) = line(&self.stage, (&self.circle, &self.hubs), Some(other))?;
        let talk = self.talk_of(other)?;
        let (chat, showing) = (&talk.chat, talk.showing.as_ref());
        Some(Files { t: self.t(), chat, snapshot, showing, width: files::WIDTH })
    }

    fn friend_options(&self, target: Target) -> Option<(String, Vec<Item<'_>>)> {
        let t = self.t();
        match target {
            Target::Friend(key) => {
                let friend = self.settings.friends.iter().find(|it| key_of(it) == Some(key))?;
                let send = Message::Friends;
                let ask = |doubt| send(FriendsMessage::Ask(Some((friend.code.clone(), doubt))));
                let has_lines =
                    self.circle.talk(key).is_some_and(|talk| !talk.chat.lines.is_empty());
                let mut items = vec![Item::Profile(key)];
                let live = self.circle.lives.get(&key);
                let is_here = matches!(&self.stage, Stage::Call(call)
                    if call.snapshot.people.iter().any(|it| it.identity == Some(key)));
                if !is_here && live.is_some_and(Live::is_online) {
                    items.push(Item::Action(t.friends.call, send(FriendsMessage::Call(key))));
                }
                if friend.bond == Bond::Friends {
                    let label = if friend.pinned { t.friends.unpin } else { t.friends.pin };
                    let pin = FriendsMessage::Pin(key, !friend.pinned);
                    items.push(Item::Action(label, send(pin)));
                    items.push(Item::More(t.friends.folder_move, Target::Filing(key)));
                    items.push(quiet_item(t, &self.circle, key));
                    let tell = send(FriendsMessage::Tell(key, !friend.tells));
                    items.push(Item::Check(t.friends.tell_online, friend.tells, tell));
                }
                if has_lines {
                    items.push(Item::Danger(t.friends.erase, ask(Doubt::Erase)));
                }
                items.extend([
                    Item::Danger(t.safety.report, send(FriendsMessage::Report(key))),
                    Item::Danger(t.safety.block, ask(Doubt::Block)),
                    Item::Danger(t.friends.remove, ask(Doubt::Remove)),
                ]);
                Some((shorten(&friend.name, 24), items))
            }
            Target::Filing(key) => {
                let friend = self.settings.friends.iter().find(|it| key_of(it) == Some(key))?;
                let send = |message| Message::Friends(message);
                let others = self.settings.folders.iter().filter(|it| it.name != friend.folder);
                let mut items: Vec<_> = others
                    .map(|it| {
                        let to = FriendsMessage::File(key, Some(it.name.clone()));
                        Item::Named(shorten(&it.name, 26), send(to))
                    })
                    .collect();
                if self.settings.folders.len() < Folder::MOST {
                    let friend = Some(friend.code.clone());
                    let new = Naming { friend, ..Naming::default() };
                    items.push(Item::Action(
                        t.friends.folder_new,
                        send(FriendsMessage::Name(Some(new))),
                    ));
                }
                if !friend.folder.is_empty() {
                    let out = send(FriendsMessage::File(key, None));
                    items.push(Item::Action(t.friends.folder_out, out));
                }
                Some((t.friends.folder_move.to_owned(), items))
            }
            Target::Folder(index) => {
                let name = self.settings.folders.get(index)?.name.clone();
                let (old, friend) = (Some(name.clone()), None);
                let rename = Naming { name: name.clone(), old, friend };
                let rename = Message::Friends(FriendsMessage::Name(Some(rename)));
                let drop = Message::Friends(FriendsMessage::DropFolder(index));
                let items = vec![
                    Item::Action(t.friends.folder_rename, rename),
                    Item::Danger(t.friends.folder_drop, drop),
                ];
                Some((shorten(&name, 24), items))
            }
            Target::MoodTime => Some(self.mood_times()),
            Target::Quiet(key) => {
                let items = crate::ui::ring::times(t).map(|(label, time)| {
                    Item::Action(label, Message::Friends(FriendsMessage::Quiet(key, Some(time))))
                });
                let name = self.known_name(key).unwrap_or_else(|| code(key));
                Some(((t.friends.quiet_who)(&shorten(&name, 14)), items.into()))
            }
            Target::QuietChannel(index, id) => {
                let live = self.hubs.lives.get(index)?;
                let items = crate::ui::ring::times(t).map(|(label, time)| {
                    let quiet = HubMessage::QuietChannel(index, id, Some(time));
                    Item::Action(label, Message::Hub(quiet))
                });
                let name = shorten(&live.channel_name(id)?, 14);
                Some(((t.friends.quiet_who)(&name), items.into()))
            }
            Target::QuietServer(index) => {
                let saved = self.settings.servers.get(index)?;
                let items = crate::ui::ring::times(t).map(|(label, time)| {
                    let quiet = HubMessage::QuietServer(index, Some(time));
                    Item::Action(label, Message::Hub(quiet))
                });
                Some(((t.friends.quiet_who)(&shorten(&saved.name, 14)), items.into()))
            }
            Target::Server(index) => self.home().hub().server_menu(index),
            Target::Room(index) => self.home().room_options(index),
            Target::Servers => Some(self.home().server_options()),
            Target::Channels(index) => self.home().hub().channel_options(index),
            Target::Channel(index, of) => self.home().hub().sign_options(index, of),
            Target::Category(index, of) => self.home().hub().category_list(index, of),
            Target::Post(id) => self.home().hub().said_options(id),
            Target::Line(key, at) => {
                let copy = Message::Friend(key, ChatMessage::Copy(at));
                let remind = Target::Remind(Which::Line(key, at));
                let items =
                    vec![Item::Action(t.friends.copy, copy), Item::More(t.chat.remind, remind)];
                let line = self.circle.talk(key)?.chat.lines.get(at)?;
                Some((shorten(&line.name, 24), items))
            }
            Target::Remind(about) => {
                let remind =
                    |seconds| Message::Hub(HubMessage::More(MoreMessage::Remind(about, seconds)));
                let soon = [1800, 3600, 3 * 3600]
                    .map(|seconds| Item::Named(crate::ui::staff::span(seconds), remind(seconds)));
                let tomorrow = Item::Action(t.chat.remind_tomorrow, remind(24 * 3600));
                let items = soon.into_iter().chain([tomorrow]).collect();
                Some((t.chat.remind.to_owned(), items))
            }
            Target::Style(wish) => {
                let items = marks::Sign::OFFERED.map(|sign| {
                    let name = match sign {
                        marks::Sign::Bold => t.chat.bold,
                        marks::Sign::Italic => t.chat.italic,
                        marks::Sign::Code => t.chat.code,
                        _ => t.chat.spoiler,
                    };
                    let mark = sign.text();
                    let label = format!("{mark}{}{mark}", name.to_lowercase());
                    Item::Named(label, super::picker::to(wish, ChatMessage::Style(sign)))
                });
                Some((t.chat.style.to_owned(), items.into()))
            }
            Target::Member(index, key) => self.member_options(index, key),
            Target::Carry(index, key) => self.home().hub().carry_list(index, key),
            Target::Game => {
                let game = self.suggested_game()?;
                let send = Message::Game;
                let share = matches!(self.stage, Stage::Call(_))
                    .then(|| Item::Action(t.share.start, send(super::GameMessage::Share)));
                let rest = [
                    Item::Action(t.share.game_not, send(super::GameMessage::NotOne)),
                    Item::Action(t.share.game_hide, send(super::GameMessage::Dismiss)),
                ];
                Some((shorten(&game.source.name, 24), share.into_iter().chain(rest).collect()))
            }
            Target::Sharing => {
                let t = &self.t().share;
                let change = Item::Action(t.change, Message::Share(ShareMessage::Open));
                let stop = Item::Danger(t.stop, Message::Share(ShareMessage::Stop));
                Some((t.my_screen.to_owned(), vec![change, stop]))
            }
            Target::File(id) => {
                let (other, files, file) = self.visible_others().find_map(|other| {
                    let files = self.files_of(other)?;
                    Some((other, files, files.chat.file(id)?))
                })?;
                let items = files.options(file).into_iter().map(|item| match item {
                    Item::Action(label, message) => Item::Action(label, to_other(other, message)),
                    Item::Danger(label, message) => Item::Danger(label, to_other(other, message)),
                    Item::Check(label, on, message) => {
                        Item::Check(label, on, to_other(other, message))
                    }
                    Item::Named(label, message) => Item::Named(label, to_other(other, message)),
                    Item::Profile(key) => Item::Profile(key),
                    Item::More(label, target) => Item::More(label, target),
                    Item::Slider(bar) => {
                        Item::Slider(bar.map(move |message| to_other(other, message)))
                    }
                });
                Some((shorten(&file.name, 28), items.collect()))
            }
            _ => None,
        }
    }

    /// Alguém em um canal de voz. Na mesma chamada que eu, vêm também as opções de lá.
    pub(super) fn member_options(
        &self,
        index: usize,
        key: PublicKey,
    ) -> Option<(String, Vec<Item<'_>>)> {
        let live = self.hubs.lives.get(index)?;
        let member = live.state.members.iter().find(|member| member.key == key)?;
        let here = self.call_view().and_then(|view| {
            let person = view.snapshot.people.iter().find(|it| it.identity == Some(key))?;
            view.option_list(Target::Person(person.id))
        });
        // Na chamada, elas já vêm com o que é do servidor.
        let items = here.map_or_else(
            || {
                let more = self.home().hub().member_options(index, key);
                let is_me = self.identity.as_ref().is_some_and(|it| it.key() == key);
                let quiet = (!is_me).then(|| quiet_item(self.t(), &self.circle, key));
                std::iter::once(Item::Profile(key)).chain(quiet).chain(more).collect()
            },
            |(_, items)| items,
        );
        Some((shorten(&member.name, 24), items))
    }

    /// A tela, com o que a conversa de um amigo põe por cima dela.
    pub(super) fn with_friend_overlay(&self) -> Element<'_, Message> {
        let enlarged = self.visible_others().find_map(|other| {
            let id = self.talk_of(other)?.chat.enlarged?;
            let view = self.files_of(other)?.enlarged(id)?;
            Some(view.map(move |message| to_other(other, message)))
        });
        let menu = self.menu_now().filter(|(menu, _)| self.is_of_friends(menu.target));
        let menu = menu.filter(|(menu, _)| {
            menu.target == Target::Me || self.friend_options(menu.target).is_some()
        });
        let is_choosing = menu.is_some_and(|(_, is_leaving)| !is_leaving);
        let is_enlarged = enlarged.is_some();
        let enlarged = passing(enlarged, || {
            let (Some(other), id) = self.leaving.enlarged? else { return None };
            let view = self.files_of(other)?.enlarged(id)?;
            Some(view.map(move |message| to_other(other, message)))
        });
        let menu = menu.map(|(menu, is_leaving)| {
            let view: Element<'_, Message> = if menu.target == Target::Me {
                self.my_view(menu.at).map_or_else(|| space().into(), |it| menu::card(it, menu.at))
            } else {
                responsive(move |size| match self.friend_options(menu.target) {
                    Some((title, items)) => menu::view(title, items, menu.at, size),
                    None => space().into(),
                })
                .into()
            };
            crate::ui::motion::passing(is_leaving, view)
        });
        // Com outra coisa por cima, ninguém está olhando a lista.
        let peek = self.peek_view().filter(|_| !is_choosing && !is_enlarged);
        let frost = self.frost.as_ref();
        let dialog = self.hubs.dialog.map(|dialog| self.home().hub().dialog(dialog, frost));
        let profile = self.profile_view();
        let profile = profile.map(|profile| {
            dialog::over(frost, profile.view(), Some(Message::Profile(ProfileMessage::Close)))
        });
        let unlink = self.unlinking.and_then(|key| {
            let all = &self.computers.shown.all;
            let (_, it, _) = all.iter().find(|(it, ..)| *it == key)?;
            Some(crate::ui::preferences::unlink(self.t(), (key, &it.name), frost))
        });
        let room = unlink.or_else(|| self.home().question(frost));
        let dialog = dialog.or(profile).or(room).filter(|_| self.is_dialog_ready());
        // A tela de trás é sempre a mesma peça: abrir um quadro não a refaz.
        let is_busy = is_enlarged || is_choosing || dialog.is_some();
        stack![behind(is_busy, self.screen())]
            .push(slot(self.pip_view()))
            .push(enlarged)
            .push(slot(peek))
            .push(slot(menu))
            .push(slot(dialog))
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::super::TERMS;
    use super::*;
    use nekoyobu_storage::{Settings, Store};

    /// O pedido fica na lista até a resposta, mesmo fechando o programa, e nunca aparece dobrado.
    #[test]
    fn a_request_stays_until_answered_and_never_doubles() {
        let folder = std::env::temp_dir().join(format!("turma-pedido-{}", std::process::id()));
        let open = || {
            let mut settings = Store::at(&folder).load();
            settings.interface.nickname = "Leo".into();
            settings.interface.terms = TERMS;
            App::new(settings, Some(Store::at(&folder)), None)
        };
        let contact = Contact {
            key: PublicKey([7; 32]),
            mailbox: PublicKey([8; 32]),
            name: "Ana".to_owned(),
        };
        let bonds = |settings: &Settings| -> Vec<_> {
            settings.friends.iter().map(|friend| friend.bond).collect()
        };
        let mut leo = open();
        leo.wanted_by(&contact);
        assert!(leo.circle.fresh.len() == 1 && bonds(&leo.settings) == [Bond::Wants]);
        // O aviso leva ao pedido. Fechar deixa a resposta para depois, na lista.
        let say = |leo: &mut App, message| drop(leo.handle(Message::Friends(message)));
        let (id, shown) = (code(contact.key), |leo: &App| leo.toasts().len());
        assert_eq!(shown(&leo), 1);
        say(&mut leo, FriendsMessage::Consider(id.clone()));
        assert!(leo.has_dialog() && shown(&leo) == 0);
        say(&mut leo, FriendsMessage::Later(id.clone()));
        assert!(!leo.has_dialog() && bonds(&leo.settings) == [Bond::Wants]);
        say(&mut leo, FriendsMessage::Consider("outro".into()));
        assert!(!leo.has_dialog());
        drop(leo);
        // Aberto de novo mais tarde, ele continua lá, e o mesmo pedido chegando outra vez não conta.
        let mut leo = open();
        assert_eq!(bonds(&leo.settings), [Bond::Wants]);
        leo.wanted_by(&contact);
        assert!(leo.circle.fresh.is_empty() && bonds(&leo.settings) == [Bond::Wants]);
        say(&mut leo, FriendsMessage::Consider(id.clone()));
        say(&mut leo, FriendsMessage::Answer(id, false));
        assert!(!leo.has_dialog());
        leo.wanted_by(&contact);
        assert_eq!(bonds(&open().settings), [Bond::Refused]);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
