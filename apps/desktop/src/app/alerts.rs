//! O que o programa avisa: o que aconteceu, o que falta e quem está chamando.

use std::time::{Duration, Instant};

use bandolargo_network::{Invite, Phase, PublicKey, code};
use bandolargo_storage::Settings;
use bandolargo_window::Firewall;

use super::{App, GameMessage, Goal, Message, Stage, Strange};
use crate::people::is_namesake;
use crate::ui::friends::FriendsMessage;
use crate::ui::icons::Icon;
use crate::ui::theme::Kind;
use crate::ui::toast::Toast;
use crate::ui::widgets::shorten;
use crate::update::Status;

/// Quanto tempo um convite de amigo fica à vista.
const RINGS: Duration = Duration::from_secs(60);
/// O amigo responde na hora que recebeu. Sem isto, a versão dele não entende.
const ANSWERS: Duration = Duration::from_secs(4);

/// Um amigo me chamou para uma sala.
#[derive(Debug, Clone)]
pub struct Called {
    pub key: PublicKey,
    pub name: String,
    pub room: String,
    pub invite: Invite,
    pub at: Instant,
}

/// Avisos que continuam valendo, e que a pessoa já fechou.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Told {
    Update(String),
    Microphone,
    Output,
    Firewall,
    NotSaved,
}

impl App {
    pub(super) fn toasts(&self) -> Vec<Toast<'_>> {
        let t = self.t();
        let mut all = Vec::new();
        for called in &self.called {
            let f = &t.friends;
            let answer = |yes| Message::AnswerCall(called.key, yes);
            all.push(
                Toast::new(|c| c.success, (f.calls_you)(&called.name, &called.room))
                    .icon(Icon::Friend)
                    .action(f.not_now, Kind::Secondary, answer(false))
                    .action(f.join, Kind::Open, answer(true)),
            );
        }
        // Um por vez. Os outros também estão na lista de amigos.
        if let Some((_, friend)) = self.circle.fresh.iter().find_map(|code| self.request(code)) {
            let (code, name) = (friend.code.clone(), shorten(&friend.name, 26));
            let send = Message::Friends;
            all.push(
                Toast::new(|c| c.accent, (t.friends.asked_you)(&name))
                    .icon(Icon::Friend)
                    .press(send(FriendsMessage::Consider(code.clone())))
                    .close(send(FriendsMessage::Later(code))),
            );
        }
        // Um pedido por vez.
        let call = match &self.stage {
            Stage::Call(call) => Some(call),
            _ => None,
        };
        if let Some(arrival) = call.and_then(|call| call.snapshot.arrivals.first()) {
            let answer = |yes| Message::Decide(arrival.id, yes);
            let Settings { people, friends, .. } = &self.settings;
            let is_doubtful = is_namesake(people, friends, &arrival.name, arrival.key);
            let code = arrival.key.map(|key| (t.room.their_code)(&code(key)) + ".");
            let words = [Some((t.room.wants_in)(&arrival.name)), code]
                .into_iter()
                .chain([is_doubtful.then(|| t.room.namesake.to_owned())])
                .flatten();
            let words = words.collect::<Vec<_>>().join(" ");
            let toast = if is_doubtful {
                Toast::new(|c| c.warning, words)
            } else {
                Toast::new(|c| c.info, words)
            };
            all.push(
                toast
                    .icon(Icon::Enter)
                    .action(t.room.refuse, Kind::Secondary, answer(false))
                    .action(t.room.accept, Kind::Primary, answer(true)),
            );
        }
        if let Some(game) = self.suggested_game() {
            let words = (t.share.game_open)(&shorten(&game.source.name, 30));
            all.push(
                Toast::new(|c| c.accent, words)
                    .icon(Icon::Screen)
                    .action(t.share.game_not, Kind::Quiet, Message::Game(GameMessage::NotOne))
                    .action(t.share.start, Kind::Primary, Message::Game(GameMessage::Share))
                    .close(Message::Game(GameMessage::Dismiss)),
            );
        }
        if let Some(Strange { name, key, .. }) = &self.strange {
            let words = (t.room.strange_host)(name, &code(*key));
            all.push(
                Toast::new(|c| c.warning, words)
                    .icon(Icon::Shield)
                    .action(t.room.stay_out, Kind::Secondary, Message::Stranger(false))
                    .action(t.room.enter_anyway, Kind::Primary, Message::Stranger(true)),
            );
        }
        if crate::crash::has_news() {
            all.push(
                Toast::new(|c| c.danger, t.crash.minor)
                    .action(t.crash.see, Kind::Secondary, Message::Fault(true))
                    .close(Message::Fault(false)),
            );
        }
        if let Some(notice) = &self.notice {
            all.push(Toast::new(|c| c.warning, notice).close(Message::DismissNotice));
        }
        if let Some((news, _)) = &self.news {
            all.push(Toast::new(|c| c.info, news).icon(Icon::Chat).close(Message::DismissNotice));
        }
        let other = self.other_account.as_ref();
        if let Some(name) = other.filter(|_| matches!(self.stage, Stage::Home)) {
            let words = (t.settings.other_account)(&shorten(name, 24));
            all.push(
                Toast::new(|c| c.info, words)
                    .icon(Icon::Person)
                    .action(t.settings.keep_this, Kind::Secondary, Message::OtherAccount(false))
                    .action(t.settings.use_other, Kind::Primary, Message::OtherAccount(true)),
            );
        }
        let still = [self.call_alerts(), self.other_alerts()];
        all.extend(still.into_iter().flatten().filter_map(|(told, toast)| {
            let Some(told) = told else { return Some(toast) };
            (!self.told.contains(&told)).then(|| toast.close(Message::Dismiss(told)))
        }));
        all
    }

    /// Da chamada. Sem um nome, o aviso não se fecha: ele some quando se resolver.
    fn call_alerts(&self) -> Vec<(Option<Told>, Toast<'_>)> {
        let t = &self.t().room;
        let Stage::Call(call) = &self.stage else { return Vec::new() };
        let mut all = Vec::new();
        let words = |title: &str, text: &str| format!("{title} {text}");
        let other = || (t.choose_other, Kind::Secondary, Message::OpenVoice);
        if call.snapshot.phase == Phase::Reconnecting {
            let words = words(t.reconnecting_title, t.reconnecting_text);
            all.push((None, Toast::new(|c| c.warning, words).busy()));
        }
        if !call.engine().has_microphone() {
            let mut toast = Toast::new(|c| c.danger, words(t.missing_title, t.missing_text));
            toast.actions.push(other());
            all.push((Some(Told::Microphone), toast));
        }
        if !call.engine().has_output() {
            let mut toast = Toast::new(|c| c.danger, words(t.silent_title, t.silent_text));
            toast.actions.push(other());
            all.push((Some(Told::Output), toast));
        }
        all
    }

    fn other_alerts(&self) -> Vec<(Option<Told>, Toast<'_>)> {
        let t = self.t();
        let mut all = Vec::new();
        if matches!(self.stage, Stage::Lobby(..)) {
            let s = &t.settings;
            match self.firewall {
                Firewall::Open => {}
                Firewall::Unasked => {
                    all.push((Some(Told::Firewall), Toast::new(|c| c.info, s.firewall_ask)));
                }
                Firewall::Blocked => {
                    let toast = Toast::new(|c| c.warning, s.firewall_blocked);
                    let toast =
                        toast.action(s.firewall_open, Kind::Secondary, Message::AllowFirewall);
                    all.push((Some(Told::Firewall), toast));
                }
            }
        }
        if self.not_saved {
            let toast = Toast::new(|c| c.warning, t.settings.not_saved);
            all.push((Some(Told::NotSaved), toast));
        }
        if matches!(self.stage, Stage::Home) && self.tab.is_none() {
            let u = &t.update;
            let update = match &self.update {
                Status::Found(version) => {
                    Some((version, (u.found)(version), u.get, Message::DownloadUpdate))
                }
                Status::Ready(version) => {
                    Some((version, (u.ready)(version), u.install, Message::InstallUpdate))
                }
                _ => None,
            };
            all.extend(update.map(|(version, words, label, message)| {
                let toast = Toast::new(|c| c.info, words).icon(Icon::Refresh);
                let toast = toast.action(label, Kind::Primary, message);
                (Some(Told::Update(version.clone())), toast)
            }));
        }
        all
    }

    /// Esquece os convites velhos, e percebe quem não respondeu ao meu.
    pub(super) fn follow_calls(&mut self) {
        self.called.retain(|called| called.at.elapsed() < RINGS);
        if let Some(index) = self.calling.iter().position(|(_, at)| at.elapsed() > ANSWERS) {
            let (key, _) = self.calling.remove(index);
            let words = (self.t().friends.too_old)(&self.name_of(key));
            self.news = Some((words, Instant::now()));
        }
    }

    /// Chama um amigo para a sala em que estou.
    pub(super) fn call_friend(&mut self, key: PublicKey) {
        let Stage::Call(call) = &self.stage else { return };
        let snapshot = &call.snapshot;
        let Some(invite) = &snapshot.invite else { return };
        if let Some((Some(room), _)) = self.circle.line(key) {
            room.call(invite, &snapshot.room);
            self.invited = true;
            self.calling.retain(|(other, _)| *other != key);
            self.calling.push((key, Instant::now()));
        }
    }

    pub(super) fn answer_call(&mut self, key: PublicKey, yes: bool) {
        let Some(index) = self.called.iter().position(|called| called.key == key) else { return };
        let called = self.called.remove(index);
        if !yes {
            return;
        }
        if matches!(self.stage, Stage::Call(_)) {
            self.close_call(false);
        }
        if self.tab.is_some() {
            self.close_settings();
        }
        let goal = self.saved_goal(&called.invite).unwrap_or(Goal::Join(called.invite));
        self.begin(goal);
    }
}

#[cfg(test)]
mod tests {
    use bandolargo_network::PublicKey;

    use super::super::tests::app;
    use super::*;

    #[test]
    fn alerts_come_go_and_stay_closed() {
        let mut app = app("Ana");
        assert!(app.toasts().is_empty());
        app.not_saved = true;
        app.update = Status::Found("9.9.9".into());
        app.notice = Some("acabou".into());
        assert_eq!(app.toasts().len(), 3);
        let _ = app.handle(Message::DismissNotice);
        let _ = app.handle(Message::Dismiss(Told::Update("9.9.9".into())));
        assert_eq!(app.toasts().len(), 1);
        // A versão seguinte é outra notícia.
        app.update = Status::Ready("9.9.10".into());
        assert_eq!(app.toasts().len(), 2);
    }

    #[test]
    fn a_call_from_a_friend_waits_a_minute() {
        let mut app = app("Ana");
        let invite = Invite { server: Some("x".into()), ..Invite::new(Vec::new()).unwrap() };
        let key = PublicKey([1; 32]);
        let called = |at| Called {
            key,
            name: "Leo".into(),
            room: "Toca".into(),
            invite: invite.clone(),
            at,
        };
        app.called = vec![called(Instant::now())];
        app.follow_calls();
        let toasts = app.toasts();
        assert!(toasts[0].text.contains("Leo") && toasts[0].text.contains("Toca"));
        drop(toasts);
        let _ = app.handle(Message::AnswerCall(key, false));
        assert!(app.toasts().is_empty() && matches!(app.stage, Stage::Home));
        let old = Instant::now().checked_sub(RINGS + Duration::from_secs(1));
        app.called = old.into_iter().map(called).collect();
        app.follow_calls();
        assert!(app.called.is_empty());
        // Quem tem uma versão antiga não responde.
        app.calling =
            Instant::now().checked_sub(ANSWERS * 2).map(|at| (key, at)).into_iter().collect();
        app.follow_calls();
        assert!(app.calling.is_empty() && app.news.is_some());
    }
}
