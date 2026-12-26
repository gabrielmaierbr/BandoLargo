//! Chamar um amigo, ser chamado, e as mensagens de quem eu silenciei.

use std::time::{Duration, Instant};

use iced::{Task, window};
use nekoyobu_network::{Invite, Mood, PublicKey};
use nekoyobu_storage::{Bond, Friend, SavedServer};

use super::alerts::{Lead, Topic};
use super::{App, CallPlace, Goal, Message, Stage, now};
use crate::bootstrap::ring_settings;
use crate::ui::ring;

/// Quanto tempo uma chamada toca.
const RINGS: Duration = Duration::from_secs(45);
/// O amigo responde na hora que recebeu. Sem isto, a versão dele não entende.
const ANSWERS: Duration = Duration::from_secs(4);
/// Mais que o maior prazo de silenciar, em segundos.
const LONGEST: u64 = 7 * 24 * 3600;

/// Um amigo me chamou para uma sala.
#[derive(Debug, Clone)]
pub struct Called {
    pub key: PublicKey,
    pub name: String,
    pub room: String,
    pub invite: Invite,
    pub at: Instant,
}

/// As chamadas de agora, dos dois lados.
#[derive(Default)]
pub struct Rings {
    /// Amigos me chamando.
    pub called: Vec<Called>,
    /// Os que chamei e ainda não receberam.
    pub calling: Vec<(PublicKey, Instant)>,
    /// Os que receberam e ainda não responderam: se eu sair, para de tocar.
    waiting: Vec<PublicKey>,
    /// Quem chamar assim que a sala tiver um convite.
    next: Vec<PublicKey>,
    /// A próxima sala é só para esta conversa, e não fica salva.
    pub is_private: bool,
    /// O aviso por cima de outro programa.
    pub window: Option<window::Id>,
}

impl App {
    /// As mensagens deste amigo não avisam agora.
    pub(super) fn is_quiet(&self, key: PublicKey) -> bool {
        self.circle.quiet.contains(&key)
    }

    /// Quem está silenciado agora. O que já venceu sai da lista.
    pub(super) fn follow_quiet(&mut self) {
        let now = now();
        let mut has_ended = false;
        // A 0.16.0 guardava a hora em milésimos: nenhum prazo que se escolhe chega tão longe.
        let is_over =
            |until: u64| until <= now || (until > now + LONGEST && until < Friend::FOREVER);
        for friend in &mut self.settings.friends {
            if friend.quiet_until.take_if(|until| is_over(*until)).is_some() {
                has_ended = true;
            }
        }
        let servers = self.settings.servers.iter_mut().map(|server| &mut server.quiet);
        for all in std::iter::once(&mut self.settings.quiet).chain(servers) {
            let before = all.len();
            all.retain(|_, until| !is_over(*until));
            has_ended |= all.len() != before;
        }
        let friends = self.settings.friends.iter().filter(|friend| friend.quiet_until.is_some());
        let all = friends.map(|friend| &friend.key).chain(self.settings.quiet.keys());
        self.circle.quiet = all.filter_map(|key| key.parse().ok()).collect();
        if has_ended {
            self.persist();
        }
    }

    /// Silencia as mensagens desta pessoa por tantos segundos. `None` as traz de volta.
    pub(super) fn quiet(&mut self, key: PublicKey, seconds: Option<u64>) {
        let hex = key.to_string();
        let until = seconds.map(|it| now().saturating_add(it).min(Friend::FOREVER));
        if let Some(friend) = self.settings.friends.iter_mut().find(|friend| friend.key == hex) {
            friend.quiet_until = until;
            // O que se escolheu antes da amizade não vale mais.
            self.settings.quiet.remove(&hex);
        } else if let Some(until) = until {
            self.settings.quiet.insert(hex, until);
        } else {
            self.settings.quiet.remove(&hex);
        }
        self.persist();
        self.follow_quiet();
    }

    /// O mesmo, para um canal de texto de um servidor da lista. `None`: todos eles.
    pub(super) fn quiet_channel(
        &mut self,
        index: usize,
        channel: Option<i64>,
        seconds: Option<u64>,
    ) {
        let Some(saved) = self.settings.servers.get_mut(index) else { return };
        let id = channel.map_or_else(|| SavedServer::WHOLE.to_owned(), |id| id.to_string());
        match seconds {
            Some(time) => {
                let until = now().saturating_add(time).min(Friend::FOREVER);
                saved.quiet.insert(id, until);
            }
            None => _ = saved.quiet.remove(&id),
        }
        self.persist();
    }

    /// Este amigo me chamou para uma sala.
    pub(super) fn ring(&mut self, key: PublicKey, invite: Invite, room: String) {
        let here = match &self.stage {
            Stage::Call(call) => call.snapshot.invite.as_ref(),
            _ => None,
        };
        // Já estou lá.
        if here.is_some_and(|here| here.secret == invite.secret) {
            return;
        }
        let (name, at) = (self.name_of(key), Instant::now());
        // Ocupado: nem aparece. Quem chama fica sabendo, e aqui fica só o aviso de que houve.
        if self.is_busy() {
            if let Some((Some(line), _)) = self.circle.line(key) {
                line.decline();
            }
            let words = (self.t().friends.missed)(&self.name_of(key));
            self.news = Topic::Call.lead(words, Lead::Friend(key));
            return;
        }
        self.is_calling |= !self.focused;
        self.rings.called.retain(|called| called.key != key);
        self.rings.called.push(Called { key, name, room, invite, at });
    }

    /// Quem chamava desistiu, ou demorei.
    pub(super) fn missed(&mut self, key: PublicKey) {
        let before = self.rings.called.len();
        self.rings.called.retain(|called| called.key != key);
        if self.rings.called.len() < before {
            let words = (self.t().friends.missed)(&self.name_of(key));
            self.news = Topic::Call.lead(words, Lead::Friend(key));
        }
    }

    /// O amigo recebeu a minha chamada, ou não quer vir.
    pub(super) fn rang(&mut self, key: PublicKey) {
        let before = self.rings.calling.len();
        self.rings.calling.retain(|(called, _)| *called != key);
        if self.rings.calling.len() < before {
            self.rings.waiting.push(key);
            self.news = Topic::Call
                .lead((self.t().friends.invite_sent)(&self.name_of(key)), Lead::Friend(key));
        }
    }

    pub(super) fn declined(&mut self, key: PublicKey) {
        if self.rings.waiting.contains(&key) {
            self.rings.waiting.retain(|it| *it != key);
            let mood = self.circle.lives.get(&key).map(crate::friends::Live::mood);
            let words = if mood == Some(Some(Mood::Busy)) {
                self.t().moods.is_busy
            } else {
                self.t().friends.declined
            };
            self.news = Topic::Call.lead(words(&self.name_of(key)), Lead::Friend(key));
        }
    }

    /// Esquece as chamadas velhas, percebe quem não respondeu à minha, e toca.
    pub(super) fn follow_calls(&mut self) -> Task<Message> {
        self.follow_quiet();
        let old = self.rings.called.iter().find(|called| called.at.elapsed() > RINGS);
        if let Some(key) = old.map(|called| called.key) {
            self.missed(key);
        }
        if let Some(at) = self.rings.calling.iter().position(|(_, at)| at.elapsed() > ANSWERS) {
            let (key, _) = self.rings.calling.remove(at);
            let words = (self.t().friends.too_old)(&self.name_of(key));
            self.news = Topic::Trouble.lead(words, Lead::Friend(key));
        }
        if let Stage::Call(call) = &self.stage {
            let people = &call.snapshot.people;
            self.rings.waiting.retain(|key| people.iter().all(|it| it.identity != Some(*key)));
            if call.snapshot.invite.is_some() {
                for key in std::mem::take(&mut self.rings.next) {
                    self.call_friend(key);
                }
            }
        }
        let deafened = matches!(&self.stage, Stage::Call(call) if call.mute().is_deafened());
        if let Some(cues) = &self.cues {
            cues.ring(!self.rings.called.is_empty() && self.settings.sounds.enabled && !deafened);
        }
        self.follow_ring_window()
    }

    /// Com outro programa na frente, o aviso aparece por cima dele, sem tirar a vez dele.
    fn follow_ring_window(&mut self) -> Task<Message> {
        let wanted = !self.rings.called.is_empty() && (!self.focused || self.away);
        match self.rings.window {
            Some(id) if !wanted => {
                self.rings.window = None;
                window::close(id)
            }
            None if wanted && self.main.is_some() => {
                let (id, opening) = window::open(ring_settings(ring::SIZE));
                self.rings.window = Some(id);
                opening.then(window::raw_id::<Message>).then(|window| {
                    nekoyobu_window::show_quietly(window);
                    Task::none()
                })
            }
            _ => Task::none(),
        }
    }

    /// Chama um amigo para a sala em que estou.
    pub(super) fn call_friend(&mut self, key: PublicKey) {
        let Stage::Call(call) = &self.stage else { return };
        let snapshot = &call.snapshot;
        let Some(invite) = snapshot.invite.as_ref().filter(|_| self.voice.is_none()) else {
            return;
        };
        if let Some((Some(room), _)) = self.circle.line(key) {
            room.call(invite, &snapshot.room);
            self.invited |= !self.rings.is_private;
            self.rings.calling.retain(|(other, _)| *other != key);
            self.rings.calling.push((key, Instant::now()));
        }
    }

    /// Abre uma sala só para nós dois, e já o chama. Em uma sala, chama para ela.
    pub(super) fn ring_friend(&mut self, key: PublicKey) {
        let is_in_room = matches!(self.stage, Stage::Call(_)) && self.voice.is_none();
        if is_in_room {
            return self.call_friend(key);
        }
        self.circle.open = None;
        self.prepare(Goal::Create);
        if !matches!(self.stage, Stage::Lobby(_)) {
            return;
        }
        let name =
            (self.t().friends.together)(&self.settings.interface.nickname, &self.name_of(key));
        self.room_name = name;
        (self.rings.next, self.rings.is_private) = (vec![key], true);
        self.enter();
        self.rings.is_private = false;
    }

    /// Amigos online que já estiveram nesta sala salva e não estão nela agora.
    pub(super) fn absent(&self) -> Vec<PublicKey> {
        let Stage::Call(call) = &self.stage else { return Vec::new() };
        let saved = self.saved_as.as_ref().filter(|_| self.voice.is_none());
        let Some(room) =
            saved.and_then(|key| self.settings.rooms.iter().find(|room| room.key == *key))
        else {
            return Vec::new();
        };
        let is_friend = |hex: &String| {
            let mut friends = self.settings.friends.iter();
            friends.any(|friend| friend.key == *hex && friend.bond == Bond::Friends)
        };
        let keys = room.keys.iter().filter(|hex| is_friend(hex));
        let keys = keys.filter_map(|hex| hex.parse::<PublicKey>().ok());
        let is_away = |key: &PublicKey| {
            let is_here = call.snapshot.people.iter().any(|it| it.identity == Some(*key));
            !is_here && self.circle.lives.get(key).is_some_and(crate::friends::Live::is_online)
        };
        keys.filter(is_away).collect()
    }

    pub(super) fn call_all(&mut self) {
        for key in self.absent() {
            self.call_friend(key);
        }
    }

    /// Quem chamei e ainda não veio deixa de ser chamado: a sala vai ficar sem mim.
    pub(super) fn call_off(&mut self) {
        let called = self.rings.calling.drain(..).map(|(key, _)| key);
        let all: Vec<_> = called.chain(std::mem::take(&mut self.rings.waiting)).collect();
        for key in all {
            if let Some((Some(room), _)) = self.circle.line(key) {
                room.call_off();
            }
        }
        self.rings.next.clear();
    }

    pub(super) fn answer_call(&mut self, key: PublicKey, yes: bool) -> Task<Message> {
        let mut all = self.rings.called.iter();
        let Some(index) = all.position(|called| called.key == key) else { return Task::none() };
        let called = self.rings.called.remove(index);
        if !yes {
            if let Some((Some(room), _)) = self.circle.line(key) {
                room.decline();
            }
            return self.follow_calls();
        }
        if self.tab.is_some() {
            self.close_settings();
        }
        let goal = self.saved_goal(&called.invite).unwrap_or(Goal::Join(called.invite));
        // Quem atende quer falar agora: sem a tela de conferir o som.
        self.prepare(goal);
        self.enter();
        self.call_place = CallPlace::Large;
        let front = Task::done(self.main).and_then(|main| {
            window::set_mode(main, window::Mode::Windowed)
                .chain(window::minimize(main, false))
                .chain(window::gain_focus(main))
        });
        Task::batch([self.follow_calls(), front])
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::app;
    use super::*;
    use crate::ui::friends::FriendsMessage;

    #[test]
    fn a_call_rings_for_a_while_and_can_be_declined() {
        let mut app = app("Ana");
        let invite = Invite { server: Some("x".into()), ..Invite::new(Vec::new()).unwrap() };
        let key = PublicKey([1; 32]);
        app.ring(key, invite.clone(), "Toca".into());
        // Insistir não vira outra chamada.
        app.ring(key, invite.clone(), "Toca".into());
        let _ = app.follow_calls();
        assert_eq!(app.rings.called.len(), 1);
        let _ = app.handle(Message::AnswerCall(key, false));
        assert!(app.rings.called.is_empty() && matches!(app.stage, Stage::Home));
        // Sem resposta, ela acaba, e fica o aviso.
        app.ring(key, invite, "Toca".into());
        if let Some(old) = Instant::now().checked_sub(RINGS + Duration::from_secs(1)) {
            app.rings.called[0].at = old;
            let _ = app.follow_calls();
            assert!(app.rings.called.is_empty() && app.news.take().is_some());
        }
        // Quem tem uma versão antiga não responde.
        let late = Instant::now().checked_sub(ANSWERS * 2);
        app.rings.calling = late.map(|at| (key, at)).into_iter().collect();
        let _ = app.follow_calls();
        assert!(app.rings.calling.is_empty() && app.news.is_some());
    }

    #[test]
    fn a_friend_can_be_quiet_for_a_time_or_for_good() {
        let mut app = app("Ana");
        let key = PublicKey([1; 32]);
        app.settings.friends.push(Friend {
            key: key.to_string(),
            name: "Leo".into(),
            bond: Bond::Friends,
            ..Friend::default()
        });
        let quiet = |app: &mut App, time| {
            let _ = app.handle(Message::Friends(FriendsMessage::Quiet(key, time)));
        };
        quiet(&mut app, Some(3600));
        assert!(app.is_quiet(key));
        // Contra o relógio de verdade: uma hora são 3600 segundos.
        let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
        let left = app.settings.friends[0].quiet_until.unwrap() - clock.as_secs();
        assert!((3595..=3601).contains(&left), "{left}");
        app.settings.friends[0].quiet_until = Some(now() - 1);
        app.follow_quiet();
        assert!(!app.is_quiet(key) && app.settings.friends[0].quiet_until.is_none());
        quiet(&mut app, Some(Friend::FOREVER));
        assert_eq!(app.settings.friends[0].quiet_until, Some(Friend::FOREVER));
        quiet(&mut app, None);
        assert!(!app.is_quiet(key));
    }
}
