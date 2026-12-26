//! O que se faz com uma mensagem de um servidor além de ler: responder, fixar, votar e denunciar.
//! E os sons do grupo.

use iced::widget::{column, container, row, space, text};
use iced::{Center, Element, Fill, Padding};
use nekoyobu_hub::{Channel, Mode, Phase, Poll, Power, Report, Role, Said, Sound, Tally};
use nekoyobu_network::PublicKey;

use super::button::{button, mark};
use super::hint;
use super::hubs::{HubView, send, tool, version, when};
use super::icons::{self, Icon};
use super::menu::{self, Item, Target, Wish};
use super::picker;
use super::shell::line;
use super::theme::{self, Kind};
use super::widgets::{action, caption, card, footer, input, quiet, scroll, shorten, small, title};
use super::{call::Side, fonts};
use crate::app::extra::ExtraMessage;
use crate::app::{Editing, HubDialog, HubLive, HubMessage, Message, Which};

/// A partir desta, o servidor aceita respostas, fixadas, enquetes, sons e denúncias.
const TALKS: [u32; 3] = [0, 18, 0];
/// Largura do painel de sons, ao lado da chamada.
const SOUNDS: f32 = 252.0;
const ACT: f32 = 26.0;
/// Cabe em uma mensagem de uma linha.
const ACT_HEIGHT: f32 = 23.0;

pub fn talks(running: &str) -> bool {
    version(running) >= TALKS
}

fn extra(message: ExtraMessage) -> Message {
    send(HubMessage::Extra(message))
}

fn open(dialog: HubDialog) -> Message {
    send(HubMessage::Open(Some(dialog)))
}

pub fn check<'a>(
    label: &'a str,
    on: bool,
    press: impl Fn(bool) -> Message + 'a,
) -> Element<'a, Message> {
    let check = iced::widget::checkbox(on)
        .label(label)
        .on_toggle(press)
        .style(theme::check)
        .text_size(14)
        .spacing(10)
        .size(18);
    check.into()
}

/// Só do tamanho do que há dentro, e até `most`. `is_long`: guarda lugar para a barra de rolagem.
pub fn up_to<'a>(
    most: f32,
    content: impl Into<Element<'a, Message>>,
    is_long: bool,
) -> Element<'a, Message> {
    let room = if is_long { 14.0 } else { 0.0 };
    let content = container(content).padding(Padding::ZERO.right(room));
    let list = iced::widget::scrollable(content).style(theme::scroll).width(Fill);
    container(super::motion::glide(list)).max_height(most).into()
}

/// O começo de uma mensagem, em uma linha só.
fn first_line(said: &Said, most: usize) -> String {
    let words = crate::marks::plain(said.text());
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    match said.post.files.first().filter(|_| words.is_empty()) {
        Some(file) => shorten(&file.name, most),
        None => shorten(&words, most),
    }
}

impl<'a> HubView<'a> {
    /// O que dá para fazer com esta mensagem. Vazio não abre nada.
    pub fn said_options(self, id: i64) -> Option<(String, Vec<Item<'a>>)> {
        let (live, said) = self.found(id)?;
        let t = &self.t.hub;
        let is_open = live.state.phase == Phase::Open;
        let is_new = talks(&live.state.running);
        let is_mine = Some(said.author) == self.me;
        let rules = live.state.can(self.me, Power::Messages);
        // No que a busca achou, a conversa em que ela está não está à vista.
        let is_here = live.state.found.is_none();
        let is_poll = said.post.poll.is_some();
        // O nome, lá em cima, abre o perfil de quem escreveu, mesmo que seja eu.
        let mut items = vec![Item::Profile(said.author)];
        if is_open && is_here {
            // Em um servidor antigo, melhor dizer por que não dá do que esconder.
            let old = || send(HubMessage::TooOld);
            let react = Item::More(t.react, Target::Emoji(Wish::React(id)));
            items.push(if is_new { react } else { Item::Action(t.react, old()) });
            let reply = if is_new { extra(ExtraMessage::Reply(id)) } else { old() };
            items.push(Item::Action(t.reply, reply));
        }
        if is_open && is_mine && is_here && !is_poll {
            let press = if version(&live.state.running) < super::hubs::EDITS {
                HubMessage::TooOld
            } else {
                HubMessage::Rewrite(id)
            };
            items.push(Item::Action(t.edit, send(press)));
        }
        if is_here && !said.text().is_empty() {
            items.push(Item::More(self.t.chat.remind, Target::Remind(Which::Post(id))));
        }
        if is_open && is_new && rules {
            let label = if said.pinned { t.unpin } else { t.pin };
            items.push(Item::Action(label, extra(ExtraMessage::Pin(id, !said.pinned))));
        }
        let is_closed = said.tally.as_ref().is_some_and(|tally| tally.closed);
        if is_open && is_poll && !is_closed && (is_mine || rules) {
            items.push(Item::Action(t.poll_end, extra(ExtraMessage::ClosePoll(id))));
        }
        if !is_mine {
            items.push(Item::Danger(self.t.safety.report, open(HubDialog::Report(id))));
        }
        if is_open && (is_mine || rules) {
            items.push(Item::Danger(t.delete, open(HubDialog::Delete(id))));
        }
        let name = live.state.members.iter().find(|it| it.key == said.author);
        let name = name.map_or(&said.name, |member| &member.name);
        Some((shorten(name, 24), items))
    }

    /// Responder e o resto, só com o mouse em cima da mensagem. O botão direito abre o mesmo.
    pub fn acted(
        self,
        content: Element<'a, Message>,
        live: &HubLive,
        id: i64,
    ) -> Element<'a, Message> {
        let t = &self.t.hub;
        let target = Target::Post(id);
        let act = |icon, size| {
            button(iced::widget::center(mark(icon, size)))
                .kind(Kind::Quiet)
                .padding(0)
                .width(ACT)
                .height(ACT_HEIGHT)
        };
        let can_reply = live.state.phase == Phase::Open && live.state.found.is_none();
        let is_new = talks(&live.state.running);
        let old = || send(HubMessage::TooOld);
        let reply = can_reply.then(|| {
            let press = if is_new { extra(ExtraMessage::Reply(id)) } else { old() };
            let reply = act(Icon::Reply, 13.0).on_press(press);
            hint::hint(reply, t.reply, hint::Side::Above)
        });
        let more =
            act(Icon::More, 15.0).on_press(Message::Menu(Some(menu::Menu { target, at: None })));
        let more = hint::hint(menu::opener(more, target), t.more, hint::Side::Above);
        let react = can_reply.then(|| {
            let target = Target::Emoji(Wish::React(id));
            let open = Message::Menu(Some(menu::Menu { target, at: None }));
            let react = act(Icon::Smile, 14.0).on_press(if is_new { open } else { old() });
            let react = if is_new { menu::opener(react, target) } else { react.into() };
            hint::hint(react, t.react, hint::Side::Above)
        });
        let acts =
            container(row![].push(react).push(reply).push(more)).padding(1).style(theme::panel);
        let acts = container(acts).align_right(Fill);
        menu::spot(iced::widget::hover(content, acts), target)
    }

    /// Embaixo da mensagem, cada emoji com quantos o puseram. Clicar põe o meu, ou tira.
    pub fn reactions(self, live: &'a HubLive, said: &'a Said) -> Option<Element<'a, Message>> {
        if said.reactions.is_empty() {
            return None;
        }
        let can = live.state.phase == Phase::Open;
        let all = said.reactions.iter().map(|it| {
            let is_mine = self.me.is_some_and(|me| it.who.contains(&me));
            let names = it.who.iter().filter_map(|key| {
                if Some(*key) == self.me {
                    return Some(self.t.chat.you.to_owned());
                }
                let member = live.state.members.iter().find(|it| it.key == *key)?;
                Some(shorten(&member.name, 20))
            });
            let names = names.take(12).collect::<Vec<_>>().join(", ");
            let count = text(it.who.len().to_string()).size(12).font(fonts::SEMIBOLD);
            let inside = row![picker::art(&it.emoji, 16.0), count].spacing(6).align_y(Center);
            let press = send(HubMessage::React(said.id, it.emoji.clone()));
            let chip = button(container(inside).center_y(Fill))
                .kind(if is_mine { Kind::Selected } else { Kind::Secondary })
                .padding([0, 8])
                .height(26)
                .on_press_maybe(can.then_some(press));
            hint::hint(chip, names, hint::Side::Above)
        });
        Some(row(all).spacing(6).wrap().vertical_spacing(6).into())
    }

    /// Em um canal de atendimento, quem mais vê esta mensagem.
    pub fn whose(self, live: &'a HubLive, said: &'a Said) -> Option<Element<'a, Message>> {
        let whose = said.whose?;
        let t = &self.t.hub;
        let words = if Some(whose) == self.me {
            t.only_you.to_owned()
        } else {
            (t.only_them)(&self.name_in(live, whose))
        };
        let icon = icons::icon(Icon::Lock, 10.0, |c| c.info);
        let words = caption(words).style(theme::tinted(|c| c.info));
        Some(row![icon, words].spacing(6).align_y(Center).into())
    }

    fn name_in(self, live: &HubLive, key: PublicKey) -> String {
        let member = live.state.members.iter().find(|it| it.key == key);
        let said = || live.visible().iter().find(|it| it.author == key).map(|it| &it.name);
        member.map(|it| &it.name).or_else(said).map_or_else(|| "…".to_owned(), |it| shorten(it, 24))
    }

    /// Neste canal só quem cuida dele escreve, e não sou eu.
    pub fn is_mute_here(self, live: &HubLive) -> bool {
        let mode = live.channel.and_then(|id| live.state.channel(id)?.mode);
        let is_closed = matches!(mode, Some(Mode::Notices | Mode::Other));
        is_closed && !live.state.can(self.me, Power::Messages)
    }

    /// Em cima do campo de um canal de atendimento: quem vai ler. Quem atende escolhe com quem fala.
    pub fn desk(self, live: &'a HubLive) -> Option<Element<'a, Message>> {
        /// Pessoas que cabem sem tomar a conversa.
        const MOST: usize = 8;
        let channel = live.state.channel(live.channel?)?;
        if channel.mode != Some(Mode::Tickets) {
            return None;
        }
        let t = &self.t.hub;
        if !live.state.can(self.me, Power::Messages) {
            let icon = icons::icon(Icon::Lock, 11.0, |c| c.secondary);
            return Some(row![icon, caption(t.ticket_note)].spacing(6).align_y(Center).into());
        }
        let only = live.only();
        let mut people: Vec<PublicKey> = Vec::new();
        // Quem falou por último primeiro.
        let all = live.state.pages.get(&channel.id).map_or(&[][..], |pages| &pages.all);
        for key in only.into_iter().chain(all.iter().rev().filter_map(|said| said.whose)) {
            if !people.contains(&key) && people.len() < MOST {
                people.push(key);
            }
        }
        if people.is_empty() {
            return Some(caption(t.ticket_staff).into());
        }
        let to = |key| HubMessage::Extra(ExtraMessage::To(key));
        let first = (t.ticket_all.to_owned(), only.is_none(), to(None));
        let people = people
            .into_iter()
            .map(|key| (self.name_in(live, key), only == Some(key), to(Some(key))));
        let chips = super::hubs::chips(std::iter::once(first).chain(people));
        // Sem ninguém escolhido, uma resposta também vai só a quem ela responde.
        let is_loud = only.is_none() && live.answering().is_none();
        let words = is_loud.then(|| caption(t.ticket_staff).style(theme::tinted(|c| c.warning)));
        Some(column![chips].push(words).spacing(6).into())
    }

    /// Em Gerenciar, o tipo de um canal: o botão que abre a escolha e, aberta, as opções.
    pub fn mode(
        self,
        live: &HubLive,
        channel: &'a Channel,
    ) -> (Option<Element<'a, Message>>, Option<Element<'a, Message>>) {
        let Some(now) = channel.mode.filter(|_| talks(&live.state.running)) else {
            return (None, None);
        };
        let t = &self.t.hub;
        let editing = Editing::Mode(channel.id);
        let is_open = self.hubs.editing == Some(editing);
        let kind = match (is_open, now) {
            (true, _) => Kind::Selected,
            (false, Mode::Open) => Kind::Quiet,
            (false, _) => Kind::Secondary,
        };
        let icon = match now {
            Mode::Tickets => Icon::Inbox,
            Mode::Notices => Icon::Megaphone,
            Mode::Open | Mode::Other => Icon::Chat,
        };
        let next = (!is_open).then_some(editing);
        let tool = tool(icon, kind).on_press(send(HubMessage::Edit(next)));
        let choices = is_open.then(|| {
            let all = [
                (t.mode_open, Mode::Open),
                (t.mode_tickets, Mode::Tickets),
                (t.mode_notices, Mode::Notices),
            ];
            let all = all.map(|(label, mode)| {
                let change = Channel { mode: Some(mode), ..channel.clone() };
                (label, mode == now, HubMessage::Keep(change))
            });
            let words = match now {
                Mode::Open => t.mode_open_hint,
                Mode::Tickets => t.mode_tickets_hint,
                Mode::Notices | Mode::Other => t.mode_notices_hint,
            };
            column![super::hubs::chips(all), caption(words)].spacing(8).into()
        });
        (Some(hint::hint(tool, t.mode, hint::Side::Above)), choices)
    }

    /// A mensagem a que esta responde, em cima dela.
    pub fn quoted(self, live: &'a HubLive, said: &'a Said) -> Option<Element<'a, Message>> {
        said.post.reply.as_ref()?;
        let icon = icons::icon(Icon::Reply, 12.0, |c| c.muted);
        let line = row![icon].spacing(6).align_y(Center);
        let line = match &said.quoted {
            Some(quoted) => {
                let name = live.state.members.iter().find(|it| it.key == quoted.author);
                let name = name.map_or(&quoted.name, |member| &member.name);
                let name = text(shorten(name, 20)).size(12).font(fonts::SEMIBOLD);
                let words = caption(first_line(quoted, 90)).wrapping(text::Wrapping::None);
                line.push(name.style(theme::tinted(|c| c.secondary)))
                    .push(container(words).width(Fill).clip(true))
            }
            None => line.push(caption(self.t.hub.replied_gone)),
        };
        Some(line.into())
    }

    /// Embaixo, no lugar de escrever: a quem estou respondendo.
    pub fn answering(self, live: &'a HubLive) -> Option<Element<'a, Message>> {
        let reply = live.answering()?;
        let stop = button(iced::widget::center(mark(Icon::Close, 9.0)));
        let stop = stop.kind(Kind::Quiet).padding(0).width(24).height(24);
        let stop = stop.on_press(extra(ExtraMessage::StopReply));
        let icon = icons::icon(Icon::Reply, 13.0, |c| c.secondary);
        let words = caption((self.t.hub.replying)(&shorten(&reply.name, 24)));
        let line = row![icon, words.width(Fill), stop].spacing(8).align_y(Center);
        Some(line.into())
    }

    /// Uma enquete no lugar do texto: cada opção é um botão com quanto ela tem.
    pub fn poll(self, live: &'a HubLive, said: &'a Said, poll: &'a Poll) -> Element<'a, Message> {
        let t = &self.t.hub;
        let none = Tally::default();
        let tally = said.tally.as_ref().unwrap_or(&none);
        let mine = self.me.map_or(&[][..], |me| tally.of(me));
        // Quem já escolheu ou não pode mais vê o resultado; antes disso, também: não é segredo.
        let voters = tally.votes.iter().filter(|(_, all)| !all.is_empty()).count();
        let can = live.state.phase == Phase::Open && !tally.closed;
        let options = poll.options.iter().enumerate().map(|(at, option)| {
            let who: Vec<_> = tally.who(at).collect();
            let number = u8::try_from(at).unwrap_or(u8::MAX);
            let is_mine = mine.contains(&number);
            #[allow(clippy::cast_precision_loss)]
            let part = if voters == 0 { 0.0 } else { who.len() as f32 / voters as f32 };
            let tick = is_mine.then(|| icons::icon(Icon::Check, 11.0, |c| c.accent));
            let tick = container(column![].push(tick)).center(18).style(theme::tick(is_mine));
            let name = text(option).size(13).wrapping(text::Wrapping::WordOrGlyph);
            let line = row![tick, name.width(Fill), caption(who.len().to_string())];
            let line = line.spacing(10).align_y(Center);
            let bar = iced::widget::progress_bar(0.0..=1.0, part).girth(4).style(theme::meter);
            let press = can.then(|| extra(ExtraMessage::Vote(said.id, number)));
            let choice = button(column![line, bar].spacing(7))
                .kind(Kind::Secondary)
                .padding([8, 10])
                .width(Fill)
                .on_press_maybe(press);
            let names = who.iter().filter_map(|key| {
                let member = live.state.members.iter().find(|it| it.key == *key)?;
                Some(shorten(&member.name, 20))
            });
            let names = names.take(12).collect::<Vec<_>>().join(", ");
            if names.is_empty() {
                choice.into()
            } else {
                hint::hint(choice, names, hint::Side::Above)
            }
        });
        let question = text(&poll.question).size(14).font(fonts::SEMIBOLD);
        let question = question.wrapping(text::Wrapping::WordOrGlyph);
        let count = caption((t.votes)(&voters.to_string()));
        let closed =
            tally.closed.then(|| caption(t.poll_closed).style(theme::tinted(|c| c.warning)));
        let below = row![count].push(closed).spacing(10);
        let content = column![question].extend(options).push(below).spacing(8);
        container(content).padding(12).max_width(420).width(Fill).style(theme::inset).into()
    }

    /// No alto da conversa. Mostra as mensagens fixadas nela.
    pub fn pins_button(self, live: &HubLive) -> Option<Element<'a, Message>> {
        let is_open = live.state.phase == Phase::Open && live.channel.is_some();
        (is_open && talks(&live.state.running)).then(|| {
            let pins = button(iced::widget::center(mark(Icon::Pin, 14.0)))
                .kind(Kind::Quiet)
                .padding(0)
                .width(28)
                .height(28)
                .on_press(open(HubDialog::Pins));
            hint::hint(pins, self.t.hub.pins, hint::Side::Below)
        })
    }

    /// Ao lado de anexar.
    pub fn poll_button(self, live: &HubLive) -> Option<Element<'a, Message>> {
        (live.state.phase == Phase::Open && talks(&live.state.running)).then(|| {
            let poll = tool(Icon::Poll, Kind::Secondary)
                .width(theme::CONTROL)
                .height(theme::CONTROL)
                .on_press(open(HubDialog::Poll));
            hint::hint(poll, self.t.hub.poll_new, hint::Side::Above)
        })
    }

    pub fn pins(self) -> Element<'a, Message> {
        let t = &self.t.hub;
        let live = self.shown();
        let all = live.and_then(|live| live.state.pins.get(&live.channel?));
        let all = all.map_or(&[][..], |all| all);
        let list: Element<'a, Message> = if all.is_empty() {
            container(quiet(t.pins_empty)).center_x(Fill).padding([28, 0]).into()
        } else {
            let rules = live.is_some_and(|live| live.state.can(self.me, Power::Messages));
            let rows = all.iter().map(|said| {
                let name = text(shorten(&said.name, 24)).size(13).font(fonts::BOLD);
                let drop = rules.then(|| {
                    small(t.unpin, Kind::Secondary, theme::SMALL)
                        .on_press(extra(ExtraMessage::Pin(said.id, false)))
                });
                let head = row![name, caption(when(said.post.at)), space::horizontal()].push(drop);
                let words = (!said.text().is_empty())
                    .then(|| text(said.text()).size(13).wrapping(text::Wrapping::WordOrGlyph));
                let files = said.post.files.iter().map(|file| {
                    let icon = icons::icon(Icon::File, 13.0, |c| c.secondary);
                    let name = caption(shorten(&file.name, 48));
                    row![icon, name].spacing(6).align_y(Center).into()
                });
                let content = column![head.spacing(8).align_y(Center)].push(words);
                let content = content.extend(files).spacing(6);
                container(content).padding(12).width(Fill).style(theme::inset).into()
            });
            up_to(420.0, column(rows).spacing(8), all.len() > 2)
        };
        column![title(t.pins), list, self.dismiss()].spacing(16).into()
    }

    fn dismiss(self) -> Element<'a, Message> {
        let close = action(self.t.actions.dismiss, Kind::Secondary, theme::MEDIUM);
        container(close.on_press(send(HubMessage::Open(None)))).align_right(Fill).into()
    }

    pub fn new_poll(self) -> Element<'a, Message> {
        let t = &self.t.hub;
        let draft = &self.hubs.poll;
        let ready = draft.ready().map(|_| extra(ExtraMessage::Poll));
        let question =
            input(t.poll_question, &draft.question, |text| extra(ExtraMessage::Question(text)));
        let options = draft.options.iter().enumerate().map(|(at, option)| {
            let hint = (t.poll_option)(&(at + 1).to_string());
            input(&hint, option, move |text| extra(ExtraMessage::Choice(at, text)))
                .on_submit_maybe(ready.clone())
                .into()
        });
        let options = up_to(300.0, column(options).spacing(8), draft.options.len() > 6);
        let many = check(t.poll_many, draft.many, |on| extra(ExtraMessage::Many(on)));
        let create = action(t.poll_new, Kind::Primary, theme::LARGE).on_press_maybe(ready.clone());
        column![title(t.poll), question, options, many, footer(self.cancel(), create)]
            .spacing(16)
            .into()
    }

    /// Os dois caminhos de uma denúncia: quem cuida do servidor, e a polícia.
    pub fn report(self, id: i64) -> Element<'a, Message> {
        let (t, s) = (&self.t.hub, &self.t.safety);
        let found = self.found(id);
        let words = found.map(|(_, said)| (said, first_line(said, 160))).map(|(said, words)| {
            let head = caption(format!("{} · {}", shorten(&said.name, 24), when(said.post.at)));
            let words = text(words).size(13).wrapping(text::Wrapping::WordOrGlyph);
            container(column![head, words].spacing(4))
                .padding([8, 10])
                .width(Fill)
                .style(theme::inset)
        });
        let can_tell = found
            .is_some_and(|(live, _)| live.state.phase == Phase::Open && talks(&live.state.running));
        let reason = can_tell.then(|| {
            let reason =
                input(t.report_reason, &self.hubs.reason, |text| extra(ExtraMessage::Reason(text)));
            column![reason, caption(t.report_seen)].spacing(8)
        });
        let tell = can_tell.then(|| {
            let tell = action(t.report_staff, Kind::Primary, theme::LARGE);
            tell.on_press(extra(ExtraMessage::Report(id)))
        });
        let save = small(s.report_save, Kind::Secondary, theme::MEDIUM);
        let save = save.on_press(extra(ExtraMessage::Save(id)));
        let law = text(t.report_law).size(14).font(fonts::SEMIBOLD);
        let law = row![law.width(Fill), save].spacing(12).align_y(Center);
        let law = column![
            law,
            caption(s.report_where_text),
            caption(s.report_careful).style(theme::tinted(|c| c.warning))
        ];
        let law = container(law.spacing(8)).padding(12).width(Fill).style(theme::inset);
        let below = row![self.cancel(), space::horizontal()].push(tell).align_y(Center);
        column![title(s.report)].push(words).push(reason).push(law).push(below).spacing(16).into()
    }

    /// Em Gerenciar, as denúncias em aberto. Nada, se não há nenhuma.
    pub fn manage_reports(self, live: &'a HubLive) -> Option<Element<'a, Message>> {
        if live.state.reports.is_empty() {
            return None;
        }
        let t = &self.t.hub;
        let rows = live.state.reports.iter().map(|report| self.reported(live, report));
        let head = text(t.reports).size(14).font(fonts::SEMIBOLD);
        Some(card(column![head].extend(rows).spacing(12)).width(Fill).into())
    }

    fn reported(self, live: &'a HubLive, report: &'a Report) -> Element<'a, Message> {
        let t = &self.t.hub;
        let who = text(shorten(&report.about.name, 24)).size(13).font(fonts::BOLD);
        let head = row![who, caption(format!("{} · {}", report.place, when(report.at)))];
        let words = (!report.text.is_empty()).then(|| {
            let words = text(&report.text).size(13).wrapping(text::Wrapping::WordOrGlyph);
            container(words).padding([8, 10]).width(Fill).style(theme::inset)
        });
        let files =
            (report.files > 0).then(|| caption((t.report_files)(&report.files.to_string())));
        let by = caption((t.report_by)(&shorten(&report.by.name, 24)));
        let reason = (!report.reason.is_empty())
            .then(|| text(&report.reason).size(13).wrapping(text::Wrapping::WordOrGlyph));
        let member = live.state.members.iter().find(|it| it.key == report.about.key);
        let index = self.hubs.lives.iter().position(|it| std::ptr::eq(it, live));
        let ban = member.filter(|it| self.can_rule(live, it)).zip(index).map(|(member, index)| {
            small(t.ban_here, Kind::Danger, theme::MEDIUM)
                .on_press(open(HubDialog::Ban(index, member.key)))
        });
        let delete = small(t.delete, Kind::Secondary, theme::MEDIUM)
            .on_press(send(HubMessage::Delete(report.message)));
        let close = small(t.report_close, Kind::Secondary, theme::MEDIUM)
            .on_press(extra(ExtraMessage::CloseReport(report.id)));
        let buttons = row![delete].push(ban).push(space::horizontal()).push(close).spacing(8);
        let content = column![head.spacing(8).align_y(Center)].push(words).push(files);
        let content = content.push(by).push(reason).push(buttons).spacing(8);
        container(content).padding(12).width(Fill).style(theme::panel).into()
    }

    /// Em Gerenciar, só para quem é dono.
    pub fn manage_sounds(self, live: &'a HubLive) -> Option<Element<'a, Message>> {
        let is_owner = live.state.phase == Phase::Open && live.state.role == Role::Owner;
        if !is_owner || !talks(&live.state.running) {
            return None;
        }
        let t = &self.t.hub;
        let rows = live.state.sounds.iter().map(|sound| {
            let icon = icons::icon(Icon::Music, 14.0, |c| c.secondary);
            let name = text(&sound.name).size(14).font(fonts::SEMIBOLD);
            let hear = tool(Icon::Play, Kind::Quiet);
            let hear = hear.on_press(extra(ExtraMessage::Hear(sound.id)));
            let drop = tool(Icon::Close, Kind::Quiet);
            let drop = drop.on_press(extra(ExtraMessage::DropSound(sound.id)));
            row![icon, name.width(Fill)]
                .push(hint::hint(hear, t.sound_hear, hint::Side::Above))
                .push(hint::hint(drop, t.sound_drop, hint::Side::Above))
                .spacing(8)
                .align_y(Center)
                .into()
        });
        let has_room = live.state.sounds.len() < Sound::MOST;
        let add = small(t.sound_add, Kind::Secondary, 0.0).width(Fill);
        let add = add.on_press_maybe(has_room.then(|| extra(ExtraMessage::AddSound)));
        let head = text(t.sounds).size(14).font(fonts::SEMIBOLD);
        let content = column![head].extend(rows).push(add).push(caption(t.sound_kinds));
        Some(card(content.spacing(10)).width(Fill).into())
    }

    /// Se há o que tocar no canal de voz em que estou.
    pub fn has_sounds(self) -> bool {
        let live = self.home.voice_place().and_then(|(index, _)| self.hubs.lives.get(index));
        live.is_some_and(|live| !live.state.sounds.is_empty())
    }

    /// Ao lado da chamada.
    pub fn sounds(self) -> Element<'a, Message> {
        let t = &self.t.hub;
        let live = self.home.voice_place().and_then(|(index, _)| self.hubs.lives.get(index));
        let Some(live) = live else { return space().into() };
        let close = button(iced::widget::center(mark(Icon::Close, 10.0)));
        let close = close.kind(Kind::Quiet).padding(0).width(30).height(30);
        let close = close.on_press(Message::ToggleSide(Side::Sounds));
        let name = text(t.sounds).size(14).font(fonts::BOLD);
        let head = row![name.width(Fill), close].spacing(10).align_y(Center);
        let head = container(head).padding(Padding::from([8, 8]).left(16));
        let rows = live.state.sounds.iter().map(|sound| {
            let icon = icons::icon(Icon::Music, 14.0, |c| c.secondary);
            let name = text(&sound.name).size(13).font(fonts::SEMIBOLD);
            let name = container(name.wrapping(text::Wrapping::None)).width(Fill).clip(true);
            // Quem tocou o último, para se saber de onde veio.
            let last = self.hubs.jingles.last.filter(|(id, _)| *id == sound.id);
            let by = last.and_then(|(_, by)| live.state.members.iter().find(|it| it.key == by));
            let by = by.map(|by| caption(shorten(&by.name, 12)));
            button(row![icon, name].push(by).spacing(10).align_y(Center))
                .kind(Kind::Secondary)
                .padding([9, 12])
                .width(Fill)
                .on_press(extra(ExtraMessage::PlaySound(sound.id)))
                .into()
        });
        let list: Element<'a, Message> = if live.state.sounds.is_empty() {
            container(quiet(t.sounds_empty)).center(Fill).into()
        } else {
            scroll(container(column(rows).spacing(6)).padding(12))
        };
        let volume = super::widgets::volume(
            t.sounds_volume,
            u16::from(self.home.group_volume),
            100,
            |percent| extra(ExtraMessage::SoundsVolume(u8::try_from(percent).unwrap_or(100))),
        );
        let content = column![
            head,
            line(),
            container(list).height(Fill),
            line(),
            container(volume).padding([10, 14])
        ];
        container(content).width(SOUNDS).height(Fill).clip(true).style(theme::block).into()
    }
}
