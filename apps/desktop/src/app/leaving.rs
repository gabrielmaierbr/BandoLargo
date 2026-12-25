//! O que acabou de fechar, por um instante a mais na tela: some com a mesma calma com que apareceu.
//! Já não vale nada, e quem cuida do movimento é [`motion::passing`].

use bandolargo_network::FileId;
use iced::widget::image::Handle;
use iced::{Element, Task};

use super::picker::Picker;
use super::rings::Called;
use super::{App, Message, Stage};
use crate::friends::Other;
use crate::ui::call::Side;
use crate::ui::menu::Menu;
use crate::ui::motion::{LEAVE, is_on};
use crate::ui::toast::Echo;
use crate::ui::{dialog, motion};

/// O que está por cima da tela, ou ao lado.
#[derive(Default)]
pub struct Leaving {
    pub menu: Option<Menu>,
    pub picker: Option<Picker>,
    pub end: Option<()>,
    pub audio: Option<()>,
    pub share: Option<()>,
    pub side: Option<Side>,
    /// A lista de amigos por cima da conversa de um servidor.
    pub friends: Option<()>,
    /// A imagem ampliada, e a conversa dela. `None` é a da sala.
    pub enlarged: Option<(Option<Other>, FileId)>,
    pub called: Option<Called>,
    /// Quem escreveu, e o que.
    pub preview: Option<(String, String)>,
    pub toasts: Vec<Echo>,
    pub frost: Option<Handle>,
    number: u32,
}

impl App {
    /// O que há agora, antes de algo mudar.
    pub(super) fn shown_above(&self) -> Leaving {
        if !is_on() || self.gate.is_some() {
            return Leaving::default();
        }
        let is_large = matches!(self.stage, Stage::Call(_)) && self.is_call_large();
        let mine = self.talk.chat.enlarged.map(|id| (None, id));
        let mut others = self.visible_others();
        let theirs = others.find_map(|it| Some((Some(it), self.talk_of(it)?.chat.enlarged?)));
        let preview = self.talk.chat.preview().filter(|_| is_large);
        Leaving {
            menu: self.menu,
            picker: self.picker.clone(),
            end: self.leave_menu.then_some(()),
            audio: self.audio_menu.then_some(()),
            share: self.share_menu.then_some(()),
            side: self.side.filter(|_| is_large),
            friends: self.hubs.friends.then_some(()),
            enlarged: mine.or(theirs),
            called: self.rings.called.first().cloned(),
            preview: preview.map(|(who, text)| (who.to_owned(), text.to_owned())),
            toasts: self.toasts().iter().map(Echo::of).collect(),
            frost: self.frost.clone().filter(|_| self.has_dialog()),
            number: 0,
        }
    }

    /// Compara com o que havia: o que fechou ainda fica um instante.
    pub(super) fn follow_leaving(&mut self, before: Leaving) -> Task<Message> {
        if !is_on() || self.gate.is_some() {
            return Task::none();
        }
        /// O que havia e não há mais. O que voltou não está mais de saída.
        fn part<T>(kept: &mut Option<T>, before: Option<T>, now: bool) -> bool {
            let has_left = before.is_some() && !now;
            if now {
                *kept = None;
            } else if has_left {
                *kept = before;
            }
            has_left
        }
        let now = self.shown_above();
        let left = &mut self.leaving;
        let mut any = part(&mut left.menu, before.menu, now.menu.is_some());
        any |= part(&mut left.picker, before.picker, now.picker.is_some());
        any |= part(&mut left.end, before.end, now.end.is_some());
        any |= part(&mut left.audio, before.audio, now.audio.is_some());
        any |= part(&mut left.share, before.share, now.share.is_some());
        any |= part(&mut left.side, before.side, now.side.is_some());
        any |= part(&mut left.friends, before.friends, now.friends.is_some());
        any |= part(&mut left.enlarged, before.enlarged, now.enlarged.is_some());
        any |= part(&mut left.called, before.called, now.called.is_some());
        any |= part(&mut left.preview, before.preview, now.preview.is_some());
        // O quadro que se fechou sozinho já levou o desfoque com ele.
        let frost = before.frost.filter(|_| !dialog::has_faded());
        any |= part(&mut left.frost, frost, now.frost.is_some());
        // Um aviso que só trocou de texto continua no lugar.
        if now.toasts.len() < before.toasts.len() {
            left.toasts = before.toasts;
            left.toasts.retain(|old| now.toasts.iter().all(|new| new.text != old.text));
            any = true;
        }
        if !any {
            return Task::none();
        }
        left.number = left.number.wrapping_add(1);
        let number = left.number;
        let rest = LEAVE + std::time::Duration::from_millis(30);
        // Só dentro da tarefa: fora dela não há quem conte o tempo.
        Task::perform(async move { tokio::time::sleep(rest).await }, move |()| {
            Message::Left(number)
        })
    }

    /// Terminou de sair, se nada mais saiu depois.
    pub(super) fn has_left(&mut self, number: u32) {
        if self.leaving.number == number {
            self.leaving = Leaving { number, ..Leaving::default() };
        }
    }

    /// Há algo sumindo por cima da tela, e uma foto dela o mostraria.
    pub(super) const fn is_clearing(&self) -> bool {
        let it = &self.leaving;
        let small = it.menu.is_some() || it.end.is_some() || it.audio.is_some();
        small || it.picker.is_some() || it.share.is_some() || it.enlarged.is_some()
    }

    /// O menu aberto, ou o que está saindo.
    pub(super) fn menu_now(&self) -> Option<(Menu, bool)> {
        self.menu.map(|menu| (menu, false)).or_else(|| Some((self.leaving.menu?, true)))
    }
}

/// O que está aberto e, sem isso, o que está de saída, já no lugar dele.
pub fn passing<'a>(
    open: Option<Element<'a, Message>>,
    leaving: impl FnOnce() -> Option<Element<'a, Message>>,
) -> Element<'a, Message> {
    let open = open.map(|open| motion::passing(false, open));
    slot(open.or_else(|| Some(motion::passing(true, leaving()?))))
}

/// O lugar de algo que nem sempre está na tela. Vazio, ele continua lá: sem isto, o que vem depois
/// mudaria de lugar na árvore, e recomeçaria.
pub fn slot<'a>(content: Option<Element<'a, Message>>) -> Element<'a, Message> {
    content.unwrap_or_else(|| iced::widget::space().into())
}

#[cfg(test)]
mod tests {
    use super::super::tests::app;
    use super::super::{HubDialog, HubMessage};
    use super::*;
    use crate::ui::menu::{Target, Wish};

    /// Um quadro aberto por um menu continua no mesmo lugar quando o menu termina de sumir. Se
    /// mudasse, ele abriria de novo, na frente da pessoa.
    #[test]
    #[ignore = "liga a animação no programa inteiro: rodar sozinho"]
    fn a_dialog_opens_once_even_after_a_menu() {
        motion::enable(true);
        let mut app = app("Ana");
        let me = app.identity.as_ref().unwrap().key();
        app.settings.rooms.push(bandolargo_storage::SavedRoom {
            name: "Toca".into(),
            owner: Some(me.to_string()),
            ..Default::default()
        });
        let menu = || Message::Menu(Some(Menu { target: Target::Me, at: None }));
        let profile = || Message::Profile(crate::app::profile::ProfileMessage::Open(me));
        let asks = [Message::AskForget(Some(0)), Message::AskRename(Some(0)), profile()];
        for ask in asks {
            let _ = app.handle(menu());
            let _ = app.handle(Message::Menu(None));
            let _ = app.handle(ask.clone());
            assert!(app.leaving.menu.is_some() && app.is_clearing(), "{ask:?}");
            let place = dialog::place_in(&app.view());
            assert!(place.is_some(), "{ask:?}");
            let _ = app.handle(Message::Left(app.leaving.number));
            assert!(app.leaving.menu.is_none());
            assert_eq!(dialog::place_in(&app.view()), place, "{ask:?}");
            let _ = app.handle(Message::Go(false));
            let _ = app.handle(Message::Left(app.leaving.number));
        }
        motion::enable(false);
    }

    /// O que fecha fica só pelo tempo de sumir, e a tela se desenha com ele sem tropeçar.
    #[test]
    #[ignore = "liga a animação no programa inteiro: rodar sozinho"]
    fn what_closed_stays_only_for_a_moment() {
        motion::enable(true);
        let mut app = app("Ana");
        let menu = |target| Message::Menu(Some(Menu { target, at: None }));
        let say = |app: &mut App, message| drop(app.handle(message));
        let draw = |app: &App| {
            let mut screen = iced_test::Simulator::with_size(
                iced::Settings::default(),
                iced::Size::new(1280.0, 800.0),
                app.view(),
            );
            let now = iced::window::Event::RedrawRequested(std::time::Instant::now());
            let _ = screen.simulate([iced::Event::Window(now)]);
            let theme = crate::ui::theme::new(crate::ui::theme::Tone::Dark);
            assert!(screen.snapshot(&theme).is_ok());
        };
        say(&mut app, menu(Target::Me));
        draw(&app);
        assert!(app.leaving.menu.is_none());
        // Do menu para os emojis: um sai enquanto o outro chega.
        say(&mut app, menu(Target::Emoji(Wish::Room)));
        assert!(app.leaving.menu.is_some() && app.picker.is_some());
        draw(&app);
        app.news = Some(("Pronto".into(), std::time::Instant::now()));
        say(&mut app, Message::Go(false));
        assert!(app.picker.is_none() && app.leaving.picker.is_some());
        say(&mut app, Message::DismissNotice);
        assert_eq!(app.leaving.toasts.len(), 1);
        draw(&app);
        // Um quadro fechado por um botão leva o desfoque embora aos poucos.
        say(&mut app, Message::Hub(HubMessage::Open(Some(HubDialog::Enter))));
        app.frost = Some(Handle::from_rgba(2, 2, vec![90; 16]));
        say(&mut app, Message::Hub(HubMessage::Open(None)));
        assert!(app.leaving.frost.is_some());
        draw(&app);
        // Só o último prazo limpa tudo.
        let number = app.leaving.number;
        say(&mut app, Message::Left(number - 1));
        assert!(app.leaving.frost.is_some());
        say(&mut app, Message::Left(number));
        assert!(app.leaving.frost.is_none() && app.leaving.menu.is_none());
        assert!(app.leaving.picker.is_none() && app.leaving.toasts.is_empty());
        draw(&app);
        motion::enable(false);
    }
}
