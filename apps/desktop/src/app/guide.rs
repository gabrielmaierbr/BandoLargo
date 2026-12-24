//! Os primeiros passos: um nome, e por onde começar. Sem nome não se entra em lugar nenhum.

use bandolargo_i18n::Texts;
use bandolargo_network::clean_name;
use iced::widget::image::Handle;
use iced::widget::{Id, column, container, operation, row, text};
use iced::{Center, Element, Fill, Task};

use super::{App, HubDialog, HubMessage, Message};
use crate::ui::button::{button, mark};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, Kind};
use crate::ui::widgets::{action, caption, card, footer, input, title};
use crate::ui::{dialog, fonts};

const NAME: &str = "guia-nome";
const WIDTH: f32 = 460.0;
const CHOICE: f32 = 58.0;

#[derive(Debug, Default)]
pub struct Guide {
    /// Já escolheu o nome, e agora vê por onde começar.
    is_named: bool,
    name: String,
    /// O que a pessoa queria fazer quando faltou o nome.
    then: Option<Box<Message>>,
}

#[derive(Debug, Clone)]
pub enum GuideMessage {
    Name(String),
    /// Fica com o nome escrito.
    Next,
    /// Fecha o guia e faz o que foi escolhido.
    Start(Box<Message>),
    Later,
}

impl App {
    fn has_name(&self) -> bool {
        !clean_name(&self.settings.interface.nickname).is_empty()
    }

    /// Só para quem ainda não tem nome.
    pub(super) fn begin_guide(&mut self) {
        if !self.has_name() {
            self.guide = Some(Guide::default());
        }
    }

    /// Entrar, criar ou reabrir qualquer coisa pede um nome antes.
    pub(super) fn needs_name(&self, message: &Message) -> bool {
        let is_entrance = matches!(
            message,
            Message::PrepareRoom
                | Message::PrepareJoin
                | Message::Reopen(_)
                | Message::Hub(
                    HubMessage::Open(Some(HubDialog::Enter | HubDialog::Create))
                        | HubMessage::Enter
                        | HubMessage::Create
                        | HubMessage::JoinVoice(..)
                )
        );
        is_entrance && !self.has_name()
    }

    pub(super) fn ask_name(&mut self, then: Message) -> Task<Message> {
        self.menu = None;
        self.guide = Some(Guide { then: Some(Box::new(then)), ..Guide::default() });
        self.focus_name()
    }

    /// Pronto para digitar, assim que o quadro aparece.
    pub(super) fn focus_name(&self) -> Task<Message> {
        let is_asking = self.guide.as_ref().is_some_and(|guide| !guide.is_named);
        if is_asking { operation::focus(Id::new(NAME)) } else { Task::none() }
    }

    pub(super) fn guide(&mut self, message: GuideMessage) -> Task<Message> {
        match message {
            GuideMessage::Name(name) => {
                if let Some(guide) = &mut self.guide {
                    guide.name = name;
                }
            }
            GuideMessage::Next => {
                let Some(guide) = &mut self.guide else { return Task::none() };
                let name = clean_name(&guide.name);
                if name.is_empty() {
                    return Task::none();
                }
                guide.is_named = true;
                let then = guide.then.take();
                self.settings.interface.nickname = name;
                self.persist();
                self.follow_hubs();
                if let Some(then) = then {
                    self.guide = None;
                    return self.update(*then);
                }
            }
            GuideMessage::Start(message) => {
                self.guide = None;
                return self.update(*message);
            }
            GuideMessage::Later => self.guide = None,
        }
        Task::none()
    }
}

const fn send(message: GuideMessage) -> Message {
    Message::Guide(message)
}

impl Guide {
    /// Já no segundo passo.
    #[cfg(test)]
    pub fn named() -> Self {
        Self { is_named: true, ..Self::default() }
    }

    pub fn view<'a>(
        &'a self,
        t: &'a Texts,
        dark: bool,
        frost: Option<&Handle>,
    ) -> Element<'a, Message> {
        let content = if self.is_named { Self::places(t) } else { self.naming(t, dark) };
        dialog::over(frost, card(content).max_width(WIDTH), None)
    }

    fn naming<'a>(&'a self, t: &'a Texts, dark: bool) -> Element<'a, Message> {
        let g = &t.guide;
        // No meio de outra coisa, é só a pergunta.
        let is_first = self.then.is_none();
        let head = is_first.then(|| {
            let words = text(t.home.welcome).size(18).font(fonts::BOLD).width(Fill);
            row![icons::symbol(dark, 48.0), words, caption((g.step)("1"))]
                .spacing(14)
                .align_y(Center)
        });
        let ready = (!clean_name(&self.name).is_empty()).then_some(send(GuideMessage::Next));
        let name = input(t.home.nickname_hint, &self.name, |name| send(GuideMessage::Name(name)))
            .id(Id::new(NAME))
            .on_submit_maybe(ready.clone());
        let buttons = footer(
            action(g.later, Kind::Secondary, theme::MEDIUM).on_press(send(GuideMessage::Later)),
            action(g.next, Kind::Primary, theme::LARGE).on_press_maybe(ready),
        );
        let field = column![title(g.name_title), name].spacing(10);
        column![].push(head).push(field).push(buttons).spacing(20).into()
    }

    fn places<'a>(t: &'a Texts) -> Element<'a, Message> {
        let g = &t.guide;
        let open = |page| Message::Hub(HubMessage::Open(Some(page)));
        let choices = [
            (Icon::Enter, g.join, g.join_text, open(HubDialog::Enter)),
            (Icon::People, g.create, g.create_text, open(HubDialog::Create)),
            (Icon::Headphones, g.room, g.room_text, Message::PrepareRoom),
        ];
        let choices = choices.map(|(icon, name, about, message)| {
            let words = column![text(name).size(15).font(fonts::BOLD), caption(about)].spacing(2);
            let face = row![mark(icon, 22.0), words.width(Fill), mark(Icon::Forward, 14.0)];
            let face = container(face.spacing(14).align_y(Center)).center_y(Fill);
            button(face)
                .kind(Kind::Secondary)
                .padding([0, 16])
                .width(Fill)
                .height(CHOICE)
                .on_press(send(GuideMessage::Start(Box::new(message))))
                .into()
        });
        let head = row![title(g.where_title).width(Fill), caption((g.step)("2"))].align_y(Center);
        let later =
            action(g.later, Kind::Secondary, theme::MEDIUM).on_press(send(GuideMessage::Later));
        column![head, column(choices).spacing(8), later].spacing(16).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tests::app;
    use crate::app::{SafetyMessage, Stage};

    fn say(app: &mut App, message: Message) {
        drop(app.handle(message));
    }

    #[test]
    fn the_first_steps_go_from_the_terms_to_a_place() {
        let mut app = app("");
        app.settings.interface.terms = 0;
        say(&mut app, Message::Safety(SafetyMessage::AcceptTerms));
        assert!(app.guide.is_some() && app.has_dialog());
        // Só espaços não são um nome.
        say(&mut app, send(GuideMessage::Name("   ".into())));
        say(&mut app, send(GuideMessage::Next));
        assert!(app.guide.as_ref().is_some_and(|guide| !guide.is_named));
        say(&mut app, send(GuideMessage::Name("  Ana  Lua ".into())));
        say(&mut app, send(GuideMessage::Next));
        assert_eq!(app.settings.interface.nickname, "Ana Lua");
        assert!(app.guide.as_ref().is_some_and(|guide| guide.is_named));
        let create = Message::Hub(HubMessage::Open(Some(HubDialog::Create)));
        say(&mut app, send(GuideMessage::Start(Box::new(create))));
        assert!(app.guide.is_none() && app.hubs.dialog == Some(HubDialog::Create));
        // Quem já tem nome não vê o guia.
        app.begin_guide();
        assert!(app.guide.is_none());
    }

    #[test]
    fn nothing_opens_without_a_name() {
        let hub = |message| Message::Hub(message);
        let ways = [
            Message::PrepareRoom,
            Message::PrepareJoin,
            Message::Reopen(0),
            hub(HubMessage::Open(Some(HubDialog::Enter))),
            hub(HubMessage::Open(Some(HubDialog::Create))),
            hub(HubMessage::Enter),
            hub(HubMessage::Create),
            hub(HubMessage::JoinVoice(0, 1)),
        ];
        for way in ways {
            let mut app = app(" ");
            app.hubs.name = "Toca".into();
            app.hubs.address = "127.0.0.1:9".into();
            // Também por dentro de um menu.
            say(&mut app, Message::Chosen(Box::new(way.clone())));
            assert!(app.guide.is_some() && app.hubs.dialog.is_none(), "{way:?}");
            assert!(app.settings.servers.is_empty() && matches!(app.stage, Stage::Home));
            say(&mut app, send(GuideMessage::Later));
            assert!(app.guide.is_none() && !app.has_name());
        }
        // Com o nome dado, segue para o que a pessoa queria.
        let mut app = app("");
        say(&mut app, hub(HubMessage::Open(Some(HubDialog::Enter))));
        say(&mut app, send(GuideMessage::Name("Leo".into())));
        say(&mut app, send(GuideMessage::Next));
        assert!(app.guide.is_none() && app.hubs.dialog == Some(HubDialog::Enter));
    }
}
