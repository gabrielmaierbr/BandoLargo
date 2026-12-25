//! O que o programa avisa: o que aconteceu, o que falta e quem está chamando.

use std::time::Instant;

use nekoyobu_network::{Phase, code};
use nekoyobu_storage::Settings;
use nekoyobu_window::Firewall;

use super::{App, HubMessage, Message, MoreMessage, Stage, Strange};
use crate::people::is_namesake;
use crate::ui::friends::FriendsMessage;
use crate::ui::icons::Icon;
use crate::ui::theme::{Kind, Pick};
use crate::ui::toast::Toast;
use crate::ui::widgets::shorten;
use crate::update::Status;

/// Sobre o que é um aviso. Cada assunto tem a sua cor e o seu desenho, para se reconhecer sem ler.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Topic {
    /// Pedido de amizade, amizade aceita, amigo que chegou.
    Friend,
    /// Quem quer entrar na sala, e quem manda nela.
    Room,
    /// O que acontece em um servidor: pedido para entrar, denúncia, canal.
    Server,
    /// Chamadas, perdidas e feitas, e o que se faz nelas.
    Call,
    /// Alguém escreveu.
    Message,
    Reminder,
    /// Uma versão nova.
    Update,
    /// Salvo, copiado, enviado.
    Done,
    /// Não deu, ou pede atenção.
    Trouble,
    /// O programa ou um aparelho falhou.
    Fault,
}

/// Desde quando um aviso está à vista, e sobre o que é.
#[derive(Debug, Clone, Copy)]
pub struct Since {
    pub at: Instant,
    pub topic: Topic,
}

impl Topic {
    /// Conforme deu certo ou não.
    pub const fn done(is_done: bool) -> Self {
        if is_done { Self::Done } else { Self::Trouble }
    }

    /// Um aviso que some sozinho.
    pub fn tell(self, words: impl Into<String>) -> Option<(String, Since)> {
        Some((words.into(), Since { at: Instant::now(), topic: self }))
    }

    pub const fn color(self) -> Pick {
        match self {
            Self::Friend => |c| c.accent,
            Self::Room => |c| c.info,
            Self::Server => |c| c.hushed,
            Self::Call => |c| c.success,
            Self::Message => |c| c.avatars[1].1,
            Self::Reminder => |c| c.avatars[2].1,
            Self::Update => |c| c.fresh,
            Self::Done => |c| c.secondary,
            Self::Trouble => |c| c.warning,
            Self::Fault => |c| c.danger,
        }
    }

    const fn icon(self) -> Icon {
        match self {
            Self::Friend => Icon::Friend,
            Self::Room => Icon::Enter,
            Self::Server => Icon::People,
            Self::Call => Icon::Headphones,
            Self::Message => Icon::Chat,
            Self::Reminder => Icon::Clock,
            Self::Update => Icon::Refresh,
            Self::Done => Icon::Check,
            Self::Trouble | Self::Fault => Icon::Warning,
        }
    }

    pub fn toast<'a>(self, words: impl Into<String>) -> Toast<'a> {
        Toast::new(self.color(), words).icon(self.icon())
    }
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
        // Um por vez. Os outros também estão na lista de amigos.
        if let Some((_, friend)) = self.circle.fresh.iter().find_map(|code| self.request(code)) {
            let (code, name) = (friend.code.clone(), shorten(&friend.name, 26));
            let send = Message::Friends;
            all.push(
                Topic::Friend
                    .toast((t.friends.asked_you)(&name))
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
            let toast =
                if is_doubtful { Topic::Trouble.toast(words) } else { Topic::Room.toast(words) };
            all.push(
                toast
                    .icon(Icon::Enter)
                    .action(t.room.refuse, Kind::Secondary, answer(false))
                    .action(t.room.accept, Kind::Primary, answer(true)),
            );
        }
        if let Some(Strange { name, key, .. }) = &self.strange {
            let words = (t.room.strange_host)(name, &code(*key));
            all.push(
                Topic::Trouble
                    .toast(words)
                    .icon(Icon::Shield)
                    .action(t.room.stay_out, Kind::Secondary, Message::Stranger(false))
                    .action(t.room.enter_anyway, Kind::Primary, Message::Stranger(true)),
            );
        }
        if crate::crash::has_news() {
            all.push(
                Topic::Fault
                    .toast(t.crash.minor)
                    .action(t.crash.see, Kind::Secondary, Message::Fault(true))
                    .close(Message::Fault(false)),
            );
        }
        if self.clip.is_some() {
            all.push(
                Topic::Done
                    .toast(t.share.clip_saved)
                    .icon(Icon::Moment)
                    .action(t.files.show, Kind::Secondary, Message::ShowClip(true))
                    .close(Message::ShowClip(false)),
            );
        }
        if let Some((at, reminder)) = self.due() {
            let more = |message| Message::Hub(HubMessage::More(message));
            let words = format!("{}: {}", shorten(&reminder.name, 24), shorten(&reminder.text, 90));
            all.push(
                Topic::Reminder
                    .toast((t.chat.reminded)(&words))
                    .press(more(MoreMessage::Remember(at)))
                    .close(more(MoreMessage::Forget(at))),
            );
        }
        if let Some(notice) = &self.notice {
            all.push(Topic::Trouble.toast(notice).close(Message::DismissNotice));
        }
        if let Some((news, since)) = &self.news {
            all.push(since.topic.toast(news).close(Message::DismissNotice));
        }
        let other = self.other_account.as_ref();
        if let Some(name) = other.filter(|_| matches!(self.stage, Stage::Home)) {
            let words = (t.settings.other_account)(&shorten(name, 24));
            all.push(
                Topic::Done
                    .toast(words)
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
            all.push((None, Topic::Trouble.toast(words).busy()));
        }
        if !call.engine().has_microphone() {
            let mut toast = Topic::Fault.toast(words(t.missing_title, t.missing_text));
            toast.actions.push(other());
            all.push((Some(Told::Microphone), toast));
        }
        if !call.engine().has_output() {
            let mut toast = Topic::Fault.toast(words(t.silent_title, t.silent_text));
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
                    all.push((Some(Told::Firewall), Topic::Trouble.toast(s.firewall_ask)));
                }
                Firewall::Blocked => {
                    let toast = Topic::Trouble.toast(s.firewall_blocked);
                    let toast =
                        toast.action(s.firewall_open, Kind::Secondary, Message::AllowFirewall);
                    all.push((Some(Told::Firewall), toast));
                }
            }
        }
        if self.not_saved {
            let toast = Topic::Trouble.toast(t.settings.not_saved);
            all.push((Some(Told::NotSaved), toast));
        }
        if matches!(self.stage, Stage::Home) && self.tab.is_none() {
            all.extend(self.update_alert().map(|(told, toast)| (Some(told), toast)));
        }
        all
    }

    fn update_alert(&self) -> Option<(Told, Toast<'_>)> {
        let u = &self.t().update;
        let (version, words, label, message) = match &self.update {
            Status::Found(version) => (version, (u.found)(version), u.get, Message::DownloadUpdate),
            Status::Ready(version) => {
                (version, (u.ready)(version), u.install, Message::InstallUpdate)
            }
            _ => return None,
        };
        let toast = Topic::Update.toast(words);
        Some((Told::Update(version.clone()), toast.action(label, Kind::Primary, message)))
    }

    /// Na escolha do perfil só cabe a versão nova. Ninguém precisa entrar para instalá-la.
    pub(super) fn gate_toasts(&self) -> Vec<Toast<'_>> {
        let update = self.update_alert().filter(|(told, _)| !self.told.contains(told));
        update.into_iter().map(|(told, toast)| toast.close(Message::Dismiss(told))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::app;
    use super::*;
    use crate::app::Gate;

    /// Na escolha do perfil, a versão nova aparece e se instala. O resto espera alguém entrar.
    #[test]
    fn nobody_needs_to_enter_to_update() {
        let mut app = app("Ana");
        app.gate = Some(Gate::default());
        app.not_saved = true;
        let _ = app.handle(Message::Updated(Status::Ready("9.9.9".into())));
        assert_eq!(app.update, Status::Ready("9.9.9".into()));
        let is_shown = iced_test::simulator(app.view()).find(app.t().update.install).is_ok();
        assert!(is_shown, "o botão está à vista");
        assert_eq!(app.gate_toasts().len(), 1);
        assert!(App::passes_gate(&Message::InstallUpdate));
        let _ = app.handle(Message::Dismiss(Told::Update("9.9.9".into())));
        assert!(app.gate_toasts().is_empty());
        let _ = app.handle(Message::Dismiss(Told::NotSaved));
        assert!(!app.told.contains(&Told::NotSaved), "o que é de um perfil não passa");
    }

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
}
