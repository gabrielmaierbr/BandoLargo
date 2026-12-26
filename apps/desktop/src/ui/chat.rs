//! Painel do chat, ao lado do palco.

use iced::widget::image::Handle;
use iced::widget::text::Span;
use iced::widget::{
    column, container, image, mouse_area, responsive, rich_text, row, scrollable, space, span,
    stack, text,
};
use iced::{Center, ContentFit, Element, Fill, Padding, mouse};
use nekoyobu_hub::Member;
use nekoyobu_i18n::Texts;
use nekoyobu_links::find;
use nekoyobu_network::Snapshot;

use super::button::{button, mark};
use super::call::hinted;
use super::cover::cover;
use super::files::Files;
use super::hint::{self, hint};
use super::icons::Icon;
use super::menu::{self, Target, Wish};
use super::theme::{self, Kind};
use super::widgets::{caption, input, quiet, select, title};
use super::{files, fonts, widgets};
use crate::app::Message;
use crate::chat::{Author, Chat, ChatMessage, Line, Recipient};
use crate::film::{Showing, clock};
use crate::marks::{self, Look, Piece};
use crate::mention;
use crate::preview::LinkCard;
use nekoyobu_audio::note::Recorder;

/// Para o cursor já estar no campo quando o painel abre.
pub const FIELD: &str = "mensagem";
/// O começo do “link” de um spoiler tapado. Depois vem qual deles é.
pub const HIDDEN: &str = "\0spoiler ";
/// O da conversa com um amigo, que pode estar à vista ao lado da de um servidor.
pub const TO_FRIEND: &str = "mensagem-amigo";

#[derive(Clone, Copy)]
pub struct ChatView<'a> {
    pub t: &'a Texts,
    pub chat: &'a Chat,
    pub snapshot: &'a Snapshot,
    pub showing: Option<&'a Showing>,
    /// De que conversa é, para os emojis e stickers voltarem a ela.
    pub wish: Wish,
    /// Entre dois amigos, o nome do outro: não há a quem mais escrever.
    pub friend: Option<&'a str>,
    /// Com o outro fora, a mensagem espera por ele. O que dizer sobre isso.
    pub later: Option<fn(&str) -> String>,
    /// O máximo que uma imagem ou prévia ocupa.
    pub width: f32,
    /// Quem pode ser marcado com @. Vazio fora dos servidores.
    pub members: &'a [Member],
    pub dark: bool,
    /// Com espaço, cada um com a foto ao lado do que disse, sem os balões.
    pub pair: Option<Pair<'a>>,
}

/// O nome, a cor das iniciais e a foto de cada um dos dois.
#[derive(Clone, Copy)]
pub struct Pair<'a> {
    pub mine: (&'a str, usize, Option<&'a Handle>),
    pub theirs: (&'a str, usize, Option<&'a Handle>),
}

/// De cada foto ao lado do que se disse.
const FACE: f32 = 34.0;

/// A hora, e o dia quando não foi hoje.
fn when(line: &Line) -> String {
    let Some(it) = line.since.and_then(nekoyobu_window::local_moment) else {
        return line
            .time
            .map_or_else(String::new, |(hour, minute)| format!("{hour:02}:{minute:02}"));
    };
    let today = nekoyobu_window::local_moment(crate::journal::now() / 1000);
    let time = format!("{:02}:{:02}", it.hour, it.minute);
    if today.is_some_and(|now| (now.year, now.month, now.day) == (it.year, it.month, it.day)) {
        return time;
    }
    format!("{:02}/{:02} {time}", it.day, it.month)
}

fn send(message: ChatMessage) -> Message {
    Message::Chat(message)
}

impl<'a> ChatView<'a> {
    pub fn view(self) -> Element<'a, Message> {
        responsive(move |size| {
            let head = title(self.t.chat.title);
            let edge = container(space()).width(Fill).height(1).style(theme::plain(|c| c.edge));
            // Em uma janela baixa, os anexos cedem lugar ao campo de escrever.
            let room = (size.height - REST).clamp(MANY, LARGEST);
            let head = self.friend.is_none().then(|| container(head).padding(16));
            column![].push(head).push(self.lines()).push(edge).push(self.compose(room)).into()
        })
        .into()
    }

    pub const fn files(self) -> Files<'a> {
        let Self { t, chat, snapshot, showing, width, .. } = self;
        Files { t, chat, snapshot, showing, width }
    }

    fn lines(self) -> Element<'a, Message> {
        if self.chat.lines.is_empty() {
            let is_ours = self.friend.is_some();
            let words = if is_ours { self.t.friends.talk_empty } else { self.t.chat.empty };
            let words = quiet(words).center();
            return container(words).padding(24).center(Fill).into();
        }
        let all = &self.chat.lines;
        let (mut groups, mut at) = (Vec::new(), 0);
        while let Some(first) = all.get(at) {
            let rest = all[at + 1..].iter().take_while(|line| line.goes_with(first)).count();
            groups.push(self.group(at, &all[at..=at + rest]));
            at += rest + 1;
        }
        let lines = column(groups).spacing(if self.pair.is_some() { 14 } else { 8 });
        // Presa embaixo: a mensagem nova aparece, a não ser que a pessoa esteja lendo acima.
        let top = if self.pair.is_some() { 12 } else { 0 };
        let padding = Padding::from([0, 16]).top(top).bottom(12);
        let lines = scrollable(container(lines).padding(padding));
        super::motion::glide(lines.anchor_bottom().style(theme::scroll).width(Fill).height(Fill))
    }

    /// O que uma pessoa disse de uma vez, com o nome e a hora só no começo. `at` é o lugar da
    /// primeira.
    fn group(self, at: usize, lines: &'a [Line]) -> Element<'a, Message> {
        let first = &lines[0];
        let is_mine = matches!(first.author, Author::Me(_));
        let t = &self.t.chat;
        let name = widgets::shorten(&first.name, 16);
        let is_private = first.private && self.friend.is_none();
        let who = match (is_mine, is_private) {
            (true, false) => t.you.to_owned(),
            (true, true) => (t.private_to)(&name),
            (false, false) => name,
            (false, true) => (t.private_from)(&name),
        };
        let size = if self.pair.is_some() { 13 } else { 12 };
        let who = text(who).size(size).font(fonts::BOLD).wrapping(text::Wrapping::None);
        let who = if is_private { who.style(theme::tinted(|c| c.info)) } else { who };
        let is_copied = lines.iter().any(|line| self.chat.is_copied(line));
        let when = if is_copied { self.t.room.copied.to_owned() } else { when(first) };
        let head = match self.pair {
            Some(_) => row![who, caption(when)].spacing(8),
            None => row![who, space::horizontal(), caption(when)],
        };
        let mut head = Some(head.align_y(Center).into());
        let sides = if self.pair.is_some() { 0 } else { 10 };
        let parts = lines.iter().zip(at..);
        let parts = parts.map(|(line, index)| self.line(index, line, head.take(), sides));
        let parts = column(parts).spacing(4).width(Fill);
        let Some(pair) = self.pair else {
            let style = move |theme: &iced::Theme| {
                if is_private { theme::alert(|c| c.info)(theme) } else { theme::panel(theme) }
            };
            return container(parts).padding([8, 0]).width(Fill).style(style).into();
        };
        let (name, index, photo) = if is_mine { pair.mine } else { pair.theirs };
        let face = widgets::avatar(name, index, FACE, theme::Voice::Quiet, photo);
        row![face, parts].spacing(10).into()
    }

    fn line(
        self,
        index: usize,
        line: &'a Line,
        head: Option<Element<'a, Message>>,
        sides: u16,
    ) -> Element<'a, Message> {
        let missing = self.chat.missing(line, self.snapshot);
        let late = (!missing.is_empty()).then(|| {
            let words = (self.t.chat.not_delivered)(&missing.join(", "));
            caption(words).style(theme::tinted(|c| c.warning))
        });
        let has_files = !line.files.is_empty();
        let has_words = !line.text.is_empty() || !has_files;
        let copy = send(ChatMessage::Copy(index));
        let words = has_words.then(|| self.words(index, line));
        let files = has_files.then(|| self.files().cards(&line.files));
        let files = files.map(|files| container(files).max_width(self.width));
        // Com arquivos junto, só o texto se copia ao clicar: o resto tem os próprios botões.
        let words = words.map(|words| {
            if has_files {
                let words = mouse_area(container(words).width(Fill)).on_press(copy.clone());
                words.interaction(mouse::Interaction::Pointer).into()
            } else {
                words
            }
        });
        let gap = if has_files { 8 } else { 3 };
        let content = column![].push(head).push(words).push(files).push(late).spacing(gap);
        let content = container(content).padding([0, sides]).width(Fill);
        if has_files {
            return content.into();
        }
        let content = mouse_area(content).on_press(copy).interaction(mouse::Interaction::Pointer);
        if let Wish::Friend(key) = self.wish {
            return menu::spot(content, Target::Line(key, index));
        }
        match line.author {
            Author::Peer(id) => menu::spot(content, Target::Said(id)),
            Author::Me(_) => content.into(),
        }
    }

    /// O texto, com os links sublinhados, o que tem estilo, e a prévia do primeiro link.
    pub fn words(self, index: usize, line: &'a Line) -> Element<'a, Message> {
        if let Some(all) = crate::emoji::only(&line.text) {
            return super::picker::large(&all);
        }
        let links = find(&line.text);
        let names = mention::find(&line.text, self.members);
        let kept: Vec<_> =
            links.iter().cloned().chain(names.iter().map(|it| it.range.clone())).collect();
        let pieces = marks::read(&line.text, &kept);
        let is_plain = kept.is_empty() && pieces.iter().all(|it| it.look == Look::default());
        if is_plain {
            return text(&line.text).size(13).wrapping(text::Wrapping::WordOrGlyph).into();
        }
        let press = move |link| send(ChatMessage::Link(index, link));
        let mut parts: Vec<Element<'a, Message>> = Vec::new();
        for pieces in pieces.chunk_by(|a, b| !a.block && !b.block) {
            if let [Piece { range, block: true, .. }] = pieces {
                let code = text(&line.text[range.clone()]).size(12).font(fonts::CODE);
                let code = code.wrapping(text::Wrapping::WordOrGlyph);
                let code = container(code).padding([8, 10]).width(Fill).style(theme::inset);
                parts.push(code.into());
                continue;
            }
            let mut spans = Vec::new();
            for piece in pieces {
                // Entre dois blocos, a quebra de linha já é o espaço entre eles.
                let mut from = piece.range.start;
                let inside = |it: &std::ops::Range<usize>| {
                    it.start >= piece.range.start && it.end <= piece.range.end
                };
                let links = links.iter().filter(|it| inside(it)).map(|it| (it.clone(), false));
                let names = names.iter().map(|it| &it.range).filter(|it| inside(it));
                let mut all: Vec<_> = links.chain(names.map(|it| (it.clone(), true))).collect();
                all.sort_by_key(|(range, _)| range.start);
                let is_hidden = |it: usize| !self.chat.revealed.contains(&(line.at, it));
                if let Some(at) = piece.look.spoiler.filter(|it| is_hidden(*it)) {
                    // Do tamanho do que tapa, sem dizer o que é.
                    let len = line.text[piece.range.clone()].chars().count();
                    let cover = span("\u{a0}".repeat(len)).link(format!("{HIDDEN}{at}"));
                    spans.push(cover.background(theme::lid(self.dark)));
                    continue;
                }
                for (range, is_name) in all {
                    spans.push(self.dressed(&line.text[from..range.start], piece.look));
                    let words = &line.text[range.clone()];
                    spans.push(if is_name {
                        span(words).font(fonts::BOLD).color(theme::accent(self.dark))
                    } else {
                        self.dressed(words, piece.look).underline(true).link(words.to_owned())
                    });
                    from = range.end;
                }
                spans.push(self.dressed(&line.text[from..piece.range.end], piece.look));
            }
            let words = rich_text(spans).size(13).wrapping(text::Wrapping::WordOrGlyph);
            parts.push(words.on_link_click(press).into());
        }
        let words = match parts.len() {
            1 => parts.remove(0),
            _ => column(parts).spacing(6).into(),
        };
        if links.is_empty() {
            return words;
        }
        let words = hint(words, self.t.chat.link_hint, hint::Side::Above);
        let preview = line.preview.as_ref().map(|card| self.preview(index, card));
        column![words].push(preview).spacing(8).into()
    }

    fn dressed(self, words: &'a str, look: Look) -> Span<'a, String> {
        if look.code {
            let back = theme::code(self.dark);
            return span(words).font(fonts::CODE).background(back).padding([0, 3]);
        }
        let weight = if look.bold { fonts::BOLD } else { fonts::REGULAR };
        let style = if look.italic { iced::font::Style::Italic } else { weight.style };
        let words = span(words);
        let words = if look.bold || look.italic {
            words.font(iced::Font { style, ..weight })
        } else {
            words
        };
        // Já mostrado, continua com cara de spoiler.
        if look.spoiler.is_some() { words.background(theme::code(self.dark)) } else { words }
    }

    fn preview(self, index: usize, card: &'a LinkCard) -> Element<'a, Message> {
        let press = send(ChatMessage::Link(index, card.link.clone()));
        let picture = card.picture.as_ref().map(|(handle, (width, height))| {
            #[allow(clippy::cast_precision_loss)]
            let tall = self.width * *height as f32 / (*width).max(1) as f32;
            image::Image::new(handle.clone())
                .width(Fill)
                .height(tall.clamp(60.0, self.width * files::TALLEST / files::WIDTH))
                .content_fit(ContentFit::Cover)
                .border_radius(theme::SMALL_RADIUS)
        });
        let title = text(widgets::shorten(&card.title, 90)).size(13).font(fonts::SEMIBOLD);
        let words = column![caption(&card.site), title].spacing(2);
        let card_view = container(column![].push(picture).push(container(words).padding([8, 10])))
            .width(Fill)
            .max_width(self.width.max(files::WIDTH * 1.2))
            .padding(theme::EDGE)
            .style(theme::inset);
        let open = send(ChatMessage::OpenLink(card.link.clone()));
        let view = cover(card_view, press).corner(Icon::Outside, open);
        // Embaixo, para não cobrir a mensagem.
        hint(view, self.t.chat.link_hint, hint::Side::Below)
    }

    /// O que vai junto quando a pessoa enviar: as imagens à vista, e o nome do resto.
    pub fn attachments(self, room: f32) -> Element<'a, Message> {
        let files = || self.chat.files.iter().enumerate();
        let pictures: Vec<_> = files()
            .filter_map(|(index, file)| Some((index, file.picture.as_ref()?.now())))
            .collect();
        let shown = match pictures[..] {
            [] => None,
            [(index, picture)] => Some(sketch(index, picture, ONE, ContentFit::Contain)),
            _ => {
                let rows = pictures.chunks(IN_ROW).map(|chunk| {
                    let cells = chunk
                        .iter()
                        .map(|(index, picture)| sketch(*index, *picture, MANY, ContentFit::Cover));
                    // As que faltam deixam o lugar vazio, para todas terem o mesmo tamanho.
                    let empty = (chunk.len()..IN_ROW).map(|_| space().width(Fill).into());
                    row(cells.chain(empty)).spacing(6).into()
                });
                Some(column(rows).spacing(6).into())
            }
        };
        let rows = files().filter(|(_, file)| file.picture.is_none()).map(|(index, file)| {
            let name = text(widgets::shorten(&file.name, 24)).size(12).font(fonts::SEMIBOLD);
            let size = caption(files::size(file.size, self.t));
            row![name, space::horizontal(), size, detach(index, Kind::Quiet)]
                .spacing(8)
                .align_y(Center)
                .into()
        });
        let list = column![].push(shown).extend(rows).spacing(4);
        let list = container(list).padding(8).style(theme::inset);
        // Muitos anexos rolam, em vez de tomar a conversa.
        container(scrollable(list.width(Fill)).style(theme::scroll)).max_height(room).into()
    }

    fn compose(self, room: f32) -> Element<'a, Message> {
        let t = &self.t.chat;
        let everyone = Recipient { id: None, name: t.everyone.to_owned() };
        let people = self.snapshot.people.iter();
        let people =
            people.map(|person| Recipient { id: Some(person.id), name: person.name.clone() });
        let options: Vec<_> = std::iter::once(everyone.clone()).chain(people).collect();
        let chosen = self.chat.to.clone().unwrap_or(everyone);
        let to = select(options, Some(chosen), |recipient| send(ChatMessage::To(recipient)));

        let is_alone = self.snapshot.people.is_empty();
        let later = self.later.filter(|_| is_alone);
        let ready = self.chat.ready(self.snapshot).or_else(|| later.and(self.chat.for_later()));
        let ready = ready.map(|_| send(ChatMessage::Send));
        let field = input(t.hint, &self.chat.draft, |draft| send(ChatMessage::Draft(draft)))
            .id(if self.friend.is_some() { TO_FRIEND } else { FIELD })
            .on_submit_maybe(ready.clone());
        let go = button(iced::widget::center(mark(Icon::Send, 16.0)))
            .kind(Kind::Primary)
            .padding(0)
            .width(theme::CONTROL)
            .height(theme::CONTROL)
            .on_press_maybe(ready);
        let go = self.or_record(go.into(), !is_alone);
        let clip = button(iced::widget::center(mark(Icon::Clip, 18.0)))
            .kind(Kind::Secondary)
            .padding(0)
            .width(theme::CONTROL)
            .height(theme::CONTROL)
            .on_press(send(ChatMessage::Attach));
        let clip = hinted(clip, self.t.files.attach);
        let field = super::picker::beside(field, self.t, self.wish);
        let warning = match self.chat.lost_recipient(self.snapshot) {
            _ if self.friend.is_some() => None,
            Some(name) => Some((t.recipient_left)(name)),
            None if self.snapshot.people.is_empty() => Some(t.alone.to_owned()),
            None => None,
        };
        let warning = warning.map(|words| caption(words).style(theme::tinted(|c| c.warning)));
        let note = later.zip(self.friend).map(|(words, name)| caption(words(name)));
        let files = (!self.chat.files.is_empty()).then(|| self.attachments(room));
        let to = row![caption(t.to), to].spacing(8).align_y(Center);
        let to = self.friend.is_none().then(|| to.into());
        let line = match &self.chat.recorder {
            Some(recorder) => self.recording(recorder),
            None => row![clip, field, go].spacing(8).align_y(Center).into(),
        };
        let below = column![line].push(warning).push(note).spacing(8);
        let content = container(widgets::under([files, to], below)).padding(12);
        let names: Vec<_> = self.chat.writers().collect();
        column![writing(self.t, &names), content].into()
    }
}

impl<'a> ChatView<'a> {
    /// Com o campo vazio, o microfone fica no lugar de enviar.
    pub fn or_record(self, go: Element<'a, Message>, can: bool) -> Element<'a, Message> {
        if !self.chat.draft.trim().is_empty() || !self.chat.files.is_empty() {
            return go;
        }
        let record = button(iced::widget::center(mark(Icon::Mic, 16.0)))
            .kind(Kind::Secondary)
            .padding(0)
            .width(theme::CONTROL)
            .height(theme::CONTROL)
            .on_press_maybe(can.then(|| send(ChatMessage::Record)));
        hinted(record, self.t.files.record)
    }

    /// No lugar do campo, enquanto grava: descartar, quanto já foi e enviar.
    pub fn recording(self, recorder: &'a Recorder) -> Element<'a, Message> {
        let t = &self.t.files;
        let tool = |icon, kind, size| {
            button(iced::widget::center(mark(icon, size)))
                .kind(kind)
                .padding(0)
                .width(theme::CONTROL)
                .height(theme::CONTROL)
        };
        let drop = tool(Icon::Close, Kind::Secondary, 11.0);
        let drop = hinted(drop.on_press(send(ChatMessage::Recorded(false))), t.record_drop);
        let go = tool(Icon::Send, Kind::Primary, 16.0).on_press(send(ChatMessage::Recorded(true)));
        let length = recorder.length();
        // O aparelho leva um instante para abrir.
        let is_deaf = !recorder.has_microphone() && length.is_zero();
        let words = if is_deaf { t.record_none } else { t.recording };
        let color: theme::Pick = if is_deaf { |c| c.warning } else { |c| c.secondary };
        let icon = super::icons::icon(Icon::Mic, 14.0, |c| c.danger);
        let level = iced::widget::progress_bar(0.0..=1.0, recorder.level().fraction())
            .girth(6)
            .style(theme::meter);
        let inside = row![icon, caption(words).style(theme::tinted(color)), level]
            .push(caption(clock(length)))
            .spacing(10)
            .align_y(Center);
        let inside = container(inside).padding([0, 12]).center_y(theme::CONTROL).width(Fill);
        row![drop, inside.style(theme::inset), go].spacing(8).align_y(Center).into()
    }
}

/// Altura da linha que diz quem está escrevendo. Ela não muda: nada pula quando alguém começa.
const WRITING: f32 = 18.0;

/// Quem está escrevendo agora, em cima do campo.
pub fn writing<'a>(t: &'a Texts, names: &[&str]) -> Element<'a, Message> {
    let short = |name: &str| widgets::shorten(name, 18);
    let words = match names {
        [] => String::new(),
        [one] => (t.hub.typing_one)(&short(one)),
        [one, two] => (t.hub.typing_two)(&short(one), &short(two)),
        _ => t.hub.typing_many.to_owned(),
    };
    let words = caption(words).size(11).wrapping(text::Wrapping::None);
    container(words).padding(Padding::ZERO.left(16).top(4)).height(WRITING).width(Fill).into()
}

/// Altura de uma imagem sozinha, e a de cada uma quando há várias.
const ONE: f32 = 140.0;
const MANY: f32 = 56.0;
const IN_ROW: usize = 4;
/// O máximo que os anexos ocupam, e o que o resto do painel precisa.
const LARGEST: f32 = 208.0;
const REST: f32 = 190.0;

/// Imagem ainda não enviada, com o botão que a tira.
fn sketch(
    index: usize,
    picture: Option<(&Handle, (u32, u32))>,
    height: f32,
    fit: ContentFit,
) -> Element<'_, Message> {
    let picture: Element<'_, Message> = match picture {
        Some((handle, _)) => image::Image::new(handle.clone())
            .width(Fill)
            .height(height)
            .content_fit(fit)
            .border_radius(theme::SMALL_RADIUS)
            .into(),
        // Ainda abrindo.
        None => container(caption("…")).center_x(Fill).center_y(height).into(),
    };
    let remove = container(detach(index, Kind::Secondary)).align_right(Fill).padding(4);
    stack![picture, remove].width(Fill).into()
}

fn detach<'a>(index: usize, kind: Kind) -> Element<'a, Message> {
    button(iced::widget::center(mark(Icon::Close, 10.0)))
        .kind(kind)
        .padding(0)
        .width(24)
        .height(24)
        .on_press(send(ChatMessage::Detach(index)))
        .into()
}
