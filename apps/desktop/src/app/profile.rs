//! A prévia do perfil de alguém, e o desfoque atrás de cada quadro.

use std::time::{Duration, Instant};

use iced::widget::image::Handle;
use iced::{Element, Task, clipboard, window};
use nekoyobu_hub::Role;
use nekoyobu_network::{Feed, Look, Mood, PeerId, PublicKey, code};

use super::{App, Message, Stage, in_background};
use crate::pictures::frosted;
use crate::ui::friends::FriendsMessage;
use crate::ui::menu::Target;
use crate::ui::motion::{LEAVE, enter};
use crate::ui::peek::{Peek, Spot, Whom, float};
use crate::ui::profile::{Mine, Place, Profile};
use crate::ui::stage::StageMessage;

/// O que estava na tela, como um menu, some antes da foto do fundo.
const SETTLE: Duration = Duration::from_millis(30);
/// Sem a foto depois disto, o quadro aparece sem o desfoque.
const PATIENCE: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileMessage {
    Open(PublicKey),
    Close,
    /// Copia o ID.
    Copy,
    /// Abre a conversa.
    Talk,
    /// Assiste à transmissão desta pessoa, ou para de assistir.
    Watch(PeerId, bool),
}

async fn pause(time: Duration) {
    tokio::time::sleep(time).await;
}

impl App {
    /// Há um quadro por cima da tela.
    pub(super) fn has_dialog(&self) -> bool {
        self.hubs.dialog.is_some()
            || self.profile.is_some()
            || self.report.is_some()
            || self.shows_calls
            || self.guide.is_some()
            || self.circle.considering.is_some()
            || self.cropping.is_some()
            || self.circle.naming.is_some()
            || self.question.is_some()
            || self.camera_page.is_some()
            || self.forgetting.is_some()
            || self.unlinking.is_some()
            || self.renaming.is_some()
    }

    /// Enquanto a foto do fundo não chega, a tela continua como estava.
    pub(super) const fn is_dialog_ready(&self) -> bool {
        !self.is_frosting
    }

    /// Ao abrir um quadro, tira uma foto da tela e a desfoca. `had`: já havia um.
    pub(super) fn follow_frost(&mut self, had: bool) -> Task<Message> {
        if !self.has_dialog() {
            (self.frost, self.is_frosting) = (None, false);
            return Task::none();
        }
        let Some(id) = self.main.filter(|_| !had && !self.away) else { return Task::none() };
        self.is_frosting = true;
        self.frosts += 1;
        let number = self.frosts;
        // O menu que levou até aqui ainda está sumindo: na foto, ele ficaria atrás do quadro.
        let settle = if self.is_clearing() { LEAVE + SETTLE } else { SETTLE };
        let shot = Task::future(pause(settle))
            .then(move |()| window::screenshot(id))
            .then(|shot| {
                let size = (shot.size.width, shot.size.height);
                in_background(move || frosted(&shot.rgba, size))
            })
            .map(move |frost| Message::Frosted(number, frost.flatten()));
        let late =
            Task::perform(pause(settle + PATIENCE), move |()| Message::Frosted(number, None));
        Task::batch([shot, late])
    }

    pub(super) fn frosted(&mut self, number: u32, frost: Option<Handle>) {
        if number == self.frosts && self.has_dialog() {
            // Depois de o quadro aparecer, a tela já o mostra: a foto não serve mais.
            if self.is_frosting {
                self.frost = frost;
            }
            self.is_frosting = false;
        }
    }

    pub(super) fn profile(&mut self, message: ProfileMessage) -> Task<Message> {
        match message {
            ProfileMessage::Open(key) => {
                self.portraits.close_banners();
                self.profile = Some(key);
                self.follow_profile();
                self.follow_faces();
            }
            ProfileMessage::Close => self.close_profile(),
            ProfileMessage::Copy => {
                if let Some(key) = self.profile {
                    self.circle.copied = Some(Instant::now());
                    return clipboard::write(code(key));
                }
            }
            ProfileMessage::Watch(id, on) => {
                self.close_profile();
                return self.stage(StageMessage::Watch(Feed::Screen, id, on));
            }
            ProfileMessage::Talk => {
                let Some(key) = self.profile else { return Task::none() };
                self.close_profile();
                self.tab = None;
                return self.friends(FriendsMessage::Expand(key));
            }
        }
        Task::none()
    }

    pub(super) fn close_profile(&mut self) {
        self.profile = None;
        self.portraits.close_banners();
    }

    /// Quem está na chamada com esta chave.
    fn in_call(&self, key: PublicKey) -> Option<&nekoyobu_network::Person> {
        let Stage::Call(call) = &self.stage else { return None };
        call.snapshot.people.iter().find(|person| person.identity == Some(key))
    }

    /// A imagem larga pode chegar com o perfil já aberto.
    pub(super) fn follow_profile(&mut self) {
        let Some(key) = self.faced() else { return };
        // A minha já está aqui.
        if self.is_mine(Some(key)) && self.profile.is_none() {
            return;
        }
        // De quem está bloqueado, nem isso aparece.
        if self.blocked.iter().any(|(blocked, _)| *blocked == key) {
            return;
        }
        let look = {
            let friend = self.circle.lives.get(&key);
            let friend = friend.and_then(|live| live.snapshot.people.first());
            let near = [friend, self.in_call(key)].into_iter().flatten();
            let mut all = near.map(|person| &person.banner).chain(self.hub_faces.banner(key));
            all.find(|look| look.still.is_some()).cloned()
        };
        self.portraits.set_banner(Some(key), look.unwrap_or_else(Look::default));
        let effect = {
            let friend = self.circle.lives.get(&key);
            let friend = friend.and_then(|live| live.snapshot.people.first());
            let near = [friend, self.in_call(key)].into_iter().flatten();
            let mut all = near.map(|person| &person.effect).chain(self.hub_faces.effect(key));
            all.find(|look| look.still.is_some()).cloned()
        };
        self.portraits.wear(key, effect.unwrap_or_else(Look::default));
    }

    /// O nome desta pessoa, de onde ela for conhecida.
    pub(super) fn known_name(&self, key: PublicKey) -> Option<String> {
        let friend = Some(self.name_of(key)).filter(|name| !name.is_empty());
        let member = || {
            let mut all = self.hubs.lives.iter().flat_map(|live| &live.state.members);
            Some(all.find(|member| member.key == key)?.name.clone())
        };
        let person = || Some(self.in_call(key)?.name.clone());
        friend.or_else(member).or_else(person)
    }

    /// De quem é o perfil à vista, inteiro ou em miniatura.
    pub(super) fn faced(&self) -> Option<PublicKey> {
        self.profile.or_else(|| self.known_as(self.peek?.whom))
    }

    fn known_as(&self, whom: Whom) -> Option<PublicKey> {
        match whom {
            Whom::Key(key) => Some(key),
            Whom::Peer(None) => self.identity.as_ref().map(|it| it.key()),
            Whom::Peer(Some(id)) => {
                let Stage::Call(call) = &self.stage else { return None };
                call.snapshot.people.iter().find(|person| person.id == id)?.identity
            }
        }
    }

    /// Mostra a miniatura de alguém, ou a tira.
    pub(super) fn peek(&mut self, peek: Option<Peek>) {
        self.peek = peek;
        if self.profile.is_none() {
            self.portraits.close_banners();
            self.follow_profile();
            self.follow_faces();
        }
    }

    pub(super) fn peek_view(&self) -> Option<Element<'_, Message>> {
        let peek = self.peek.filter(|_| self.profile.is_none())?;
        let card = self.profile_of(self.known_as(peek.whom)?).small(None);
        Some(float(enter(1_u64, card), Spot::Beside(peek.beside)))
    }

    /// O meu cartão, com o status para escolher.
    pub(super) fn my_view(&self, at: Option<iced::Point>) -> Option<Element<'_, Message>> {
        let me = self.identity.as_ref()?.key();
        Some(self.profile_of(me).small(Some(Mine { chosen: self.chosen_mood(), at })))
    }

    /// Há uma faixa à vista: a barra dela anda.
    pub(super) fn shows_tune(&self) -> bool {
        let mine = self.menu.is_some_and(|menu| menu.target == Target::Me);
        let mine = mine.then(|| self.identity.as_ref().map(|it| it.key())).flatten();
        let key = self.faced().or(mine);
        key.is_some_and(|key| self.profile_of(key).listening.is_some())
    }

    pub(super) fn profile_view(&self) -> Option<Profile<'_>> {
        self.profile.map(|key| self.profile_of(key))
    }

    fn profile_of(&self, key: PublicKey) -> Profile<'_> {
        let t = self.t();
        let is_me = self.identity.as_ref().is_some_and(|it| it.key() == key);
        let id = code(key);
        let friends = &self.settings.friends;
        let place = friends.iter().position(|friend| friend.code == id);
        let friend = place.map(|place| &friends[place]);
        let live = self.circle.lives.get(&key);
        let person = self.in_call(key);
        let hubs = self.hubs.lives.iter().zip(&self.settings.servers);
        let shared: Vec<_> = hubs
            .filter_map(|(live, saved)| {
                let mut members = live.state.members.iter();
                Some((live, saved, members.find(|member| member.key == key)?))
            })
            .collect();
        // O que vale é o servidor à vista. Fora dele, basta um em que não seja bot.
        let page = self.shown().and_then(|index| self.hubs.lives.get(index));
        let here = shared.iter().find(|(it, ..)| page.is_some_and(|page| std::ptr::eq(page, *it)));
        let everywhere = !shared.is_empty() && shared.iter().all(|(.., member)| member.bot);
        let is_bot = here.map_or(everywhere, |(.., member)| member.bot);
        let mine = is_me.then(|| self.settings.interface.nickname.clone());
        let name = mine.or_else(|| self.known_name(key)).unwrap_or(id);
        let peers = [live.and_then(|live| live.peer), person.map(|person| person.id)];
        let photo = if is_me {
            self.portraits.of(None)
        } else {
            let mut near = peers.into_iter().flatten();
            near.find_map(|peer| self.portraits.of(Some(peer)))
                .or_else(|| self.portraits.of_member(key))
        };
        let places = shared.iter().map(|(live, saved, member)| {
            let role = match member.role {
                Role::Owner => Some(t.hub.owner),
                Role::Admin => Some(t.hub.admin),
                Role::Member => None,
            };
            let grades = live.state.grades.iter().filter(|it| member.grades.contains(&it.id));
            let grades = grades.map(|grade| (grade.name.as_str(), grade.color)).collect();
            Place { server: &saved.name, role, grades }
        });
        let is_blocked = self.blocked.iter().any(|(blocked, _)| *blocked == key);
        let phrases = shared.iter().map(|(.., member)| member.phrase.as_str());
        Profile {
            t,
            key,
            name,
            index: place.map_or(usize::from(key.0[0]), |place| place + 1),
            photo,
            banner: self.portraits.banner((!is_me).then_some(key)),
            effect: if is_me { self.portraits.effect(None) } else { self.portraits.effect_of(key) },
            is_me,
            is_bot,
            screen: person
                .filter(|person| person.stream.screen.is_some())
                .map(|person| (person.id, person.watched.screen)),
            mood: if is_me {
                Some(self.mood())
            } else {
                // O amigo conta melhor que o servidor, e a chamada mostra quem está nela.
                let friend = live.and_then(crate::friends::Live::mood);
                let mut members = shared.iter().filter(|(.., member)| member.online);
                let member = members.next().map(|(.., member)| member.mood);
                let here = person.filter(|person| person.connected).map(|_| Mood::Online);
                friend.filter(|mood| mood.is_visible()).or(member).or(here)
            },
            playing: {
                let friend = live.and_then(crate::friends::Live::playing);
                let playing = if is_me { self.my_playing() } else { friend };
                playing.map(|it| (it, self.portraits.icon((!is_me).then_some(key))))
            },
            listening: {
                let tune = live.and_then(crate::friends::Live::listening);
                let tune = if is_me { self.my_tune() } else { tune.filter(|_| !is_blocked) };
                tune.map(|it| (it, self.portraits.cover((!is_me).then_some(key))))
            },
            phrase: if is_me {
                Some(self.phrase()).filter(|phrase| !phrase.is_empty())
            } else {
                let friend = live.and_then(crate::friends::Live::phrase);
                let here = person.map(|person| person.phrase.as_str());
                let mut all = friend.into_iter().chain(here).chain(phrases);
                all.find(|phrase| !phrase.is_empty()).filter(|_| !is_blocked)
            },
            places: places.collect(),
            bond: friend.map(|friend| friend.bond),
            has_friends: self.settings.interface.friends,
            is_blocked,
            copied: self.circle.copied,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::app;
    use super::super::{HubDialog, HubMessage};
    use super::*;
    use crate::ui::menu::Menu;
    use crate::ui::preferences::Tab;

    #[test]
    fn a_dialog_opens_over_the_same_screen_and_goes_away() {
        let mut app = app("Ana");
        let mine = app.identity.as_ref().unwrap().key();
        let _ = app.handle(Message::Hub(HubMessage::Open(Some(HubDialog::Enter))));
        // Sem janela, como nos testes, não há foto a esperar.
        assert!(app.has_dialog() && app.is_dialog_ready() && app.hubs.page.is_none());
        let _ = app.handle(Message::Go(false));
        assert!(!app.has_dialog());
        let _ = app.handle(Message::Profile(ProfileMessage::Open(mine)));
        let view = app.profile_view().unwrap();
        assert!(view.is_me && view.name == "Ana" && view.mood.is_some() && view.bond.is_none());
        // Um atraso de outra abertura não troca o fundo desta.
        app.is_frosting = true;
        app.frosted(app.frosts + 1, None);
        assert!(!app.is_dialog_ready());
        app.frosted(app.frosts, None);
        assert!(app.is_dialog_ready());
        let _ = app.handle(Message::OpenProfile);
        assert!(app.profile.is_none() && app.tab == Some(Tab::Profile));
    }

    /// A miniatura mostra o que o perfil mostra, e dá lugar ao que se abre por cima.
    #[test]
    fn the_small_profile_gives_way_to_the_rest() {
        let mut app = app("Ana");
        let bia = PublicKey([5; 32]);
        let beside = iced::Rectangle::with_size(iced::Size::new(200.0, 40.0));
        let peek = |whom| Message::Peek(Some(Peek { whom, beside }));
        let _ = app.handle(peek(Whom::Key(bia)));
        assert!(app.peek_view().is_some() && app.faced() == Some(bia) && !app.shows_tune());
        let _ = app.handle(Message::Menu(Some(Menu { target: Target::Me, at: None })));
        assert!(app.peek_view().is_none() && app.my_view(None).is_some());
        // Fora de uma chamada, não há a quem este número pertença.
        let _ = app.handle(peek(Whom::Peer(Some(nekoyobu_network::PeerId(4)))));
        assert!(app.peek_view().is_none());
        let _ = app.handle(peek(Whom::Peer(None)));
        assert!(app.peek_view().is_some());
        let _ = app.handle(Message::Profile(ProfileMessage::Open(bia)));
        assert!(app.peek_view().is_none() && app.faced() == Some(bia));
    }

    #[test]
    fn a_stranger_can_become_a_friend_from_the_profile() {
        let mut app = app("Ana");
        let bia = PublicKey([5; 32]);
        let _ = app.handle(Message::Profile(ProfileMessage::Open(bia)));
        let bond = |app: &App| app.profile_view().unwrap().bond;
        assert_eq!((bond(&app), app.profile_view().unwrap().name), (None, code(bia)));
        let _ = app.handle(Message::Friends(FriendsMessage::AddKey(bia)));
        assert_eq!(bond(&app), Some(nekoyobu_storage::Bond::Asked));
    }
}
