//! Registro das conversas, denúncia, bloqueio e termos de uso.

use bandolargo_i18n::Texts;
use bandolargo_network::PublicKey;
use iced::widget::{column, container, mouse_area, opaque, responsive, row, scrollable, text};
use iced::{Center, Element, Fill, Padding};

use super::icons::{self, Icon};
use super::reach::toggle;
use super::theme::{self, Kind};
use super::widgets::{action, caption, card, field, footer, quiet, select, shorten, small, title};
use super::{fonts, preferences};
use crate::app::Message;
use crate::journal::{CallLog, Who};

/// Onde estão os textos completos.
const TERMS: &str = "https://github.com/gabrielmaierbr/BandoLargo/blob/main/TERMS.md";
const POLICY: &str = "https://github.com/gabrielmaierbr/BandoLargo/blob/main/PRIVACY.md";
/// Conversas à mostra na página. O registro guarda todas.
const MOST: usize = 60;

#[derive(Debug, Clone)]
pub enum SafetyMessage {
    /// O registro foi lido.
    Read(Vec<CallLog>),
    /// Pergunta antes de apagar, ou desiste.
    AskErase(bool),
    Erase,
    OpenFolder,
    /// Prepara uma denúncia desta chamada, contra esta pessoa se já se sabe quem.
    Report(u64, Option<Who>),
    /// O registro foi lido para a denúncia.
    Prepared(Option<Box<CallLog>>, Option<Who>),
    About(Who),
    AlsoBlock(bool),
    Save,
    Saved(Option<bool>),
    Cancel,
    Unblock(PublicKey),
    AcceptTerms,
    RefuseTerms,
}

const fn send(message: SafetyMessage) -> Message {
    Message::Safety(message)
}

/// Uma denúncia sendo preparada.
#[derive(Debug, Clone)]
pub struct Draft {
    pub log: CallLog,
    pub about: Who,
    pub blocks: bool,
}

/// Pessoa em uma lista de escolha.
#[derive(Debug, Clone)]
struct Choice(Who);

impl PartialEq for Choice {
    fn eq(&self, other: &Self) -> bool {
        self.0.is(&other.0)
    }
}

impl std::fmt::Display for Choice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0.name)?;
        match self.0.key {
            Some(key) => write!(f, " ({})", bandolargo_network::code(key)),
            None => Ok(()),
        }
    }
}

/// O que a aba Privacidade precisa saber.
#[derive(Debug, Clone, Copy)]
pub struct Safety<'a> {
    /// `None` enquanto o registro está sendo lido.
    pub calls: Option<&'a [CallLog]>,
    pub erasing: bool,
    /// Chave e último nome.
    pub blocked: &'a [(PublicKey, String)],
}

impl<'a> Safety<'a> {
    pub fn cards(self, t: &'a Texts) -> [Vec<Element<'a, Message>>; 2] {
        [vec![self.record(t)], vec![self.blocked(t), documents(t), your_data(t)]]
    }

    fn record(self, t: &'a Texts) -> Element<'a, Message> {
        let s = &t.safety;
        let head = heading(s.record, s.record_text);
        let has_any = self.calls.is_some_and(|calls| !calls.is_empty());
        let content = match self.calls {
            None => column![quiet(s.record_reading)],
            Some([]) => column![quiet(s.record_none)],
            Some(calls) => {
                let rows = calls.iter().take(MOST).map(|log| line(t, log));
                column(rows).spacing(10)
            }
        };
        let erase = if self.erasing {
            let buttons = footer(
                small(t.actions.cancel, Kind::Secondary, theme::MEDIUM)
                    .on_press(send(SafetyMessage::AskErase(false))),
                small(s.record_erase, Kind::Danger, theme::MEDIUM)
                    .on_press(send(SafetyMessage::Erase)),
            );
            column![caption(s.record_erase_text).style(theme::tinted(|c| c.warning)), buttons]
                .spacing(8)
        } else {
            let ask = has_any.then(|| {
                small(s.record_erase, Kind::Secondary, theme::MEDIUM)
                    .on_press(send(SafetyMessage::AskErase(true)))
            });
            column![].push(ask)
        };
        card(column![head, content, erase].spacing(16)).width(Fill).into()
    }

    fn blocked(self, t: &'a Texts) -> Element<'a, Message> {
        let s = &t.safety;
        let content = if self.blocked.is_empty() {
            column![quiet(s.blocked_none)]
        } else {
            let rows = self.blocked.iter().map(|(key, name)| {
                let who = column![
                    text(shorten(name, 32)).size(14).font(fonts::SEMIBOLD),
                    caption((t.room.their_code)(&bandolargo_network::code(*key)))
                ];
                let unblock = small(s.unblock, Kind::Secondary, theme::MEDIUM)
                    .on_press(send(SafetyMessage::Unblock(*key)));
                row![who.width(Fill), unblock].spacing(12).align_y(Center).into()
            });
            column(rows).spacing(10)
        };
        card(column![heading(s.blocked, s.blocked_text), content].spacing(16)).width(Fill).into()
    }
}

fn heading<'a>(name: &'a str, words: &'a str) -> Element<'a, Message> {
    column![text(name).size(14).font(fonts::BOLD), caption(words)].spacing(4).into()
}

/// Uma conversa guardada, com o botão que prepara a denúncia.
fn line<'a>(t: &'a Texts, log: &'a CallLog) -> Element<'a, Message> {
    let s = &t.safety;
    let names: Vec<_> = log.others().iter().map(|who| shorten(&who.name, 16)).collect();
    let when = bandolargo_window::local_moment(log.call / 1000).map_or_else(String::new, |it| {
        format!("{:04}-{:02}-{:02} {:02}:{:02}", it.year, it.month, it.day, it.hour, it.minute)
    });
    let count = (s.messages)(&log.messages().to_string());
    let words = column![
        text(shorten(&log.room, 36)).size(14).font(fonts::SEMIBOLD),
        caption(format!("{when} · {count}")),
        caption(names.join(", ")),
    ];
    let report = small(s.report, Kind::Secondary, theme::MEDIUM)
        .on_press(send(SafetyMessage::Report(log.call, None)));
    row![words.spacing(2).width(Fill), report].spacing(12).align_y(Center).into()
}

fn documents(t: &Texts) -> Element<'_, Message> {
    let s = &t.safety;
    let link = |label, page| {
        small(label, Kind::Secondary, 0.0).width(Fill).on_press(Message::OpenPage(page))
    };
    let buttons = column![
        row![link(s.terms, TERMS), link(s.policy, POLICY)].spacing(8),
        link(s.contact, preferences::TROUBLE),
    ];
    let content = column![heading(s.documents, s.documents_text), buttons.spacing(8)];
    card(content.spacing(16)).width(Fill).into()
}

fn your_data(t: &Texts) -> Element<'_, Message> {
    let s = &t.safety;
    let open = small(s.open_folder, Kind::Secondary, theme::MEDIUM)
        .on_press(send(SafetyMessage::OpenFolder));
    let words = container(heading(s.your_data, s.your_data_text)).width(Fill);
    card(row![words, open].spacing(16).align_y(Center)).width(Fill).into()
}

/// O que os botões, o espaço em volta e as margens ocupam de uma janela por cima de tudo.
const REST: f32 = 130.0;

/// Janela por cima de tudo. Onde não cabe, o texto rola e os botões continuam à vista.
fn dialog<'a>(
    width: f32,
    content: impl Fn() -> Element<'a, Message> + 'a,
    buttons: impl Fn() -> Element<'a, Message> + 'a,
) -> Element<'a, Message> {
    let view = responsive(move |space| {
        // O espaço à direita é da barra de rolagem.
        let content = container(content()).padding(Padding::ZERO.right(14));
        let body = scrollable(content).style(theme::scroll);
        let body = container(body).max_height((space.height - REST).max(80.0));
        let dialog = opaque(card(column![body, buttons()].spacing(16)).max_width(width));
        container(dialog).center(Fill).into()
    });
    container(view).padding(8).style(theme::veil).into()
}

pub fn report<'a>(t: &'a Texts, draft: &'a Draft) -> Element<'a, Message> {
    let s = &t.safety;
    let content = move || {
        let people: Vec<_> = draft.log.others().into_iter().map(Choice).collect();
        let who = select(people, Some(Choice(draft.about.clone())), |choice: Choice| {
            send(SafetyMessage::About(choice.0))
        });
        let block = iced::widget::checkbox(draft.blocks)
            .label(s.report_block)
            .on_toggle_maybe(draft.about.key.map(|_| |on| send(SafetyMessage::AlsoBlock(on))))
            .style(theme::check)
            .text_size(14)
            .spacing(10)
            .size(18);
        let block = toggle(block, send(SafetyMessage::AlsoBlock(!draft.blocks)));
        column![
            title(s.report_title),
            quiet(s.report_text),
            field(s.report_who, who),
            caption(s.report_includes),
            heading(s.report_where, s.report_where_text),
            caption(s.report_careful).style(theme::tinted(|c| c.warning)),
            block,
        ]
        .spacing(14)
        .into()
    };
    let buttons = move || {
        footer(
            action(t.actions.cancel, Kind::Secondary, theme::MEDIUM)
                .on_press(send(SafetyMessage::Cancel)),
            action(s.report_save, Kind::Primary, theme::LARGE).on_press(send(SafetyMessage::Save)),
        )
    };
    let view = dialog(560.0, content, buttons);
    opaque(mouse_area(view).on_press(send(SafetyMessage::Cancel)))
}

/// Antes do primeiro uso, e quando os termos mudam.
pub fn terms(t: &Texts, dark: bool) -> Element<'_, Message> {
    let s = &t.safety;
    let content = move || {
        let points = [s.terms_crime, s.terms_record, s.terms_direct, s.terms_age].map(|words| {
            let dot = icons::icon(Icon::Check, 16.0, |c| c.accent);
            row![dot, text(words).size(14).width(Fill)].spacing(10).into()
        });
        let link = |label, page| {
            small(label, Kind::Secondary, theme::LARGE).on_press(Message::OpenPage(page))
        };
        let head =
            row![icons::symbol(dark, 48.0), title(s.terms_title)].spacing(14).align_y(Center);
        column![
            head,
            quiet(s.terms_intro),
            column(points).spacing(10),
            row![link(s.terms, TERMS), link(s.policy, POLICY)].spacing(8),
        ]
        .spacing(16)
        .into()
    };
    let buttons = move || {
        footer(
            action(s.leave, Kind::Secondary, theme::MEDIUM)
                .on_press(send(SafetyMessage::RefuseTerms)),
            action(s.accept, Kind::Primary, theme::LARGE)
                .on_press(send(SafetyMessage::AcceptTerms)),
        )
    };
    opaque(dialog(560.0, content, buttons))
}
