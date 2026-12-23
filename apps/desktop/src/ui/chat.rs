//! Painel do chat, ao lado do palco.

use bandolargo_i18n::Texts;
use bandolargo_links::find;
use bandolargo_network::Snapshot;
use iced::widget::{
    column, container, image, mouse_area, rich_text, row, scrollable, space, span, text,
};
use iced::{Center, ContentFit, Element, Fill, Padding, mouse};

use super::button::{button, mark};
use super::call::hinted;
use super::cover::cover;
use super::files::Files;
use super::hint::{self, hint};
use super::icons::Icon;
use super::theme::{self, Kind};
use super::widgets::{caption, input, quiet, select, title};
use super::{files, fonts, widgets};
use crate::app::Message;
use crate::chat::{Author, Chat, ChatMessage, Line, Recipient};
use crate::film::Showing;
use crate::preview::LinkCard;

/// Para o cursor já estar no campo quando o painel abre.
pub const FIELD: &str = "mensagem";

#[derive(Clone, Copy)]
pub struct ChatView<'a> {
    pub t: &'a Texts,
    pub chat: &'a Chat,
    pub snapshot: &'a Snapshot,
    pub showing: Option<&'a Showing>,
}

fn send(message: ChatMessage) -> Message {
    Message::Chat(message)
}

impl<'a> ChatView<'a> {
    pub fn view(self) -> Element<'a, Message> {
        let t = &self.t.chat;
        let head = title(t.title);
        let edge = container(space()).width(Fill).height(1).style(theme::plain(|c| c.edge));
        column![container(head).padding(16), self.lines(), edge, self.compose()].into()
    }

    const fn files(self) -> Files<'a> {
        let Self { t, chat, snapshot, showing } = self;
        Files { t, chat, snapshot, showing }
    }

    fn lines(self) -> Element<'a, Message> {
        if self.chat.lines.is_empty() {
            let words = quiet(self.t.chat.empty).center();
            return container(words).padding(24).center(Fill).into();
        }
        let lines = self.chat.lines.iter().enumerate();
        let lines = column(lines.map(|(index, line)| self.line(index, line))).spacing(8);
        // Presa embaixo: a mensagem nova aparece, a não ser que a pessoa esteja lendo acima.
        scrollable(container(lines).padding(Padding::from([0, 16]).bottom(12)))
            .anchor_bottom()
            .style(theme::scroll)
            .width(Fill)
            .height(Fill)
            .into()
    }

    fn line(self, index: usize, line: &'a Line) -> Element<'a, Message> {
        let t = &self.t.chat;
        let name = widgets::shorten(&line.name, 16);
        let who = match (line.author, line.private) {
            (Author::Me(_), false) => t.you.to_owned(),
            (Author::Me(_), true) => (t.private_to)(&name),
            (Author::Peer(_), false) => name,
            (Author::Peer(_), true) => (t.private_from)(&name),
        };
        let who = text(who).size(12).font(fonts::BOLD).wrapping(text::Wrapping::None);
        let who = if line.private { who.style(theme::tinted(|c| c.info)) } else { who };
        let when = if self.chat.is_copied(line) {
            self.t.room.copied.to_owned()
        } else {
            line.time.map(|(hour, minute)| format!("{hour:02}:{minute:02}")).unwrap_or_default()
        };
        let head = row![who, space::horizontal(), caption(when)].align_y(Center);
        let missing = self.chat.missing(line, self.snapshot);
        let late = (!missing.is_empty()).then(|| {
            caption((t.not_delivered)(&missing.join(", "))).style(theme::tinted(|c| c.warning))
        });
        let words: Element<'_, Message> = match &line.file {
            Some(file) => self.files().card(file),
            None => self.words(index, line),
        };
        let gap = if line.file.is_some() { 8 } else { 3 };
        let bubble = container(column![head, words].push(late).spacing(gap))
            .padding([8, 10])
            .width(Fill)
            .style(move |theme| {
                if line.private { theme::alert(|c| c.info)(theme) } else { theme::panel(theme) }
            });
        if line.file.is_some() {
            return bubble.into();
        }
        mouse_area(bubble)
            .on_press(send(ChatMessage::Copy(index)))
            .interaction(mouse::Interaction::Pointer)
            .into()
    }

    /// O texto, com os links sublinhados, e a prévia do primeiro.
    fn words(self, index: usize, line: &'a Line) -> Element<'a, Message> {
        let links = find(&line.text);
        if links.is_empty() {
            return text(&line.text).size(13).wrapping(text::Wrapping::WordOrGlyph).into();
        }
        let mut spans = Vec::new();
        let mut from = 0;
        for range in links {
            spans.push(span(&line.text[from..range.start]));
            let link = &line.text[range.clone()];
            spans.push(span(link).underline(true).link(link.to_owned()));
            from = range.end;
        }
        spans.push(span(&line.text[from..]));
        let press = move |link| send(ChatMessage::Link(index, link));
        let words = rich_text(spans).size(13).wrapping(text::Wrapping::WordOrGlyph);
        let words = hint(words.on_link_click(press), self.t.chat.link_hint, hint::Side::Above);
        let preview = line.preview.as_ref().map(|card| self.preview(index, card));
        column![words].push(preview).spacing(8).into()
    }

    fn preview(self, index: usize, card: &'a LinkCard) -> Element<'a, Message> {
        let press = send(ChatMessage::Link(index, card.link.clone()));
        let picture = card.picture.as_ref().map(|(handle, (width, height))| {
            #[allow(clippy::cast_precision_loss)]
            let tall = files::WIDTH * *height as f32 / (*width).max(1) as f32;
            image::Image::new(handle.clone())
                .width(Fill)
                .height(tall.clamp(60.0, files::TALLEST))
                .content_fit(ContentFit::Cover)
                .border_radius(iced::border::top(theme::SMALL_RADIUS))
        });
        let title = text(widgets::shorten(&card.title, 90)).size(13).font(fonts::SEMIBOLD);
        let words = column![caption(&card.site), title].spacing(2);
        let card_view = container(column![].push(picture).push(container(words).padding([8, 10])))
            .width(Fill)
            .padding(theme::EDGE)
            .style(theme::inset);
        let open = send(ChatMessage::OpenLink(card.link.clone()));
        let view = cover(card_view, press).corner(Icon::Outside, open);
        // Embaixo, para não cobrir a mensagem.
        hint(view, self.t.chat.link_hint, hint::Side::Below)
    }

    /// O que vai junto quando a pessoa enviar.
    fn attachments(self) -> Element<'a, Message> {
        let rows = self.chat.files.iter().enumerate().map(|(index, file)| {
            let name = text(widgets::shorten(&file.name, 24)).size(12).font(fonts::SEMIBOLD);
            let remove = button(iced::widget::center(mark(Icon::Close, 10.0)))
                .kind(Kind::Quiet)
                .padding(0)
                .width(24)
                .height(24)
                .on_press(send(ChatMessage::Detach(index)));
            row![name, space::horizontal(), caption(files::size(file.size, self.t)), remove]
                .spacing(8)
                .align_y(Center)
                .into()
        });
        let list = container(column(rows).spacing(4)).padding([6, 10]).style(theme::inset);
        // Muitos anexos rolam, em vez de tomar a conversa.
        container(scrollable(list.width(Fill)).style(theme::scroll)).max_height(120).into()
    }

    fn compose(self) -> Element<'a, Message> {
        let t = &self.t.chat;
        let everyone = Recipient { id: None, name: t.everyone.to_owned() };
        let people = self.snapshot.people.iter();
        let people =
            people.map(|person| Recipient { id: Some(person.id), name: person.name.clone() });
        let options: Vec<_> = std::iter::once(everyone.clone()).chain(people).collect();
        let chosen = self.chat.to.clone().unwrap_or(everyone);
        let to = select(options, Some(chosen), |recipient| send(ChatMessage::To(recipient)));

        let ready = self.chat.ready(self.snapshot).map(|_| send(ChatMessage::Send));
        let field = input(t.hint, &self.chat.draft, |draft| send(ChatMessage::Draft(draft)))
            .id(FIELD)
            .on_submit_maybe(ready.clone());
        let go = button(iced::widget::center(mark(Icon::Send, 16.0)))
            .kind(Kind::Primary)
            .padding(0)
            .width(theme::CONTROL)
            .height(theme::CONTROL)
            .on_press_maybe(ready);
        let clip = button(iced::widget::center(mark(Icon::Clip, 17.0)))
            .kind(Kind::Secondary)
            .padding(0)
            .width(theme::CONTROL)
            .height(theme::CONTROL)
            .on_press(send(ChatMessage::Attach));
        let clip = hinted(clip, self.t.files.attach);
        let warning = match self.chat.lost_recipient(self.snapshot) {
            Some(name) => Some((t.recipient_left)(name)),
            None if self.snapshot.people.is_empty() => Some(t.alone.to_owned()),
            None => None,
        };
        let warning = warning.map(|words| caption(words).style(theme::tinted(|c| c.warning)));
        column![]
            .push((!self.chat.files.is_empty()).then(|| self.attachments()))
            .push(
                column![
                    row![caption(t.to), to].spacing(8).align_y(Center),
                    row![clip, field, go].spacing(8).align_y(Center),
                ]
                .spacing(8),
            )
            .push(warning)
            .spacing(8)
            .padding(12)
            .into()
    }
}
