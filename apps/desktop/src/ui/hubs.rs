//! Páginas dos servidores de grupo: criar, entrar, conversar e gerenciar.

use iced::widget::image::Handle;
use iced::widget::{column, container, mouse_area, row, scrollable, space, text};
use iced::{Center, Element, Fill, Padding};
use nekoyobu_hub::{
    Access, Channel, Doing, Grade, Invitation, Member, Mode, Mood, Phase, Power, Refusal, Role,
    Said, Sign, VoiceChannel,
};
use nekoyobu_i18n::Texts;
use nekoyobu_network::{FileId, PublicKey, Way, code};
use nekoyobu_storage::SavedServer;

use super::button::{Button, button, mark};
use super::call::hinted;
use super::carry as seats;
use super::chat::ChatView;
use super::dialog;
use super::files::size;
use super::frame::CONTROLS;
use super::friends::FriendsMessage;
use super::home::Home;
use super::icons::Icon;
use super::loader::loader;
use super::menu::{self, Item, Target, Wish};
use super::motion::{enter, fold, glide, slide};
use super::peek::{Whom, peek};
use super::reach::toggle;
use super::shell::{GAP, Shell, block, line};
use super::stage::{Status, voice_of};
use super::theme::{self, Kind, Pick, Voice};
use super::widgets::{
    action, avatar, caption, card, field, footer, input, option, quiet, scroll, select, shorten,
    small, title,
};
use super::{fonts, hint};
use crate::app::{
    Broken, Editing, Hosted, HubDialog, HubLive, HubMessage, HubPage, Hubs, Message, MoreMessage,
    ProfileMessage, passing, read_place, to_other,
};
use crate::chat::ChatMessage;
use crate::emoji::flat;
use crate::friends::Other;
use crate::mention;
use crate::people::is_silenced;
use crate::portraits::{Portraits, Shape};

const PEOPLE: f32 = super::friends::PANEL;
/// Os três botões da janela, e a margem da barra do topo ao lado deles.
const CONTROLS_AT_MOST: f32 = 138.0;
const BAR_MARGIN: f32 = 16.0;
/// Gerenciar, do começo da lista de membros até os botões da janela.
const MANAGE: f32 = PEOPLE + GAP - BAR_MARGIN - CONTROLS_AT_MOST;
/// O gato, enquanto o servidor não responde.
const LOADER: f32 = 104.0;
const FACE: f32 = 34.0;
/// O máximo que uma imagem ocupa da conversa.
const WIDE: f32 = 400.0;
/// Quanto antes de aparecer uma imagem começa a vir.
const AHEAD: f32 = 300.0;
/// Altura que os anexos ocupam antes de enviar.
const ATTACHED: f32 = 190.0;
/// Abaixo desta largura, a lista de gente fica só em Gerenciar.
const ROOMY: f32 = 1104.0;
/// Cada página de cada servidor surge ao ser aberta. As outras telas usam os números menores.
const PAGES: u64 = 1000;
/// Em Gerenciar, a coluna sobre o servidor, e o mínimo de cada coluna ao lado dela.
const ABOUT: f32 = 330.0;
const NARROW: f32 = 380.0;
const SAVE: f32 = 84.0;

#[derive(Clone, Copy)]
pub struct HubView<'a> {
    pub t: &'a Texts,
    pub hubs: &'a Hubs,
    pub servers: &'a [SavedServer],
    pub me: Option<PublicKey>,
    pub portraits: &'a Portraits,
    pub home: Home<'a>,
}

pub const fn send(message: HubMessage) -> Message {
    Message::Hub(message)
}

/// Quantas marcas há por ler.
fn marked<'a>(count: usize) -> Element<'a, Message> {
    let count = if count > 9 { "9+".to_owned() } else { format!("@{count}") };
    super::widgets::tally(count)
}

/// Quanto tempo cada canal guarda.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Keep(Option<u32>, String);

impl std::fmt::Display for Keep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}

/// Continua o que `first` começou: a mesma pessoa, para os mesmos, logo depois.
fn goes_with(said: &Said, first: &Said) -> bool {
    let gap = said.post.at.saturating_sub(first.post.at) / 1000;
    let is_same = (said.author, said.whose) == (first.author, first.whose);
    is_same && said.post.reply.is_none() && gap <= crate::chat::TOGETHER
}

/// Data e hora, no fuso daqui.
pub fn when(at: u64) -> String {
    nekoyobu_window::local_moment(at / 1000).map_or_else(String::new, |it| {
        format!("{:02}/{:02}/{} {:02}:{:02}", it.day, it.month, it.year, it.hour, it.minute)
    })
}

/// A partir desta, o servidor aceita passar a posse.
const GIVES: [u32; 3] = [0, 12, 1];
/// E desta, os canais de voz e as fotos.
const SPEAKS: [u32; 3] = [0, 12, 2];

/// E desta, levar alguém a outro canal de voz.
const CARRIES: [u32; 3] = [0, 15, 2];
/// E desta, tirar alguém do canal de voz.
const EXPELS: [u32; 3] = [0, 16, 0];
/// E desta, aparecer ausente, ocupado ou invisível.
const MOODS: [u32; 3] = [0, 16, 1];
/// E desta, mudar uma mensagem já escrita.
pub const EDITS: [u32; 3] = [0, 15, 3];
/// E desta, o efeito em volta da foto.
pub const EFFECTS: [u32; 3] = [0, 23, 0];
/// E desta, contar o que falta ler.
pub const COUNTS: [u32; 3] = [0, 23, 0];
/// E desta, as imagens largas, e a administração também muda a do servidor.
const SIGNS: [u32; 3] = [0, 15, 4];
/// Largura da lista de canais, para a altura da imagem do alto.
const CHANNELS: f32 = 196.0;
/// Altura de um canal com imagem.
const STRIP: f32 = 54.0;
/// Do botão em volta da imagem: a cor de quem está escolhido aparece aí.
const EDGE: f32 = 2.0;
/// Canais na lista de Mover para. Aos outros, arrastando.
const MOST_CARRY: usize = 14;

/// E desta, os cargos.
fn has_grades(running: &str) -> bool {
    version(running) >= [0, 12, 5]
}

/// E desta, a prévia dos links.
pub fn has_previews(running: &str) -> bool {
    version(running) >= [0, 12, 3]
}

pub fn has_faces(running: &str) -> bool {
    version(running) >= SPEAKS
}

/// E desta, a imagem larga do perfil.
pub fn has_banners(running: &str) -> bool {
    version(running) >= [0, 13, 6]
}

/// E desta, as imagens largas dele e dos canais.
pub fn has_signs(running: &str) -> bool {
    version(running) >= SIGNS
}

/// E desta, levar alguém a outro canal sem parar o que ela mostra.
pub fn carries_live(running: &str) -> bool {
    version(running) >= [0, 15, 4]
}

/// Um canal na lista, sem imagem.
fn plain<'a>(line: iced::widget::Row<'a, Message>, is_chosen: bool) -> Button<'a, Message> {
    button(container(line).center_y(Fill))
        .kind(if is_chosen { Kind::Selected } else { Kind::Quiet })
        .padding([0, 10])
        .width(Fill)
        .height(theme::CONTROL_SMALL)
}

/// A marca de que dá para arrastar.
fn grip<'a>(is_free: bool) -> Option<Element<'a, Message>> {
    is_free.then(|| super::icons::icon(Icon::Grip, 14.0, |c| c.muted).into())
}

pub fn version(text: &str) -> [u32; 3] {
    let mut parts = text.split('.').map(|part| part.parse().unwrap_or(0));
    [(); 3].map(|()| parts.next().unwrap_or(0))
}

/// Os cargos de uma pessoa, na ordem em que foram criados.
fn grades_of<'a>(live: &'a HubLive, member: &'a Member) -> impl Iterator<Item = &'a Grade> {
    live.state.grades.iter().filter(|grade| member.grades.contains(&grade.id))
}

/// Quem cuida, cada cargo que pediu um lugar só dele, os outros, e por fim quem está fora, sempre em
/// ordem alfabética. Cada
/// pessoa aparece uma vez, com o lugar dela na lista do servidor.
pub fn grouped<'a>(
    t: &'a Texts,
    members: &'a [Member],
    grades: &'a [Grade],
) -> Vec<(&'a str, Vec<(usize, &'a Member)>)> {
    let mut all: Vec<_> = members.iter().enumerate().collect();
    all.sort_by_cached_key(|(_, member)| flat(&member.name));
    let (mut here, away): (Vec<_>, Vec<_>) = all.into_iter().partition(|(_, it)| it.online);
    let mut take = |is_in: &dyn Fn(&Member) -> bool| -> Vec<_> {
        here.extract_if(.., |(_, member)| is_in(member)).collect()
    };
    let mut groups = vec![(t.hub.staff, take(&|member| member.role >= Role::Admin))];
    for grade in grades.iter().filter(|grade| grade.apart == Some(true)) {
        groups.push((&grade.name, take(&|member| member.grades.contains(&grade.id))));
    }
    groups.push((t.moods.online, take(&|_| true)));
    groups.push((t.friends.offline, away));
    groups.retain(|(_, all)| !all.is_empty());
    groups
}

/// Põe ou tira.
fn toggled(all: &[i64], id: i64) -> Vec<i64> {
    let mut next: Vec<_> = all.iter().copied().filter(|it| *it != id).collect();
    next.extend((next.len() == all.len()).then_some(id));
    next
}

/// Escolhas lado a lado, que passam para a linha de baixo quando não cabem.
pub fn chips<'a, T: AsRef<str>>(
    all: impl IntoIterator<Item = (T, bool, HubMessage)>,
) -> Element<'a, Message> {
    let all = all.into_iter().map(|(label, is_on, message)| {
        let label = text(shorten(label.as_ref(), 24)).size(12).font(fonts::SEMIBOLD);
        button(container(label.wrapping(text::Wrapping::None)).center_y(Fill))
            .kind(if is_on { Kind::Selected } else { Kind::Secondary })
            .padding([0, 12])
            .height(theme::CONTROL_SMALL)
            .on_press(send(message))
            .into()
    });
    row(all).spacing(6).wrap().vertical_spacing(6).into()
}

/// Um canal de atendimento ou de avisos.
pub fn mode_mark<'a>(mode: Option<Mode>, size: f32) -> Option<Element<'a, Message>> {
    let icon = match mode? {
        Mode::Tickets => Icon::Inbox,
        Mode::Notices => Icon::Megaphone,
        Mode::Open | Mode::Other => return None,
    };
    Some(super::icons::icon(icon, size, |c| c.secondary).into())
}

/// Ao lado do nome de um bot.
pub fn bot_tag<'a>(t: &'a Texts, is_bot: bool) -> Option<Element<'a, Message>> {
    let words = text(t.hub.bot).size(10).font(fonts::BOLD);
    let tag = container(words).padding([1, 5]).style(theme::badge(|c| c.info));
    is_bot.then(|| tag.into())
}

/// Só alguns veem este canal.
fn lock<'a>(
    access: Option<&Access>,
    circle: Option<&Vec<PublicKey>>,
    locked: Option<bool>,
) -> Option<Element<'a, Message>> {
    let is_closed = access.is_some_and(|access| *access != Access::Everyone);
    // Falta eu digitar o PIN.
    let color: Pick = if locked == Some(true) { |c| c.warning } else { |c| c.secondary };
    let has_door = is_closed || circle.is_some() || locked.is_some();
    has_door.then(|| super::icons::icon(Icon::Lock, 11.0, color).into())
}

/// Avisa quando as imagens desta mensagem estão chegando à vista.
fn seen<'a>(
    content: Element<'a, Message>,
    key: PublicKey,
    ids: Vec<FileId>,
) -> Element<'a, Message> {
    ids.into_iter().fold(content, |content, id| {
        iced::widget::sensor(content)
            .key(id.number)
            .anticipate(AHEAD)
            .on_show(move |_| send(HubMessage::Seen(key, id)))
            .into()
    })
}

const fn profile_of(key: PublicKey) -> Message {
    Message::Profile(ProfileMessage::Open(key))
}

/// Clicar abre a prévia do perfil desta pessoa.
fn known_by<'a>(who: impl Into<Element<'a, Message>>, key: PublicKey) -> Element<'a, Message> {
    let who = mouse_area(who).on_press(profile_of(key));
    peek(who.interaction(iced::mouse::Interaction::Pointer), Whom::Key(key))
}

pub fn tool<'a>(icon: Icon, kind: Kind) -> Button<'a, Message> {
    button(iced::widget::center(mark(icon, 16.0)))
        .kind(kind)
        .padding(0)
        .width(theme::CONTROL_SMALL)
        .height(theme::CONTROL_SMALL)
}

/// Como está a ligação. `None` quando está tudo bem.
pub fn status<'a>(
    t: &'a Texts,
    saved: &SavedServer,
    live: Option<&HubLive>,
) -> Option<(&'a str, Pick)> {
    let (t, unlinked) = (&t.hub, t.profiles.unlinked);
    if saved.address.is_empty() {
        return Some((t.no_address, |c| c.warning));
    }
    match live.and_then(|live| live.broken) {
        Some(Broken::Missing) => return Some((t.folder_missing, |c| c.danger)),
        Some(Broken::Failed) => return Some((t.host_failed, |c| c.danger)),
        None => {}
    }
    let phase = live.map_or(Phase::Connecting, |live| live.state.phase);
    let is_away = matches!(phase, Phase::Connecting | Phase::Lost);
    if let Some(way) = live.and_then(|live| live.way).filter(|_| is_away) {
        return Some(match way {
            Way::Connecting | Way::Open => (t.connecting, |c| c.secondary),
            Way::Waiting => (t.waiting, |c| c.warning),
            Way::Refused => (t.refused, |c| c.danger),
            Way::Absent => (t.absent, |c| c.warning),
            Way::NoPath => (t.no_way, |c| c.warning),
            Way::Offline => (t.offline, |c| c.warning),
        });
    }
    if phase == Phase::Connecting && saved.here {
        return Some((t.hosting, |c| c.secondary));
    }
    if phase == Phase::Connecting && live.is_some_and(|live| live.state.is_silent) {
        return Some((t.nobody, |c| c.warning));
    }
    Some(match live.map_or(Phase::Connecting, |live| live.state.phase) {
        Phase::Open => return None,
        Phase::Connecting => (t.connecting, |c| c.secondary),
        Phase::Waiting => (t.waiting, |c| c.warning),
        Phase::Guarded => (t.new_device, |c| c.warning),
        Phase::Lost => (t.lost, |c| c.warning),
        Phase::Unlinked => (unlinked, |c| c.danger),
        // Some em um instante: a tela volta à escolha dos perfis.
        Phase::Elsewhere => (t.connecting, |c| c.warning),
        Phase::Refused(Refusal::No) => (t.refused, |c| c.danger),
        Phase::Refused(Refusal::Banned) => (t.banned, |c| c.danger),
        Phase::Refused(Refusal::Version) => (t.outdated, |c| c.danger),
        Phase::Changed => (t.changed, |c| c.danger),
    })
}

/// Foi criado aqui e nunca funcionou em lugar nenhum: dá para hospedar sem haver dois iguais.
fn can_host(saved: &SavedServer, live: &HubLive) -> bool {
    let is_new = saved.address.is_empty() || saved.seen.is_empty();
    !saved.setup.is_empty() && !saved.here && is_new && live.state.phase != Phase::Open
}

/// Um canal de texto na lista.
pub fn text_room<'a>(
    view: HubView<'a>,
    (index, saved, live): (usize, &'a SavedServer, &'a HubLive),
    channel: &'a Channel,
    is_free: bool,
) -> Element<'a, Message> {
    // Com a chamada ocupando a tela, ou em Gerenciar, a conversa não está à vista.
    let is_covered = view.home.mini.is_some_and(|mini| mini.is_large)
        || matches!(view.hubs.page, Some(HubPage::Manage(_)));
    let is_shown = live.channel == Some(channel.id) && live.state.found.is_none() && !is_covered;
    let waiting = if is_shown { 0 } else { view.unread_in(saved, live, channel) };
    let is_quiet = saved.quiet.contains_key(&channel.id.to_string());
    let marks = if is_shown { 0 } else { view.marks(saved, live, channel.id) };
    let font = if waiting > 0 { fonts::BOLD } else { fonts::MEDIUM };
    let name = text(format!("# {}", shorten(&channel.name, 20))).size(13).font(font);
    let lock = lock(channel.access.as_ref(), channel.circle.as_ref(), channel.locked);
    let mode = mode_mark(channel.mode, 12.0);
    // Marcado, vale a marca: é o que mais importa saber.
    let count = if marks > 0 { Some(marked(marks)) } else { super::widgets::count(waiting) };
    let hushed = is_quiet.then(|| super::icons::icon(Icon::BellOff, 13.0, |c| c.secondary));
    let line = row![].push(grip(is_free));
    let line = line.push(name.wrapping(text::Wrapping::None).width(Fill));
    let line = line.push(mode).push(lock).push(hushed).push(count).spacing(6);
    let of = Sign::Text(channel.id);
    let row = view.entry(live, of, line.align_y(Center), is_shown);
    let row = row.on_press(send(HubMessage::OpenChannel(index, channel.id)));
    menu::spot(row, Target::Channel(index, of))
}

impl<'a> HubView<'a> {
    pub fn view(self, page: HubPage) -> Element<'a, Message> {
        let index = match page {
            HubPage::Talk(index) | HubPage::Manage(index) => Some(index),
        };
        let found = index
            .and_then(|index| Some((index, self.servers.get(index)?, self.hubs.lives.get(index)?)));
        let screen = iced::widget::responsive(move |size| {
            let is_talk = matches!(page, HubPage::Talk(_));
            let home = self.home;
            let roomy = if is_talk { 0.0 } else { ROOMY };
            let shell = Shell { home, server: index, roomy, is_start: false };
            match found {
                Some((index, saved, live)) if is_talk => {
                    let head = self.talk_head(index, saved, live, size.width >= ROOMY);
                    let talk = self.talk(live, saved, size.width);
                    shell.around(size, head, enter(PAGES + 2 * index as u64, talk))
                }
                Some((index, saved, live)) => {
                    let to = (!saved.address.is_empty()).then_some(HubPage::Talk(index));
                    let head = row![self.back(to), title(&saved.name)].spacing(10);
                    let manage = self.manage(index, saved, live);
                    let manage = enter(PAGES + 1 + 2 * index as u64, manage);
                    shell.around(size, head.align_y(Center), manage)
                }
                None => {
                    let content = quiet(self.t.hub.connecting);
                    let content = container(card(content).max_width(560).width(Fill));
                    shell.around(size, title(self.t.hub.title), content.padding(24).center(Fill))
                }
            }
        });
        screen.into()
    }

    /// No meio da tela, por cima de onde a pessoa estiver.
    pub fn dialog(self, dialog: HubDialog, frost: Option<&Handle>) -> Element<'a, Message> {
        let content = match dialog {
            HubDialog::Create => self.create(),
            HubDialog::Enter => self.enter(),
            HubDialog::Host => self.host_folder(),
            HubDialog::Ban(index, key) => self.confirm_ban(index, key),
            HubDialog::Delete(id) => self.confirm_delete(id),
            HubDialog::Edits(id) => self.edits(id),
            HubDialog::CarryLive(index, key, channel) => self.ask_carry(index, key, channel),
            HubDialog::Guard => self.guard_dialog(),
            HubDialog::Log => self.log(),
            HubDialog::Pins => self.pins(),
            HubDialog::Poll => self.new_poll(),
            HubDialog::Backup => self.backup(),
            HubDialog::Restore => self.restore(),
            HubDialog::Report(id) => self.report(id),
            HubDialog::Pin(index, of) => self.pin_dialog(index, of),
            HubDialog::Circle(of) => self.circle_dialog(of),
            HubDialog::Invite => self.invite_dialog(),
            HubDialog::Bot => self.bot_dialog(),
            HubDialog::Nick(index, key) => self.nick_dialog(index, key),
            HubDialog::Leave(index) => self.confirm_leave(index),
            HubDialog::Switch => self.confirm_switch(),
        };
        let is_wide = matches!(
            dialog,
            HubDialog::Log | HubDialog::Pins | HubDialog::Report(_) | HubDialog::Backup
        );
        let width = if is_wide { 620 } else { 480 };
        dialog::over(frost, card(content).max_width(width), Some(send(HubMessage::Open(None))))
    }

    fn back(self, to: Option<HubPage>) -> Button<'a, Message> {
        tool(Icon::Back, Kind::Quiet).on_press(send(HubMessage::Go(to)))
    }

    pub fn cancel(self) -> Button<'a, Message> {
        action(self.t.actions.cancel, Kind::Secondary, theme::MEDIUM)
            .on_press(send(HubMessage::Open(None)))
    }

    fn create(self) -> Element<'a, Message> {
        let t = &self.t.hub;
        let ready = (!self.hubs.name.trim().is_empty()).then_some(send(HubMessage::Create));
        let name = input(t.name, &self.hubs.name, |name| send(HubMessage::Name(name)))
            .on_submit_maybe(ready.clone());
        let create = action(t.create, Kind::Primary, theme::LARGE).on_press_maybe(ready);
        let restore = small(t.restore, Kind::Secondary, 0.0).width(Fill);
        let restore = restore.on_press(send(HubMessage::Open(Some(HubDialog::Restore))));
        column![title(t.create), field(t.name, name), restore, footer(self.cancel(), create)]
            .spacing(20)
            .into()
    }

    /// Antes de hospedar, ou para mudar de lugar o que já está aqui.
    fn host_folder(self) -> Element<'a, Message> {
        let t = &self.t.hub;
        let folder = self.hubs.folder.as_ref();
        let place = folder.map(|folder| folder.display().to_string()).unwrap_or_default();
        let place = text(place).size(13).wrapping(text::Wrapping::WordOrGlyph);
        let place = container(place).padding(12).width(Fill).style(theme::inset);
        let choose = small(t.choose_folder, Kind::Secondary, 0.0).width(Fill);
        let choose = choose.on_press(send(HubMessage::ChooseFolder));
        let ready = action(t.use_folder, Kind::Primary, theme::LARGE)
            .on_press_maybe(folder.map(|_| send(HubMessage::Host)));
        let fields = column![place, choose, caption(t.folder_note)].spacing(10);
        column![title(t.host_where), fields, footer(self.cancel(), ready)].spacing(20).into()
    }

    fn enter(self) -> Element<'a, Message> {
        let t = &self.t.hub;
        let (place, _) = Invitation::split(&self.hubs.address);
        let ready = read_place(place).map(|_| send(HubMessage::Enter));
        let address = input(t.ask_host, &self.hubs.address, |it| send(HubMessage::Address(it)))
            .on_submit_maybe(ready.clone());
        // Quase ninguém tem um: é só de quem ligou o servidor em outra máquina, na primeira vez.
        let asks = self.hubs.asks_code;
        let check = iced::widget::checkbox(asks)
            .label(t.i_host)
            .on_toggle(|on| send(HubMessage::AskCode(on)))
            .style(theme::check)
            .text_size(13)
            .spacing(10)
            .size(18);
        let check = toggle(check, send(HubMessage::AskCode(!asks)));
        let code = asks.then(|| {
            let code = input(t.code_hint, &self.hubs.code, |code| send(HubMessage::Code(code)))
                .on_submit_maybe(ready.clone());
            field(t.code, code)
        });
        let enter = action(t.enter, Kind::Primary, theme::LARGE).on_press_maybe(ready);
        let fields = column![field(t.address_hint, address), check].push(code).spacing(14);
        column![title(t.join), fields, footer(self.cancel(), enter)].spacing(20).into()
    }

    /// Banir tira a pessoa na hora: pergunta antes.
    fn confirm_leave(self, index: usize) -> Element<'a, Message> {
        let t = &self.t.hub;
        let name = self.servers.get(index).map_or_else(String::new, |it| shorten(&it.name, 30));
        let is_guest = self.hubs.lives.get(index).is_some_and(HubLive::is_guest);
        let (ask, label) = if is_guest { (t.leave_ask, t.leave) } else { (t.remove_ask, t.remove) };
        let ask = text(ask(&name)).size(18).font(fonts::BOLD);
        let leave = action(label, Kind::Danger, theme::LARGE);
        let leave = leave.on_press(send(HubMessage::LeaveFrom(index)));
        column![ask, footer(self.cancel(), leave)].spacing(20).into()
    }

    /// Uma chamada de cada vez.
    fn confirm_switch(self) -> Element<'a, Message> {
        let t = &self.t.hub;
        let place = self.hubs.going.as_ref().and_then(|going| going.name.as_ref());
        let ask =
            place.map_or_else(|| t.switch_ask.to_owned(), |name| (t.switch_to)(&shorten(name, 28)));
        let here = self.home.mini.map(|mini| (t.switch_text)(&shorten(mini.room, 28)));
        let go = action(t.switch_yes, Kind::Primary, theme::LARGE);
        let go = go.on_press(send(HubMessage::Switch));
        let words = column![text(ask).size(18).font(fonts::BOLD)];
        let words =
            words.push(here.map(|it| text(it).size(14).style(theme::tinted(|c| c.secondary))));
        column![words.spacing(6), footer(self.cancel(), go)].spacing(20).into()
    }

    /// No botão direito sobre um servidor da lista.
    pub fn server_menu(self, index: usize) -> Option<(String, Vec<Item<'a>>)> {
        let (t, saved) = (&self.t.hub, self.servers.get(index)?);
        let live = self.hubs.lives.get(index);
        let mut items = vec![if saved.is_all_quiet() {
            Item::Action(t.unquiet_server, send(HubMessage::QuietServer(index, None)))
        } else {
            Item::More(t.quiet_server, Target::QuietServer(index))
        }];
        let open = live.filter(|live| live.state.phase == Phase::Open);
        if let Some((live, me)) = open.zip(self.me) {
            let nick = HubMessage::More(MoreMessage::Nick(index, me));
            let nick = if live.state.is_newest { nick } else { HubMessage::TooOld };
            items.push(Item::Action(t.nick_edit, send(nick)));
        }
        let ask = send(HubMessage::Open(Some(HubDialog::Leave(index))));
        if live.is_some_and(HubLive::is_guest) {
            items.push(Item::Danger(t.leave, ask));
        } else if !saved.here {
            items.push(Item::Danger(t.remove, ask));
        }
        Some((shorten(&saved.name, 24), items))
    }

    fn confirm_ban(self, index: usize, key: PublicKey) -> Element<'a, Message> {
        let t = &self.t.hub;
        let members = self.hubs.lives.get(index).map(|live| &live.state.members);
        let member = members.and_then(|all| all.iter().find(|member| member.key == key));
        let name = member.map_or_else(|| code(key), |member| shorten(&member.name, 24));
        let ban = action(t.ban_here, Kind::Danger, theme::LARGE);
        let ban = ban.on_press(send(HubMessage::BanFrom(index, key)));
        let words = quiet(t.ban_text);
        let ask = text((t.ban_ask)(&name)).size(18).font(fonts::BOLD);
        column![ask, words, footer(self.cancel(), ban)].spacing(16).into()
    }

    /// Quem leva alguém que está transmitindo escolhe se a transmissão vai junto.
    fn ask_carry(self, index: usize, key: PublicKey, channel: i64) -> Element<'a, Message> {
        let t = &self.t.hub;
        let live = self.hubs.lives.get(index);
        let member = live.and_then(|it| it.state.members.iter().find(|member| member.key == key));
        let name = member.map_or_else(|| code(key), |member| shorten(&member.name, 20));
        let voice = live.and_then(|it| it.state.voices.iter().find(|voice| voice.id == channel));
        let place = voice.map(|voice| shorten(&voice.name, 20)).unwrap_or_default();
        let ask = text((t.carry_ask)(&name, &place)).size(18).font(fonts::BOLD);
        let go = |label, kind, keep| {
            let go = action(label, kind, 0.0).width(Fill);
            go.on_press(send(HubMessage::CarryWith(index, key, channel, keep)))
        };
        let choices = column![
            go(t.carry_keep, Kind::Primary, true),
            go(t.carry_stop, Kind::Secondary, false),
            self.cancel().width(Fill)
        ];
        column![ask, quiet(t.carry_live_text), choices.spacing(8)].spacing(16).into()
    }

    /// Esta mensagem, no servidor em que ela está à vista.
    pub fn found(self, id: i64) -> Option<(&'a HubLive, &'a Said)> {
        let live = self.shown()?;
        Some((live, live.said(id)?))
    }

    /// O servidor da página, ou o da chamada com a conversa ao lado.
    pub fn shown(self) -> Option<&'a HubLive> {
        let index = match self.hubs.page {
            Some(HubPage::Talk(index) | HubPage::Manage(index)) => index,
            None => self.home.voice_talk()?.0,
        };
        self.hubs.lives.get(index)
    }

    fn confirm_delete(self, id: i64) -> Element<'a, Message> {
        let t = &self.t.hub;
        let delete = action(t.delete, Kind::Danger, theme::LARGE);
        let delete = delete.on_press(send(HubMessage::Delete(id)));
        let ask = text(t.delete_ask).size(18).font(fonts::BOLD);
        let words = self.found(id).map(|(_, said)| shorten(said.text(), 160));
        let words = words.filter(|words| !words.is_empty()).map(|words| {
            let words = text(words).size(13).wrapping(text::Wrapping::WordOrGlyph);
            container(words).padding([8, 10]).width(Fill).style(theme::inset)
        });
        let content = column![ask].push(words).push(quiet(t.delete_text));
        content.push(footer(self.cancel(), delete)).spacing(16).into()
    }

    /// Os textos que uma mensagem já teve, do primeiro ao de agora.
    fn edits(self, id: i64) -> Element<'a, Message> {
        let t = &self.t.hub;
        let version = |head: String, words: &'a str| {
            let words = text(words).size(13).wrapping(text::Wrapping::WordOrGlyph);
            let words = column![caption(head), words].spacing(4);
            container(words).padding([8, 10]).width(Fill).style(theme::inset).into()
        };
        let found = self.found(id);
        let first = found.map(|(_, said)| {
            version(format!("{} · {}", t.first_version, when(said.post.at)), &said.post.text)
        });
        let edits = found.and_then(|(live, _)| live.state.edits.as_ref());
        let edits = edits.filter(|(of, _)| *of == id).map_or(&[][..], |(_, all)| all);
        let edits = edits.iter().map(|edit| version(when(edit.at), &edit.text));
        let list = column![].extend(first).extend(edits).spacing(8);
        let list = scrollable(container(list).padding(Padding::ZERO.right(12)));
        let list =
            container(glide(list.anchor_bottom().style(theme::scroll).width(Fill))).max_height(360);
        let close = action(self.t.actions.dismiss, Kind::Secondary, theme::MEDIUM);
        let close = close.on_press(send(HubMessage::Open(None)));
        let close = container(close).align_right(Fill);
        column![title(t.edits), list, close].spacing(16).into()
    }

    /// A conversa do canal de voz em que estou, ao lado da chamada.
    pub fn voice_chat(self) -> Element<'a, Message> {
        let found = self.home.voice_talk().and_then(|(index, talk, _)| {
            Some((self.servers.get(index)?, self.hubs.lives.get(index)?, talk))
        });
        let Some((saved, live, talk)) = found else { return space().into() };
        let name = text(shorten(&talk.name, 26)).size(14).font(fonts::BOLD);
        let close = button(iced::widget::center(mark(Icon::Close, 10.0)));
        let close = close.kind(Kind::Quiet).padding(0).width(30).height(30);
        let close = close.on_press(Message::ToggleSide(super::call::Side::Chat));
        let icon = super::icons::icon(Icon::Chat, 16.0, |c| c.secondary);
        let head = row![icon, name.width(Fill)].push(self.pins_button(live)).push(close);
        let head = head.spacing(10).align_y(Center);
        let head = container(head).padding(Padding::from([8, 8]).left(16));
        column![head, line(), self.messages(saved, live), line(), self.compose(live)].into()
    }

    fn talk_head(
        self,
        index: usize,
        saved: &'a SavedServer,
        live: &'a HubLive,
        has_people: bool,
    ) -> Element<'a, Message> {
        let t = &self.t.hub;
        let members = live.state.online();
        let below = match status(self.t, saved, Some(live)) {
            Some((words, color)) => caption(words).style(theme::tinted(color)),
            None => caption((t.online)(&members.to_string())),
        };
        let name = text(shorten(&saved.name, 30)).size(14).font(fonts::BOLD);
        let search = (!live.state.channels.is_empty()).then(|| {
            input(t.search, &self.hubs.search, |text| send(HubMessage::Search(text)))
                .on_submit(send(HubMessage::Find))
                .size(13)
                .padding([6, 12])
                .width(220)
        });
        let manage = super::widgets::with_icon(
            Icon::Gear,
            t.manage,
            (12.0, 6.0),
            Kind::Secondary,
            (if has_people { MANAGE } else { theme::MEDIUM }, theme::CONTROL_SMALL),
        );
        // Com a lista de membros à vista, Gerenciar começa onde ela começa, e a busca termina onde
        // a conversa termina. O Linux tem os botões da janela em outro lugar.
        let rest = CONTROLS_AT_MOST - CONTROLS;
        let rest = (has_people && rest > 0.0).then(|| space().width(rest - GAP));
        let photo = live.state.key.and_then(|key| self.portraits.of_member(key));
        let face = avatar(&saved.name, index + 1, 32.0, Voice::Quiet, photo);
        row![face, column![name, below], space::horizontal()]
            .push(search)
            .push(super::friends::toggle(
                self.t,
                self.home.friends.waiting(),
                self.hubs.friends,
                has_people,
                send(HubMessage::Friends),
            ))
            .push(manage.on_press(send(HubMessage::Go(Some(HubPage::Manage(index))))))
            .push(rest)
            .spacing(GAP)
            .align_y(Center)
            .into()
    }

    /// A conversa, e quem é do servidor.
    fn talk(self, live: &'a HubLive, saved: &'a SavedServer, width: f32) -> Element<'a, Message> {
        if live.state.channels.is_empty() {
            return block(self.waiting(saved, live, true));
        }
        let name = live.channel.and_then(|id| live.state.channel(id));
        let name = name.map(|channel| {
            let is_voice = live.state.voice_of(channel.id).is_some();
            let sound = is_voice.then(|| super::icons::icon(Icon::Sound, 15.0, |c| c.secondary));
            let mark = if is_voice { "" } else { "# " };
            let name = format!("{mark}{}", shorten(&channel.name, 40));
            let name = text(name).size(14).font(fonts::BOLD);
            let slow = channel.slow.filter(|slow| *slow > 0).map(|slow| {
                let icon = super::icons::icon(Icon::Clock, 13.0, |c| c.secondary);
                let words = caption(super::staff::span(u64::from(slow)));
                let pace = row![icon, words].spacing(5).align_y(Center);
                hint::hint(pace, self.t.hub.slow, hint::Side::Below)
            });
            let pins = self.pins_button(live);
            let mode = mode_mark(channel.mode, 14.0);
            let name =
                row![].push(sound).push(name).push(mode).push(slow).push(space::horizontal());
            let name = name.push(pins).spacing(8).align_y(Center).height(42);
            let name = container(name).padding(Padding::from([0, 10]).left(16));
            column![name, line()]
        });
        let channel = live.channel.and_then(|id| live.state.channel(id));
        let locked = channel.filter(|it| it.locked == Some(true) && live.state.found.is_none());
        let words = match locked.and_then(|it| self.pin_page(live, it.id)) {
            Some(page) => block(column![].push(name).push(page)),
            None => {
                // Trocar de canal troca só a conversa: o campo de escrever não se mexe.
                let number = live.channel.unwrap_or(0).unsigned_abs() * 2;
                let number = number + u64::from(live.state.found.is_some());
                let messages = enter(number, self.messages(saved, live));
                let words = column![].push(name).push(messages).push(line());
                block(words.push(self.compose(live)))
            }
        };
        let is_roomy = width >= ROOMY;
        let friends = self.hubs.friends.then(|| self.home.friends.view());
        if !is_roomy {
            // Sem espaço ao lado, a lista passa por cima da conversa.
            let above = friends
                .map(|it| container(iced::widget::opaque(slide(it))).align_right(Fill).into());
            let above = passing(above, || {
                let friends = self.home.friends_leave.then(|| slide(self.home.friends.view()))?;
                Some(container(friends).align_right(Fill).into())
            });
            return iced::widget::stack![words].push(above).into();
        }
        let people = friends.unwrap_or_else(|| self.people(live));
        let people = enter(u64::from(self.hubs.friends), people);
        row![words, people].spacing(GAP).into()
    }

    pub fn channels(
        self,
        index: usize,
        saved: &'a SavedServer,
        live: &'a HubLive,
    ) -> Element<'a, Message> {
        let may_move = live.state.phase == Phase::Open && live.state.can(self.me, Power::Channels);
        let can_move = self.can_arrange(live);
        let is_free = can_move && self.hubs.arranging == Some(index);
        let banner = live.state.key.and_then(|key| self.portraits.sign(key, Sign::Server));
        let banner = banner.map(|banner| {
            let picture = super::profile::banner(Some(banner), index, theme::RADIUS.into());
            let banner = container(picture).height((CHANNELS / Shape::Wide.ratio()).floor());
            container(banner).padding(Padding::ZERO.bottom(8))
        });
        let list = column![].push(banner).push(self.rooms(index, saved, live, is_free));
        let list = container(scroll(container(list).padding(10))).width(Fill).height(Fill);
        if !may_move {
            return list.into();
        }
        let list = menu::spot(list, Target::Channels(index));
        let done = is_free.then(|| {
            let done = small(self.t.hub.lock_places, Kind::Primary, 0.0).width(Fill);
            container(done.on_press(send(HubMessage::Arrange(None)))).padding(10)
        });
        column![list].push(done).into()
    }

    pub fn unread_in(self, saved: &SavedServer, live: &HubLive, channel: &Channel) -> usize {
        live.unread_in(saved, channel, (self.me, &self.home.friends.circle.quiet))
    }

    /// Quantas vezes me marcaram neste canal desde que o li.
    pub fn marks(self, saved: &SavedServer, live: &HubLive, channel: i64) -> usize {
        live.marks(saved, channel, self.me, &self.home.friends.circle.quiet)
    }

    /// Só em um servidor que sabe guardar a ordem.
    fn can_arrange(self, live: &HubLive) -> bool {
        live.state.approval.is_some()
            && live.state.phase == Phase::Open
            && live.state.can(self.me, Power::Channels)
    }

    /// No botão direito sobre um canal: a imagem dele, e o que vale para todos.
    pub fn sign_options(self, index: usize, of: Sign) -> Option<(String, Vec<Item<'a>>)> {
        let state = &self.hubs.lives.get(index)?.state;
        let talk = match of {
            Sign::Text(id) => Some(id),
            Sign::Voice(id) => {
                let voice = state.voices.iter().find(|it| it.id == id)?;
                voice.talk.as_ref().map(|talk| talk.id)
            }
            Sign::Server => None,
        };
        let quiet = talk.map(|id| {
            let is_quiet = self.servers[index].quiet.contains_key(&id.to_string());
            if is_quiet {
                let back = send(HubMessage::QuietChannel(index, id, None));
                Item::Action(self.t.hub.unquiet_channel, back)
            } else {
                Item::More(self.t.hub.quiet_channel, Target::QuietChannel(index, id))
            }
        });
        let name = match of {
            Sign::Text(id) => format!("# {}", state.channels.iter().find(|it| it.id == id)?.name),
            Sign::Voice(id) => state.voices.iter().find(|it| it.id == id)?.name.clone(),
            Sign::Server => state.server.clone(),
        };
        let t = &self.t.hub;
        let shut = match of {
            Sign::Voice(id) => {
                let label = if self.is_shut(index, id) { t.voice_open } else { t.voice_shut };
                Some(Item::Action(label, send(HubMessage::Shut(index, Some(id)))))
            }
            _ => None,
        };
        let mine: Vec<_> = shut.into_iter().chain(quiet).collect();
        let Some((_, mut items)) = self.channel_options(index) else {
            // Quem não cuida dos canais só escolhe o que vê e se eles avisam.
            return (!mine.is_empty()).then(|| (shorten(&name, 24), mine));
        };
        items.extend(mine);
        items.extend(self.place_option(index, of));
        if !has_signs(&state.running) {
            items.insert(0, Item::Action(t.sign_choose, send(HubMessage::TooOld)));
            return Some((shorten(&name, 24), items));
        }
        items.insert(0, Item::Action(t.sign_choose, send(HubMessage::ChooseSign(index, of))));
        if state.sign(of).is_some() {
            items.insert(1, Item::Action(t.sign_drop, send(HubMessage::DropSign(index, of))));
        }
        Some((shorten(&name, 24), items))
    }

    /// Em Gerenciar, a imagem de um canal: escolher, ou tirar a que há.
    fn sign_tools(self, live: &'a HubLive, of: Sign) -> Option<Element<'a, Message>> {
        let index = self.hubs.lives.iter().position(|it| std::ptr::eq(it, live))?;
        if !has_signs(&live.state.running) {
            return None;
        }
        let has_one = live.state.sign(of).is_some();
        let choose = tool(Icon::Picture, if has_one { Kind::Secondary } else { Kind::Quiet });
        let choose = choose.on_press(send(HubMessage::ChooseSign(index, of)));
        Some(hinted(choose, self.t.hub.sign_choose))
    }

    /// No botão direito sobre os canais.
    pub fn channel_options(self, index: usize) -> Option<(String, Vec<Item<'a>>)> {
        let (saved, live) = (self.servers.get(index)?, self.hubs.lives.get(index)?);
        let is_open = live.state.phase == Phase::Open;
        if !is_open || !live.state.can(self.me, Power::Channels) {
            return None;
        }
        let is_free = self.hubs.arranging == Some(index);
        let t = &self.t.hub;
        if !self.can_arrange(live) {
            // Melhor dizer o que falta do que não acontecer nada.
            let item = Item::Action(t.free_places, send(HubMessage::TooOld));
            return Some((shorten(&saved.name, 24), vec![item]));
        }
        let label = if is_free { t.lock_places } else { t.free_places };
        let next = (!is_free).then_some(index);
        let item = Item::Action(label, send(HubMessage::Arrange(next)));
        Some((shorten(&saved.name, 24), vec![item]))
    }

    /// Se posso levar outras pessoas de um canal de voz a outro. O servidor também confere.
    fn can_carry(self, live: &HubLive) -> bool {
        version(&live.state.running) >= CARRIES
            && live.state.phase == Phase::Open
            && live.state.can(self.me, Power::People)
    }

    /// O que dá para fazer com alguém do servidor: levar a outro canal, calar para todos e banir.
    pub fn member_options(self, index: usize, key: PublicKey) -> Vec<Item<'a>> {
        let mut items: Vec<_> = self.carry_option(index, key).into_iter().collect();
        let Some(live) = self.hubs.lives.get(index) else { return items };
        let member = live.state.members.iter().find(|member| member.key == key);
        let is_mine = Some(key) == self.me;
        let may_name = is_mine || member.is_some_and(|member| self.can_rule(live, member));
        if may_name && live.state.is_newest {
            let nick = HubMessage::More(MoreMessage::Nick(index, key));
            items.push(Item::Action(self.t.hub.nick, send(nick)));
        }
        let Some(member) = member.filter(|member| self.can_rule(live, member)) else {
            return items;
        };
        let t = &self.t.hub;
        if version(&live.state.running) >= CARRIES {
            let hush = |voice, on| send(HubMessage::Hush(index, key, voice, on));
            let is_everywhere = member.hushed.contains(&Member::EVERYWHERE);
            let here = live.state.voices.iter().find(|voice| voice.people.contains(&key));
            if let Some(voice) = here.filter(|_| !is_everywhere) {
                let is_on = member.hushed.contains(&voice.id);
                let label = if is_on { t.unhush_here } else { t.hush_here };
                items.push(Item::Action(label, hush(Some(voice.id), !is_on)));
            }
            let label = if is_everywhere { t.unhush_all } else { t.hush_all };
            items.push(Item::Action(label, hush(None, !is_everywhere)));
        }
        let is_in_voice = live.state.voices.iter().any(|voice| voice.people.contains(&key));
        if is_in_voice && version(&live.state.running) >= EXPELS {
            items.push(Item::Danger(t.expel, send(HubMessage::Expel(index, key))));
        }
        // Um bot é criado como um. A marca de antes da 0.20.0 só sai.
        if member.bot && !member.made {
            items.push(Item::Action(t.bot_unmark, send(HubMessage::Bot(index, key, false))));
        }
        let ban = HubMessage::Open(Some(HubDialog::Ban(index, key)));
        items.push(Item::Danger(t.ban_here, send(ban)));
        items
    }

    /// Se cuido das pessoas deste servidor e estou acima desta. Ele também confere.
    pub fn can_rule(self, live: &HubLive, member: &Member) -> bool {
        let role = live.state.role;
        let has_power = |it: &Member| grades_of(live, it).any(|it| !it.powers.is_empty());
        let is_below = if role >= Role::Admin {
            member.role < role
        } else {
            member.role == Role::Member && !has_power(member)
        };
        let can = live.state.phase == Phase::Open && live.state.can(self.me, Power::People);
        can && is_below && Some(member.key) != self.me
    }

    /// Para que outros canais de voz esta pessoa pode ir, se estiver em um e couber a mim levá-la.
    fn ways(self, live: &'a HubLive, key: PublicKey) -> Vec<&'a VoiceChannel> {
        let is_open = live.state.phase == Phase::Open;
        let may = Some(key) == self.me || live.state.can(self.me, Power::People);
        let is_here = |voice: &&VoiceChannel| voice.people.contains(&key);
        if !is_open || !may || !live.state.voices.iter().any(|voice| is_here(&voice)) {
            return Vec::new();
        }
        // Um servidor de antes dos cargos não diz quem pode entrar: qualquer membro.
        let fits = |it: &&VoiceChannel| it.allowed.is_empty() || it.allowed.contains(&key);
        let others = live.state.voices.iter().filter(|voice| !is_here(voice));
        others.filter(fits).take(MOST_CARRY).collect()
    }

    /// Abre a lista dos canais.
    fn carry_option(self, index: usize, key: PublicKey) -> Option<Item<'a>> {
        let live = self.hubs.lives.get(index)?;
        let has_ways = !self.ways(live, key).is_empty();
        let label = self.t.hub.carry_to;
        // Melhor dizer o que falta do que não acontecer nada.
        let is_old = Some(key) != self.me && version(&live.state.running) < CARRIES;
        has_ways.then(|| {
            if is_old {
                Item::Action(label, send(HubMessage::TooOld))
            } else {
                Item::More(label, Target::Carry(index, key))
            }
        })
    }

    pub fn carry_list(self, index: usize, key: PublicKey) -> Option<(String, Vec<Item<'a>>)> {
        let live = self.hubs.lives.get(index)?;
        let member = live.state.members.iter().find(|member| member.key == key)?;
        let item = |it: &VoiceChannel| {
            Item::Named(shorten(&it.name, 24), send(HubMessage::Carry(index, key, it.id)))
        };
        let items: Vec<_> = self.ways(live, key).into_iter().map(item).collect();
        let title = (self.t.hub.carry_who)(&shorten(&member.name, 14));
        (!items.is_empty()).then_some((title, items))
    }

    /// Um canal de voz na lista em que se arrastam as pessoas.
    pub fn seats(
        self,
        index: usize,
        live: &'a HubLive,
        voice: &'a VoiceChannel,
    ) -> seats::Channel<'a> {
        let can_carry = self.can_carry(live);
        let people = Home::talking(live, voice);
        let is_shut = self.is_shut(index, voice.id);
        let people = people.into_iter().map(|(place, member)| {
            let can_go = (can_carry || Some(member.key) == self.me) && !is_shut;
            (member.key, can_go, fold(is_shut, self.seated(index, voice, place, member)))
        });
        let head = self.voice_head(index, voice, false, true);
        let of = Target::Channel(index, Sign::Voice(voice.id));
        seats::Channel { id: voice.id, head: menu::spot(head, of), people: people.collect() }
    }

    /// Um canal de voz, com quem está nele. Clicar entra, ou volta à chamada.
    pub fn voice(
        self,
        index: usize,
        voice: &'a VoiceChannel,
        people: Vec<(usize, &'a Member)>,
        is_free: bool,
    ) -> Element<'a, Message> {
        let head = self.voice_head(index, voice, is_free, is_free);
        let has_people = !people.is_empty();
        let people = people.into_iter();
        let people = people.map(|(place, member)| self.seated(index, voice, place, member));
        let people = column(people).padding(Padding::ZERO.left(20).top(4).bottom(4));
        let people = has_people.then(|| fold(self.is_shut(index, voice.id), people));
        column![head].push(people).into()
    }

    /// Recolhido: não mostra quem está nele, nem quantos.
    pub fn is_shut(self, index: usize, voice: i64) -> bool {
        self.servers.get(index).is_some_and(|saved| saved.shut.contains(&voice))
    }

    /// `has_signs`: com a imagem dele. Na tela inicial, só o nome.
    fn voice_head(
        self,
        index: usize,
        voice: &'a VoiceChannel,
        is_free: bool,
        has_signs: bool,
    ) -> Element<'a, Message> {
        let is_mine = self.home.mini.is_some_and(|call| call.place == Some((index, voice.id)));
        let color: Pick = if is_mine { |c| c.success } else { |c| c.secondary };
        let name = text(shorten(&voice.name, 20)).size(13).font(fonts::MEDIUM);
        let name = name.wrapping(text::Wrapping::None).width(Fill);
        let line = row![].push(grip(is_free)).spacing(6);
        let line = line.push(super::icons::icon(Icon::Sound, 14.0, color)).push(name);
        let lock = lock(voice.access.as_ref(), voice.circle.as_ref(), voice.locked);
        let line = line.push(lock);
        let talk = voice.talk.as_ref();
        let known = self.servers.get(index).zip(self.hubs.lives.get(index));
        let count = talk.zip(known).and_then(|(talk, (saved, live))| {
            super::widgets::count(self.unread_in(saved, live, talk))
        });
        let of = Sign::Voice(voice.id);
        // Recolhido, a seta fica sempre ali: se só aparecesse com gente, contaria que há alguém.
        let is_shut = self.is_shut(index, voice.id);
        let has_arrow = !is_free && (is_shut || !voice.people.is_empty());
        let line = line.push(count).push(has_arrow.then(|| space().width(20))).align_y(Center);
        let enter = match self.hubs.lives.get(index).filter(|_| has_signs) {
            Some(live) => self.entry(live, of, line, is_mine),
            None => plain(line, is_mine),
        };
        let enter = enter.on_press(send(HubMessage::JoinVoice(index, voice.id)));
        let sign = self.hubs.lives.get(index).filter(|_| has_signs);
        let sign = sign.and_then(|live| self.portraits.sign(live.state.key?, of));
        let height = if sign.is_some() { STRIP } else { theme::CONTROL_SMALL };
        // Sobre uma imagem, só o traço sumiria: a seta ganha o fundo de um botão.
        let (kind, size) =
            if sign.is_some() { (Kind::Secondary, 13.0) } else { (Kind::Quiet, 11.0) };
        let arrow = has_arrow.then(|| {
            let icon = if is_shut { Icon::Forward } else { Icon::ChevronDown };
            let arrow = button(iced::widget::center(mark(icon, size)))
                .kind(kind)
                .padding(0)
                .width(24)
                .height(24)
                .on_press(send(HubMessage::Shut(index, Some(voice.id))));
            let t = &self.t.hub;
            let arrow = hinted(arrow, if is_shut { t.voice_open } else { t.voice_shut });
            container(arrow).align_right(Fill).center_y(height).padding(Padding::ZERO.right(3))
        });
        let enter = iced::widget::stack![enter].push(arrow);
        if talk.is_none() || is_free {
            return enter.into();
        }
        // Só com o mouse em cima do canal, como as outras coisas que quase não se usam.
        let open = button(iced::widget::center(mark(Icon::Chat, 14.0)))
            .kind(Kind::Secondary)
            .padding(0)
            .width(26)
            .height(26)
            .on_press(send(HubMessage::OpenVoiceChat(index, voice.id)));
        let open = hinted(open, self.t.hub.open_chat);
        let open = container(open).align_right(Fill).center_y(height);
        let right = if has_arrow { 30.0 } else { 3.0 };
        iced::widget::hover(enter, open.padding(Padding::ZERO.right(right)))
    }

    /// Um canal na lista, com a imagem dele atrás do nome, se tiver.
    pub fn entry(
        self,
        live: &'a HubLive,
        of: Sign,
        line: iced::widget::Row<'a, Message>,
        is_chosen: bool,
    ) -> Button<'a, Message> {
        let sign = live.state.key.and_then(|key| self.portraits.sign(key, of));
        let Some(sign) = sign else { return plain(line, is_chosen) };
        let picture = iced::widget::image::Image::new(sign.clone())
            .width(Fill)
            .height(Fill)
            .content_fit(iced::ContentFit::Cover)
            .border_radius(theme::RADIUS - EDGE);
        // Embaixo, sobre uma sombra: o nome se lê em qualquer imagem.
        let line = container(line).padding([4, 10]).align_bottom(Fill).style(theme::shade);
        button(iced::widget::stack![picture, line])
            .kind(if is_chosen { Kind::Selected } else { Kind::Quiet })
            .padding(EDGE)
            .width(Fill)
            .height(STRIP)
    }

    /// Alguém em um canal de voz. Clicar abre o perfil, e o botão direito, as opções.
    fn seated(
        self,
        index: usize,
        voice: &'a VoiceChannel,
        place: usize,
        member: &'a Member,
    ) -> Element<'a, Message> {
        let face = self.face(place, member.key, &member.name, 22.0);
        let name = text(shorten(&member.name, 18)).size(12).wrapping(text::Wrapping::None);
        let doing = voice.doing(member.key);
        let mark = |icon, color| super::icons::icon(icon, 13.0, color);
        let (state, sound) = self.sound_of(index, voice, member);
        let is_hushed = member.is_hushed(voice.id);
        let is_quiet = is_hushed && !sound.deafened;
        let mic: Option<Pick> = sound.mic().or_else(|| is_quiet.then_some(|c| c.hushed));
        let line = row![face, container(name).width(Fill).clip(true)]
            .push(sound.cut())
            .push(doing.camera.then(|| mark(Icon::Camera, |c| c.info)))
            .push(doing.screen.then(|| mark(Icon::Screen, |c| c.info)))
            .push(mic.map(|color| mark(Icon::MicOff, color)))
            .push(sound.deafened.then(|| mark(Icon::HeadphonesOff, |c| c.danger)))
            .spacing(6)
            .align_y(Center);
        let person = button(line).kind(Kind::Quiet).padding([2, 7]).width(Fill);
        let person = container(person.on_press(profile_of(member.key))).padding(1);
        let state = if is_quiet && !sound.silenced { Voice::Muted } else { state };
        let person = peek(person.style(theme::seat(state)), Whom::Key(member.key));
        menu::spot(person, Target::Member(index, member.key))
    }

    /// Se fala agora e o que desligou. Do canal em que estou, quem sabe é a chamada; dos outros, o
    /// servidor, que não ouve ninguém.
    fn sound_of(self, index: usize, voice: &VoiceChannel, member: &Member) -> (Voice, Status) {
        let here = self.home.mini.filter(|call| call.place == Some((index, voice.id)));
        if let Some(call) = here {
            if Some(member.key) == self.me {
                let mine = Status::mine(self.home.mute);
                return (mine.voice(call.am_speaking), mine);
            }
            let person = call.others.iter().find(|it| it.identity == Some(member.key));
            if let Some(person) = person.filter(|person| person.connected) {
                return (voice_of(person, call.heard), Status::of(person, call.heard));
            }
        }
        let doing = voice.doing(member.key);
        let silenced = is_silenced(self.home.known, member.key);
        let Doing { muted, deaf: deafened, reduced, .. } = doing;
        let status = Status { muted, deafened, reduced, silenced };
        (status.voice(false), status)
    }

    fn face(self, index: usize, key: PublicKey, name: &str, size: f32) -> Element<'a, Message> {
        let photo = if Some(key) == self.me {
            self.portraits.of(None)
        } else {
            self.portraits.of_member(key)
        };
        avatar(name, index + 1, size, Voice::Quiet, photo)
    }

    /// Enquanto não há o que mostrar: como está a ligação, e o gato se ela ainda pode vir.
    /// `offers` põe aqui o botão de hospedar, que em Gerenciar já está ao lado.
    fn waiting(
        self,
        saved: &'a SavedServer,
        live: &'a HubLive,
        offers: bool,
    ) -> Element<'a, Message> {
        if live.state.phase == Phase::Guarded {
            return self.prove();
        }
        let words = status(self.t, saved, Some(live));
        let words = words.map_or(self.t.hub.connecting, |(words, _)| words);
        let is_stuck = live.broken.is_some()
            || live.state.is_silent
            || live.way.is_some_and(|way| !matches!(way, Way::Connecting | Way::Open));
        let is_trying = !saved.address.is_empty()
            && !is_stuck
            && matches!(live.state.phase, Phase::Open | Phase::Connecting | Phase::Lost);
        let cat = is_trying.then(|| loader(LOADER));
        let host = (offers && can_host(saved, live)).then(|| self.host());
        let is_silent = live.state.is_silent && live.state.phase == Phase::Connecting;
        let hint = is_silent.then(|| caption(self.t.hub.nobody_hint));
        let content = column![].push(cat).push(quiet(words).center()).push(hint).push(host);
        let content = content.spacing(14).align_x(Center);
        container(content).padding(24).center(Fill).into()
    }

    fn host(self) -> Button<'a, Message> {
        action(self.t.hub.host_here, Kind::Primary, theme::LARGE)
            .on_press(send(HubMessage::Open(Some(HubDialog::Host))))
    }

    /// Onde o servidor fica, para quem o criou: neste computador ou em outro.
    fn hosting(self, saved: &'a SavedServer, live: &'a HubLive) -> Option<Element<'a, Message>> {
        let t = &self.t.hub;
        if can_host(saved, live) {
            let host = self.host().width(Fill);
            return Some(column![host, caption(t.host_note)].spacing(8).into());
        }
        if !saved.here {
            return None;
        }
        let is_reachable = self.hubs.hosted.get(&saved.key).is_some_and(Hosted::is_reachable);
        let change = |label, kind| {
            let change = small(label, kind, 0.0).width(Fill);
            change.on_press(send(HubMessage::Open(Some(HubDialog::Host))))
        };
        if live.broken.is_some() {
            let stop = small(t.host_stop, Kind::Secondary, 0.0).width(Fill);
            let stop = stop.on_press(send(HubMessage::StopHosting));
            return Some(column![change(t.choose_folder, Kind::Primary), stop].spacing(8).into());
        }
        let folder = live.folder.as_ref().map(|folder| {
            caption(folder.display().to_string()).wrapping(text::Wrapping::WordOrGlyph)
        });
        let show = small(self.t.safety.open_folder, Kind::Secondary, 0.0).width(Fill);
        let show = show.on_press(send(HubMessage::ShowFolder));
        let folders = row![show, change(t.change_folder, Kind::Secondary)].spacing(8);
        let head = (live.state.phase == Phase::Open).then(|| {
            // Sem internet, funciona só para quem está neste computador.
            let (words, color): (_, Pick) =
                if is_reachable { (t.hosted, |c| c.success) } else { (t.offline, |c| c.warning) };
            caption(words).style(theme::tinted(color))
        });
        let copy = small(t.copy_code, Kind::Primary, 0.0).width(Fill);
        let copy = copy.on_press(send(HubMessage::CopyCode));
        let stop = small(t.host_stop, Kind::Secondary, 0.0).width(Fill);
        let stop = stop.on_press(send(HubMessage::StopHosting));
        let content = column![].push(head).push(copy).push(caption(t.host_note));
        let content = content.push(folder).push(folders).push(stop);
        let content = content.push(self.backup_button());
        Some(content.spacing(8).into())
    }

    fn messages(self, saved: &'a SavedServer, live: &'a HubLive) -> Element<'a, Message> {
        let t = &self.t.hub;
        if let Some((_, found)) = &live.state.found {
            let count = (t.found)(&found.len().to_string());
            let rows = found.iter().enumerate().map(|(at, said)| {
                let channel = live.state.channel(said.post.channel);
                self.said(live, (at, said), channel.map(|it| it.name.as_str()), false)
            });
            let list = column![caption(count)].extend(rows).spacing(8);
            return scroll(container(list).padding(16));
        }
        let pages = live.channel.and_then(|id| live.state.pages.get(&id));
        let unsent =
            live.state.unsent.iter().filter(|(_, post)| Some(post.channel) == live.channel);
        let unsent: Vec<_> = unsent
            .map(|(_, post)| {
                let head = caption(t.unsent).style(theme::tinted(|c| c.warning));
                let words = text(&post.text).size(13).wrapping(text::Wrapping::WordOrGlyph);
                let bubble = container(column![head, words].spacing(3));
                bubble.padding([8, 10]).width(Fill).style(theme::panel).into()
            })
            .collect();
        let all = pages.map_or(&[][..], |pages| &pages.all);
        if all.is_empty() && unsent.is_empty() {
            if pages.is_none_or(|pages| !pages.ready) {
                return self.waiting(saved, live, true);
            }
            return container(quiet(t.empty)).center(Fill).into();
        }
        let older = pages.is_some_and(|pages| pages.more).then(|| {
            let older = small(t.older, Kind::Secondary, theme::MEDIUM);
            container(older.on_press(send(HubMessage::Older))).center_x(Fill)
        });
        // Quem atende e escolheu uma pessoa só vê a conversa com ela.
        let only = live.only();
        let is_in = |said: &Said| only.is_none() || said.whose.is_none() || said.whose == only;
        let rows = all.iter().enumerate().filter(|(_, said)| is_in(said));
        // O que alguém diz de uma vez fica junto, com o nome e a foto só no começo.
        let mut groups: Vec<Vec<_>> = Vec::new();
        let mut first: Option<&Said> = None;
        for (at, said) in rows {
            let calls_me = self.calls_me(live, said);
            let follows = !calls_me && first.is_some_and(|first| goes_with(said, first));
            let view = self.said(live, (at, said), None, follows);
            match groups.last_mut().filter(|_| follows) {
                Some(group) => group.push(view),
                None => {
                    first = (!calls_me).then_some(said);
                    groups.push(vec![view]);
                }
            }
        }
        let groups = groups.into_iter().map(|group| column(group).into());
        let list = column![].push(older).extend(groups).extend(unsent).spacing(12);
        // Presa embaixo: a mensagem nova aparece, a não ser que a pessoa esteja lendo acima.
        let list = scrollable(container(list).padding(16));
        glide(list.anchor_bottom().style(theme::scroll).width(Fill).height(Fill))
    }

    fn said(
        self,
        live: &'a HubLive,
        (at, said): (usize, &'a Said),
        channel: Option<&'a str>,
        follows: bool,
    ) -> Element<'a, Message> {
        let index = live.state.members.iter().position(|it| it.key == said.author);
        let known = index.and_then(|index| live.state.members.get(index));
        let name = known.map_or(said.name.as_str(), |member| member.name.as_str());
        let who = text(shorten(name, 24)).size(13).font(fonts::BOLD);
        // Na cor do primeiro cargo.
        let color = known.and_then(|member| grades_of(live, member).next());
        let who = match color {
            Some(grade) => who.style(theme::grade(grade.color)),
            None => who,
        };
        // A que a própria pessoa escolheu vale mais.
        let who = super::more::colored(who, known);
        let place = channel.map(|name| caption(format!("# {name}")));
        let edited = said.edit.as_ref().map(|_| {
            // Sem o nome em cima, a marca vai para o lado.
            let words: Element<'a, Message> = if follows {
                super::icons::icon(Icon::Pencil, 11.0, |c| c.secondary).into()
            } else {
                caption(format!("({})", self.t.hub.edited)).into()
            };
            let words = iced::widget::mouse_area(words)
                .on_press(send(HubMessage::ShowEdits(said.id)))
                .interaction(iced::mouse::Interaction::Pointer);
            hint::hint(words, self.t.hub.edits, hint::Side::Above)
        });
        let line = live.talk.chat.lines.get(at);
        let line = line.filter(|line| i64::from(line.number) == said.id);
        let is_copied = line.is_some_and(|line| live.talk.chat.is_copied(line));
        let moment = if is_copied { self.t.room.copied.to_owned() } else { when(said.post.at) };
        let pinned = said.pinned.then(|| super::icons::icon(Icon::Pin, 11.0, |c| c.accent));
        let tag = bot_tag(self.t, known.is_some_and(|member| member.bot));
        let (head, side) = if follows {
            let copied = is_copied.then(|| super::icons::icon(Icon::Check, 11.0, |c| c.accent));
            let marks = row![].push(copied).push(edited).push(pinned).spacing(3);
            let side = container(marks.align_y(Center)).align_right(FACE);
            (None, side.padding(Padding::ZERO.top(3)).into())
        } else {
            let head = row![known_by(who, said.author)].push(tag).push(caption(moment));
            let head = head.push(edited).push(pinned).push(place).spacing(8).align_y(Center);
            let face = self.face(index.unwrap_or(0), said.author, name, FACE);
            (Some(head), known_by(face, said.author))
        };
        let poll = said.post.poll.as_ref().map(|poll| self.poll(live, said, poll));
        let inside = line.zip(live.state.key).map(|(line, key)| {
            let view = self.chat(live);
            let words = (!line.text.is_empty() && poll.is_none()).then(|| {
                let words = container(view.words(at, line)).width(Fill);
                iced::widget::mouse_area(words)
                    .on_press(Message::Chat(ChatMessage::Copy(at)))
                    .interaction(iced::mouse::Interaction::Pointer)
            });
            let files = (!line.files.is_empty()).then(|| {
                let files = container(view.files().cards(&line.files)).max_width(WIDE);
                let shown = line.files.iter().filter(|file| file.picture.is_some());
                let shown: Vec<_> = shown.map(|file| file.id).collect();
                seen(files.into(), key, shown)
            });
            let content = column![].push(words).push(files).spacing(6);
            Element::from(content).map(move |message| to_other(Other::Hub(key), message))
        });
        let quoted = self.quoted(live, said);
        let whose = self.whose(live, said);
        let reactions = self.reactions(live, said);
        let content = column![].push(quoted).push(head).push(whose).push(inside).push(poll);
        let content = content.push(reactions);
        let content = content.spacing(4).width(Fill);
        let line = row![side, content].spacing(10);
        let line: Element<'a, Message> = if follows {
            // Da altura das opções que aparecem com o mouse em cima.
            container(line).padding([4, 0]).into()
        } else if self.calls_me(live, said) {
            container(line).padding(8).style(theme::alert(|c| c.accent)).into()
        } else {
            line.into()
        };
        self.acted(line, live, said.id)
    }

    /// Alguém me marcou, ou respondeu a mim.
    fn calls_me(self, live: &HubLive, said: &Said) -> bool {
        let is_for = |me| said.author != me && mention::is_for(said, &live.state.members, me);
        self.me.is_some_and(is_for)
    }

    /// As peças do chat da chamada, com a conversa deste servidor.
    fn chat(self, live: &'a HubLive) -> ChatView<'a> {
        ChatView {
            t: self.t,
            chat: &live.talk.chat,
            snapshot: &live.shelf.snapshot,
            showing: live.talk.showing.as_ref(),
            wish: live.state.key.map_or(Wish::Room, Wish::Hub),
            friend: Some(""),
            later: None,
            width: WIDE,
            members: &live.state.members,
            dark: self.home.dark,
            pair: None,
        }
    }

    /// Quem dá para marcar com o que se escreveu até agora.
    fn offered(self, live: &'a HubLive) -> Vec<&'a Member> {
        let channel = live.channel.and_then(|id| live.state.channel(id));
        let access = channel.and_then(|channel| channel.access.as_ref());
        let mut all = mention::offer(&live.talk.chat.draft, &live.state.members, access, self.me);
        if let Some(circle) = channel.and_then(|channel| channel.circle.as_ref()) {
            all.retain(|member| circle.contains(&member.key));
        }
        all
    }

    fn people_to_mark(self, live: &'a HubLive, offered: &[&'a Member]) -> Element<'a, Message> {
        let members = &live.state.members;
        let rows = offered.iter().enumerate().map(|(at, member)| {
            let index = members.iter().position(|it| it.key == member.key).unwrap_or(0);
            let name = text(shorten(&member.name, 28)).size(13).font(fonts::SEMIBOLD);
            let twin = mention::is_shared(member, members).then(|| caption(code(member.key)));
            let mood = member.online.then_some(member.mood);
            let dot = container(space()).width(10).height(10).style(theme::dot(mood));
            let line = row![self.face(index, member.key, &member.name, 24.0), name]
                .push(twin)
                .push(space::horizontal())
                .push(dot);
            button(line.spacing(10).align_y(Center))
                .kind(if at == 0 { Kind::Selected } else { Kind::Quiet })
                .padding([4, 8])
                .width(Fill)
                .on_press_maybe(
                    live.state.key.map(|key| Message::Hub(HubMessage::Mark(key, member.key))),
                )
                .into()
        });
        container(column(rows).spacing(2)).padding(6).width(Fill).style(theme::panel).into()
    }

    pub(super) fn compose(self, live: &'a HubLive) -> Element<'a, Message> {
        if self.is_mute_here(live) {
            let words = quiet(self.t.hub.notices_note);
            return container(words).center_x(Fill).padding([20, 12]).into();
        }
        let chat = &live.talk.chat;
        let send = Message::Chat;
        let rewriting = live.rewriting.as_ref();
        let old = rewriting.and_then(|rewrite| live.said(rewrite.id));
        let is_new = rewriting.is_none();
        let files =
            (is_new && !chat.files.is_empty()).then(|| self.chat(live).attachments(ATTACHED));
        let rewriting = rewriting.map(|_| {
            let stop = button(iced::widget::center(mark(Icon::Close, 9.0)));
            let stop = stop.kind(Kind::Quiet).padding(0).width(24).height(24);
            let stop = stop.on_press(Message::Hub(HubMessage::StopRewrite));
            let icon = super::icons::icon(Icon::Pencil, 13.0, |c| c.secondary);
            row![icon, caption(self.t.hub.editing).width(Fill), stop].spacing(8).align_y(Center)
        });
        let going = live.sending.as_ref().map(|sending| {
            let percent = sending.load(std::sync::atomic::Ordering::Relaxed);
            caption((self.t.hub.sending)(&percent.to_string()))
        });
        let can_be_empty = if is_new {
            !chat.files.is_empty()
        } else {
            old.is_some_and(|old| !old.post.files.is_empty())
        };
        let has_something = !chat.draft.trim().is_empty() || can_be_empty;
        let is_ready = has_something && live.sending.is_none() && live.channel.is_some();
        let offered = self.offered(live);
        // Com a lista aberta, Enter marca a primeira pessoa, em vez de mandar.
        let first = offered.first().zip(live.state.key);
        let first = first.map(|(member, key)| Message::Hub(HubMessage::Mark(key, member.key)));
        let ready = is_ready.then(|| send(ChatMessage::Send));
        let field =
            input(self.t.chat.hint, &chat.draft, move |text| send(ChatMessage::Draft(text)))
                .id(super::chat::FIELD)
                .on_submit_maybe(first.or_else(|| ready.clone()));
        let field = super::picker::beside(field, self.t, self.chat(live).wish);
        let wide = |icon, kind| tool(icon, kind).width(theme::CONTROL).height(theme::CONTROL);
        let go = wide(Icon::Send, Kind::Primary).on_press_maybe(ready).into();
        let can_speak = live.sending.is_none() && live.channel.is_some();
        let go = if is_new { self.chat(live).or_record(go, can_speak) } else { go };
        let clip = wide(Icon::Clip, Kind::Secondary).on_press(send(ChatMessage::Attach));
        // Mudando uma mensagem, só o texto muda.
        let clip = is_new.then(|| hinted(clip, self.t.files.attach));
        let poll = is_new.then(|| self.poll_button(live)).flatten();
        let line = row![].push(clip).push(poll).push(field).push(go).spacing(8).align_y(Center);
        let line: Element<'a, Message> = match &chat.recorder {
            Some(recorder) => self.chat(live).recording(recorder),
            None => line.into(),
        };
        let people = (!offered.is_empty()).then(|| self.people_to_mark(live, &offered));
        let above = [people, rewriting.map(Into::into), files, going.map(Into::into)];
        let content = super::widgets::under(above, line);
        let key = live.state.key;
        let content = content.map(move |message| match key {
            Some(key) => to_other(Other::Hub(key), message),
            None => message,
        });
        let answering = self.answering(live).filter(|_| is_new);
        let desk = self.desk(live).filter(|_| is_new);
        let names: Vec<_> = live.channel.map_or_else(Vec::new, |id| {
            live.state.writers(id).map(|member| member.name.as_str()).collect()
        });
        let content = container(super::widgets::under([desk, answering], content)).padding(12);
        column![super::chat::writing(self.t, &names), content].into()
    }

    /// Algum servidor em que estou é antigo, e mostra a todos que estou aqui.
    pub fn shows_everyone(self) -> bool {
        let mut open = self.hubs.lives.iter().filter(|live| live.state.phase == Phase::Open);
        open.any(|live| version(&live.state.running) < MOODS)
    }

    /// Quem está com o programa aberto, por cargo, e no fim quem não está.
    fn people(self, live: &'a HubLive) -> Element<'a, Message> {
        let groups = grouped(self.t, &live.state.members, &live.state.grades);
        let groups = groups.into_iter().map(|(name, all)| {
            // Um bot não é uma pessoa: um grupo só deles fica sem número.
            let people = all.iter().filter(|(_, member)| !member.bot).count();
            let name = shorten(name, 24);
            let head = if people == 0 { name } else { format!("{name} — {people}") };
            let head = text(head).size(12).font(fonts::BOLD);
            let head = container(head.style(theme::tinted(|c| c.secondary)));
            let head = head.padding(Padding::from([0, 8]).bottom(4));
            let rows = all.into_iter().map(|(index, member)| self.member(index, live, member));
            column![head].extend(rows).spacing(2).into()
        });
        let list = column![].push(self.knocking(live)).push(self.wishes(live));
        let list = list.extend(groups).spacing(12);
        container(scroll(container(list).padding([12, 8])))
            .width(PEOPLE)
            .height(Fill)
            .clip(true)
            .style(theme::block)
            .into()
    }

    fn member(self, index: usize, live: &'a HubLive, member: &'a Member) -> Element<'a, Message> {
        let t = &self.t.hub;
        let role = match member.role {
            Role::Owner => Some(t.owner),
            Role::Admin => Some(t.admin),
            Role::Member => None,
        };
        let name = text(shorten(&member.name, 22)).size(13).font(fonts::SEMIBOLD);
        // Eu me vejo como escolhi aparecer, mesmo invisível para os outros.
        let is_me = Some(member.key) == self.me;
        let mood = if is_me { Some(self.home.mood) } else { Some(member.mood) };
        let mood = mood.filter(|_| member.online || is_me);
        let name = if mood.is_some() {
            super::more::colored(name, Some(member))
        } else {
            name.style(theme::tinted(|c| c.secondary))
        };
        let grades: Vec<_> = grades_of(live, member)
            .map(|grade| {
                let name = text(shorten(&grade.name, 20)).size(12).font(fonts::SEMIBOLD);
                name.style(theme::grade(grade.color)).into()
            })
            .collect();
        let grades = (!grades.is_empty()).then(|| row(grades).spacing(8).wrap());
        let phrase = if is_me { self.home.phrase } else { &member.phrase };
        let phrase = (!phrase.is_empty()).then(|| super::friends::phrase_line(phrase, 28));
        let name = row![name].push(bot_tag(self.t, member.bot)).spacing(6).align_y(Center);
        // Quem está online tem só a bolinha verde: o resto se lê.
        let away = mood.filter(|mood| *mood != Mood::Online);
        let away = away.map(|mood| super::friends::mood_line(self.t, Some(mood), ""));
        let dash = (role.is_some() && away.is_some()).then(|| caption("·"));
        let status = (role.is_some() || away.is_some())
            .then(|| row![].push(role.map(caption)).push(dash).push(away).spacing(4));
        let words = column![name].push(status).push(grades).push(phrase).spacing(1);
        let dot = container(space()).width(10).height(10).style(theme::dot(mood));
        let is_hushed = member.hushed.contains(&Member::EVERYWHERE);
        let hushed = is_hushed.then(|| super::icons::icon(Icon::MicOff, 14.0, |c| c.hushed));
        let line = row![self.face(index, member.key, &member.name, FACE), words.width(Fill)];
        let line = line.push(hushed).push(dot);
        let line = button(line.spacing(10).align_y(Center))
            .kind(Kind::Quiet)
            .padding([5, 8])
            .width(Fill)
            .on_press(profile_of(member.key));
        let line = peek(line, Whom::Key(member.key));
        match self.hubs.lives.iter().position(|it| std::ptr::eq(it, live)) {
            Some(place) => menu::spot(line, Target::Member(place, member.key)),
            None => line,
        }
    }

    /// Quem espera para entrar. Só aparece para quem pode aceitar.
    fn knocking(self, live: &'a HubLive) -> Option<Element<'a, Message>> {
        if live.state.waiting.is_empty() {
            return None;
        }
        let f = &self.t.friends;
        let rows = live.state.waiting.iter().map(|member| {
            let answer = |yes| send(HubMessage::Admit(member.key, yes));
            let name = text(shorten(&member.name, 24)).size(13).font(fonts::BOLD);
            let words = column![name, caption(code(member.key))].spacing(2);
            let buttons = row![
                small(f.refuse, Kind::Secondary, 0.0).width(Fill).on_press(answer(false)),
                small(f.accept, Kind::Primary, 0.0).width(Fill).on_press(answer(true)),
            ]
            .spacing(8);
            let content = column![words, buttons].spacing(8);
            container(content).padding(10).width(Fill).style(theme::panel).into()
        });
        let head = text(self.t.hub.knocking).size(12).font(fonts::BOLD);
        Some(column![head].extend(rows).spacing(8).into())
    }

    /// À esquerda, o servidor e como sair dele. No resto, o que há nele para cuidar e quem é dele.
    fn manage(
        self,
        index: usize,
        saved: &'a SavedServer,
        live: &'a HubLive,
    ) -> Element<'a, Message> {
        iced::widget::responsive(move |size| {
            let about = self.about(index, saved, live);
            let leave = self.leave(saved, live);
            let cards = self.manage_cards(live);
            let is_open = live.state.phase == Phase::Open;
            if size.width < ABOUT + NARROW {
                let about = card(column![about, leave].spacing(20)).width(Fill);
                let members = card(self.manage_members(live)).width(Fill);
                let members = is_open.then_some(members);
                let all = column![about].extend(cards).push(members);
                return scroll(all.spacing(GAP));
            }
            let about = column![scroll(about), leave].spacing(16);
            let about = container(block(container(about).padding(20))).width(ABOUT);
            let members = self.manage_members(live);
            let rest: Element<'a, Message> = if !is_open {
                block(self.waiting(saved, live, false))
            } else if !live.state.can(self.me, Power::Channels) && live.state.role < Role::Admin {
                // Quem só participa vê as pessoas, na altura toda.
                let all = column![members].extend(cards).spacing(20);
                block(scroll(container(all).padding(20)))
            } else {
                let is_wide = size.width >= ABOUT + 2.0 * NARROW + GAP;
                let members = card(members).width(Fill).into();
                scroll(super::widgets::columns(is_wide, [cards, vec![members]]))
            };
            row![about, rest].spacing(GAP).into()
        })
        .into()
    }

    /// Os cartões de quem cuida do servidor. Vazio para quem só participa.
    fn manage_cards(self, live: &'a HubLive) -> Vec<Element<'a, Message>> {
        let running = &live.state.running;
        let is_open = live.state.phase == Phase::Open;
        let has_channels = is_open && live.state.can(self.me, Power::Channels);
        let channels = has_channels.then(|| self.manage_channels(live));
        let voices = (has_channels && has_faces(running)).then(|| self.manage_voices(live));
        let has_grades = is_open && live.state.role >= Role::Admin && has_grades(running);
        let grades = has_grades.then(|| self.manage_grades(live));
        let (reports, sounds) = (self.manage_reports(live), self.manage_sounds(live));
        let safety = self.manage_safety(live);
        let wishes = self.wishes(live).map(|it| card(it).width(Fill).into());
        let apart = has_channels.then(|| self.apart(live)).flatten();
        let categories = self.manage_categories(live);
        let (invites, bots) = (self.manage_invites(live), self.manage_bots(live));
        let people = [invites, reports, channels, voices, apart, categories];
        [wishes].into_iter().chain(people).chain([sounds, grades, bots, safety]).flatten().collect()
    }

    /// Imagem, nome, endereço, espaço e versão.
    fn about(
        self,
        index: usize,
        saved: &'a SavedServer,
        live: &'a HubLive,
    ) -> Element<'a, Message> {
        let t = &self.t.hub;
        let is_open = live.state.phase == Phase::Open;
        let photo = live.state.key.and_then(|key| self.portraits.of_member(key));
        let face = avatar(&saved.name, index + 1, 72.0, Voice::Quiet, photo);
        let status = match status(self.t, saved, Some(live)) {
            Some((words, color)) => caption(words).style(theme::tinted(color)),
            None => caption((t.online)(&live.state.online().to_string())),
        };
        let name = text(shorten(&saved.name, 40)).size(16).font(fonts::BOLD);
        let head = row![face, column![name, status].spacing(4).width(Fill)];
        let head = head.spacing(14).align_y(Center);

        // O nome é de quem é dono. As imagens, também da administração.
        let is_owner = is_open && live.state.role == Role::Owner;
        let running = version(&live.state.running);
        let is_admin = is_open && live.state.role >= Role::Admin && running >= SIGNS;
        let pick = |choose, drop, has_one: bool, words: (&'a str, &'a str)| {
            let choose = small(words.0, Kind::Secondary, 0.0).width(Fill).on_press(send(choose));
            let remove = small(words.1, Kind::Quiet, 0.0).width(Fill).on_press(send(drop));
            column![choose].push(has_one.then_some(remove)).spacing(6)
        };
        let image = ((is_owner && running >= [0, 13, 0]) || is_admin).then(|| {
            let words = (self.t.settings.photo_choose, t.drop_image);
            let has_one = live.state.image.is_some();
            pick(HubMessage::ChooseImage, HubMessage::DropImage, has_one, words)
        });
        let of = Sign::Server;
        let banner = is_admin.then(|| {
            let shown = live.state.key.and_then(|key| self.portraits.sign(key, of));
            let shown = shown.map(|shown| {
                let picture = super::profile::banner(Some(shown), index, theme::RADIUS.into());
                container(picture).height((ABOUT / Shape::Wide.ratio()).floor())
            });
            let (choose, drop) =
                (HubMessage::ChooseSign(index, of), HubMessage::DropSign(index, of));
            let has_one = live.state.sign(of).is_some();
            let tools = pick(choose, drop, has_one, (t.sign_choose, t.sign_drop));
            column![].push(shown).push(tools).spacing(8)
        });
        let rename = is_owner.then(|| {
            let is_new = self.hubs.name.trim() != saved.name && !self.hubs.name.trim().is_empty();
            let ready = is_new.then(|| send(HubMessage::Rename));
            let name = input(t.name, &self.hubs.name, |name| send(HubMessage::Name(name)));
            self.saving(t.name, name.on_submit_maybe(ready.clone()), ready)
        });
        let place = read_place(&self.hubs.address).filter(|place| *place != saved.address);
        let ready = place.map(|_| send(HubMessage::SaveAddress));
        let address = input(t.address_hint, &self.hubs.address, |it| send(HubMessage::Address(it)));
        let label = if saved.here { t.server_code } else { t.address };
        let address = self.saving(label, address.on_submit_maybe(ready.clone()), ready);
        let hosting = self.hosting(saved, live);

        let used = live.state.limits.filter(|_| is_open).map(|limits| {
            #[allow(clippy::cast_precision_loss)]
            let part = limits.used as f32 / limits.total.max(1) as f32;
            let words = (t.used)(&size(limits.used, self.t), &size(limits.total, self.t));
            let bar = iced::widget::progress_bar(0.0..=1.0, part).girth(6).style(theme::meter);
            column![bar, caption(words)].spacing(6)
        });
        let running = is_open.then(|| {
            let running = live.state.running.as_str();
            if version(running) < version(env!("CARGO_PKG_VERSION")) {
                caption((t.old_server)(running)).style(theme::tinted(|c| c.warning))
            } else {
                caption((t.running)(running))
            }
        });
        // Quem criou aqui tem a chave: é o único lugar de onde ela sai.
        let kit = (!saved.setup.is_empty()).then(|| {
            let export = small(t.export, Kind::Secondary, 0.0).width(Fill);
            let export = export.on_press(send(HubMessage::Export));
            column![line(), caption(t.export_note), export].spacing(12)
        });
        column![head]
            .push(image)
            .push(banner)
            .push(rename)
            .push(address)
            .push(hosting)
            .push(used)
            .push(running)
            .push(kit)
            .spacing(16)
            .into()
    }

    /// Um campo com o botão de salvar, que só acende quando há o que salvar.
    fn saving(
        self,
        label: &'a str,
        input: iced::widget::TextInput<'a, Message>,
        ready: Option<Message>,
    ) -> Element<'a, Message> {
        let save = action(self.t.hub.save, Kind::Primary, SAVE).on_press_maybe(ready);
        field(label, row![input, save].spacing(8)).into()
    }

    fn manage_channels(self, live: &'a HubLive) -> Element<'a, Message> {
        let t = &self.t.hub;
        let ready =
            (!self.hubs.new_channel.trim().is_empty()).then(|| send(HubMessage::AddChannel));
        let name = &self.hubs.new_channel;
        let name = input(t.new_channel, name, |name| send(HubMessage::NewChannel(name)));
        let add = action(self.t.friends.add, Kind::Secondary, theme::SMALL);
        let new = row![name.on_submit_maybe(ready.clone()), add.on_press_maybe(ready)].spacing(8);
        let keep = |days: Option<u32>| {
            let label = days.map_or_else(|| t.forever.to_owned(), |it| (t.days)(&it.to_string()));
            Keep(days, label)
        };
        let is_last = live.state.channels.len() < 2;
        let rows = live.state.channels.iter().map(|channel| {
            let name = text(format!("# {}", shorten(&channel.name, 24))).size(14);
            let name = name.font(fonts::SEMIBOLD).width(Fill);
            if self.hubs.dropping == Some(channel.id) {
                let no = small(self.t.actions.cancel, Kind::Secondary, theme::SMALL);
                let yes = small(t.drop_sure, Kind::Danger, theme::MEDIUM);
                return row![
                    name,
                    no.on_press(send(HubMessage::AskDrop(None))),
                    yes.on_press(send(HubMessage::Drop(channel.id))),
                ]
                .spacing(8)
                .align_y(Center)
                .into();
            }
            let mut options = [None, Some(365), Some(90), Some(30), Some(7)].map(keep).to_vec();
            let now = keep(channel.keep_days);
            if !options.contains(&now) {
                options.push(now.clone());
            }
            let choose = move |Keep(keep_days, _)| {
                send(HubMessage::Keep(Channel { keep_days, ..channel.clone() }))
            };
            let keep = container(select(options, Some(now), choose)).width(150);
            let drop = tool(Icon::Close, Kind::Quiet);
            let ask = (!is_last).then(|| send(HubMessage::AskDrop(Some(channel.id))));
            let drop = hinted(drop.on_press_maybe(ask), t.drop_channel);
            let keep = hint::hint(keep, t.keep, hint::Side::Above);
            let editing = Editing::Channel(channel.id);
            let (gate, choices) =
                self.gate(live, editing, channel.access.as_ref(), move |access| {
                    HubMessage::Keep(Channel { access: Some(access), ..channel.clone() })
                });
            let door = (channel.circle.as_ref(), channel.locked);
            let choices = self.with_doors(live, Sign::Text(channel.id), door, choices);
            let sign = self.sign_tools(live, Sign::Text(channel.id));
            let (slow, paces) = self.pace(channel);
            let (mode, modes) = self.mode(live, channel);
            let choices = modes.or(paces).or(choices);
            let line = row![name].push(mode).push(sign).push(slow).push(gate).push(keep).push(drop);
            let line = line.spacing(8).align_y(Center);
            column![line].push(choices).spacing(8).into()
        });
        let head = text(t.channels).size(14).font(fonts::SEMIBOLD);
        card(column![head].extend(rows).push(new).spacing(12)).width(Fill).into()
    }

    /// O modo lento de um canal: o botão que abre a escolha e, aberta, as opções.
    fn pace(
        self,
        channel: &'a Channel,
    ) -> (Option<Element<'a, Message>>, Option<Element<'a, Message>>) {
        const PACES: [u32; 8] = [0, 5, 10, 30, 60, 300, 900, 3600];
        let Some(now) = channel.slow else { return (None, None) };
        let t = &self.t.hub;
        let editing = Editing::Slow(channel.id);
        let is_open = self.hubs.editing == Some(editing);
        let kind = match (is_open, now) {
            (true, _) => Kind::Selected,
            (false, 0) => Kind::Quiet,
            (false, _) => Kind::Secondary,
        };
        let next = (!is_open).then_some(editing);
        let tool = tool(Icon::Clock, kind).on_press(send(HubMessage::Edit(next)));
        let choices = is_open.then(|| {
            let all = PACES.map(|pace| {
                let label = if pace == 0 {
                    t.slow_off.to_owned()
                } else {
                    super::staff::span(u64::from(pace))
                };
                let change = Channel { slow: Some(pace), ..channel.clone() };
                (label, pace == now, HubMessage::Keep(change))
            });
            column![caption(t.slow), chips(all)].spacing(6).into()
        });
        (Some(hinted(tool, t.slow)), choices)
    }

    fn manage_voices(self, live: &'a HubLive) -> Element<'a, Message> {
        let t = &self.t.hub;
        let name = &self.hubs.new_voice;
        let ready = (!name.trim().is_empty()).then(|| send(HubMessage::AddVoice));
        let name = input(t.new_voice, name, |name| send(HubMessage::NewVoice(name)));
        let add = action(self.t.friends.add, Kind::Secondary, theme::SMALL);
        let new = row![name.on_submit_maybe(ready.clone()), add.on_press_maybe(ready)].spacing(8);
        let rows = live.state.voices.iter().map(|voice| {
            let name = text(shorten(&voice.name, 24)).size(14).font(fonts::SEMIBOLD);
            let icon = super::icons::icon(Icon::Sound, 14.0, |c| c.secondary);
            let line = row![icon, name.width(Fill)].spacing(8).align_y(Center);
            if self.hubs.dropping_voice == Some(voice.id) {
                let no = small(self.t.actions.cancel, Kind::Secondary, theme::SMALL);
                let yes = small(t.drop_sure, Kind::Danger, theme::MEDIUM);
                return line
                    .push(no.on_press(send(HubMessage::AskDropVoice(None))))
                    .push(yes.on_press(send(HubMessage::DropVoice(voice.id))))
                    .into();
            }
            let drop = tool(Icon::Close, Kind::Quiet);
            let drop = drop.on_press(send(HubMessage::AskDropVoice(Some(voice.id))));
            let editing = Editing::Voice(voice.id);
            let (gate, choices) = self.gate(live, editing, voice.access.as_ref(), move |access| {
                HubMessage::ChangeVoice { id: voice.id, name: voice.name.clone(), access }
            });
            let door = (voice.circle.as_ref(), voice.locked);
            let choices = self.with_doors(live, Sign::Voice(voice.id), door, choices);
            let sign = self.sign_tools(live, Sign::Voice(voice.id));
            let editing = Editing::Rest(voice.id);
            let is_open = self.hubs.editing == Some(editing);
            let edit = send(HubMessage::Edit((!is_open).then_some(editing)));
            let (rest, times) = self.rest(live, voice, is_open, edit);
            let line = line.push(sign).push(rest).push(gate).push(hinted(drop, t.drop_channel));
            column![line].push(times.or(choices)).spacing(8).into()
        });
        let head = text(t.voices).size(14).font(fonts::SEMIBOLD);
        card(column![head].extend(rows).push(new).spacing(12)).width(Fill).into()
    }

    fn manage_members(self, live: &'a HubLive) -> Element<'a, Message> {
        let t = &self.t.hub;
        let role = live.state.role;
        let can_give = role == Role::Owner && version(&live.state.running) >= GIVES;
        let mut all: Vec<_> = live.state.members.iter().enumerate().collect();
        all.sort_by_cached_key(|(_, member)| flat(&member.name));
        let rows = all.into_iter().map(|(index, member)| {
            let key = member.key;
            if self.hubs.giving == Some(key) {
                let no = small(self.t.actions.cancel, Kind::Secondary, theme::SMALL);
                let yes = small(t.give_sure, Kind::Danger, theme::MEDIUM);
                let name = text((t.give_ask)(&shorten(&member.name, 22))).size(13).width(Fill);
                return row![
                    name,
                    no.on_press(send(HubMessage::AskGive(None))),
                    yes.on_press(send(HubMessage::Give(key))),
                ]
                .spacing(8)
                .align_y(Center)
                .into();
            }
            if self.hubs.editing == Some(Editing::Unguarding(key)) {
                let no = small(self.t.actions.cancel, Kind::Secondary, theme::SMALL);
                let yes = small(t.guard_off, Kind::Danger, theme::MEDIUM);
                let name = text((t.unguard_ask)(&shorten(&member.name, 22))).size(13).width(Fill);
                return row![
                    name,
                    no.on_press(send(HubMessage::Edit(None))),
                    yes.on_press(send(HubMessage::Unguard(key))),
                ]
                .spacing(8)
                .align_y(Center)
                .into();
            }
            // Para quem perdeu o celular.
            let can_free = member.guarded && role > member.role && role >= Role::Admin;
            let unguard = can_free.then(|| {
                let ask = HubMessage::Edit(Some(Editing::Unguarding(key)));
                hinted(tool(Icon::Shield, Kind::Quiet).on_press(send(ask)), t.unguard)
            });
            // Um bot não manda no servidor.
            let give = (can_give && member.role != Role::Owner && !member.made).then(|| {
                let give = tool(Icon::Star, Kind::Quiet);
                hinted(give.on_press(send(HubMessage::AskGive(Some(key)))), t.give)
            });
            let may_rule = role == Role::Owner && member.role != Role::Owner && !member.made;
            let change = may_rule.then(|| {
                let (label, next) = match member.role {
                    Role::Admin => (t.demote, Role::Member),
                    _ => (t.promote, Role::Admin),
                };
                small(label, Kind::Secondary, theme::MEDIUM)
                    .on_press(send(HubMessage::SetRole(key, next)))
            });
            let ban = self.can_rule(live, member).then(|| {
                let ban = tool(Icon::Forbidden, Kind::Quiet);
                hinted(ban.on_press(send(HubMessage::Ban(key))), t.ban)
            });
            let editing = Editing::Member(key);
            let is_open = self.hubs.editing == Some(editing);
            let can_grant = role >= Role::Admin && !live.state.grades.is_empty();
            let tag = can_grant.then(|| {
                let kind = if is_open { Kind::Selected } else { Kind::Quiet };
                let next = (!is_open).then_some(editing);
                hinted(tool(Icon::Tag, kind).on_press(send(HubMessage::Edit(next))), t.grades)
            });
            let grades = (can_grant && is_open).then(|| {
                chips(live.state.grades.iter().map(|grade| {
                    let is_on = member.grades.contains(&grade.id);
                    let next = toggled(&member.grades, grade.id);
                    (grade.name.as_str(), is_on, HubMessage::Grant(key, next))
                }))
            });
            let is_new = Some(key) != self.me && !self.home.friends.has(key) && !member.bot;
            let befriend = (is_new && self.home.friends.is_on).then(|| {
                let add = tool(Icon::Plus, Kind::Quiet);
                let add = add.on_press(Message::Friends(FriendsMessage::AddKey(key)));
                hinted(add, self.t.friends.befriend)
            });
            let line = row![self.member(index, live, member)]
                .push(befriend)
                .push(change)
                .push(tag)
                .push(unguard)
                .push(give)
                .push(ban)
                .spacing(8)
                .align_y(Center);
            column![line].push(grades).spacing(8).into()
        });
        let head = text(t.members).size(14).font(fonts::SEMIBOLD);
        let door = live.state.approval.filter(|_| role >= Role::Admin).map(|approval| {
            let change = |on: bool| send(HubMessage::Approval(!on));
            option(t.open_door, t.open_door_hint, !approval, change)
        });
        let content = column![].push(door).push(self.knocking(live)).push(head).extend(rows);
        content.push(self.banned(live)).spacing(12).into()
    }

    /// Quem está bloqueado. Só aparece para quem pode desbloquear.
    fn banned(self, live: &'a HubLive) -> Option<Element<'a, Message>> {
        if live.state.banned.is_empty() {
            return None;
        }
        let t = &self.t.hub;
        let rows = live.state.banned.iter().map(|member| {
            let name = text(shorten(&member.name, 24)).size(13).font(fonts::SEMIBOLD);
            let words = column![name, caption(code(member.key))].spacing(2).width(Fill);
            let free = small(t.unban, Kind::Secondary, theme::MEDIUM);
            let free = free.on_press(send(HubMessage::Unban(member.key)));
            row![words, free].spacing(8).align_y(Center).into()
        });
        let head = text(t.banned_people).size(14).font(fonts::SEMIBOLD);
        Some(column![line(), head].extend(rows).spacing(12).into())
    }

    /// Quem vê um canal: o botão que abre a escolha e, aberta, as opções.
    fn gate(
        self,
        live: &'a HubLive,
        editing: Editing,
        access: Option<&Access>,
        change: impl Fn(Access) -> HubMessage + 'a,
    ) -> (Option<Element<'a, Message>>, Option<Element<'a, Message>>) {
        if !has_grades(&live.state.running) {
            return (None, None);
        }
        let t = &self.t.hub;
        let access = access.cloned().unwrap_or_default();
        let is_open = self.hubs.editing == Some(editing);
        let kind = match (is_open, &access) {
            (true, _) => Kind::Selected,
            (false, Access::Everyone) => Kind::Quiet,
            (false, Access::Only(_)) => Kind::Secondary,
        };
        let next = (!is_open).then_some(editing);
        let gate = tool(Icon::Lock, kind).on_press(send(HubMessage::Edit(next)));
        let choices = is_open.then(|| {
            let some = match &access {
                Access::Everyone => &[][..],
                Access::Only(some) => some,
            };
            let first = [
                (t.everyone, access == Access::Everyone, change(Access::Everyone)),
                (
                    t.only_admin,
                    access == Access::Only(Vec::new()),
                    change(Access::Only(Vec::new())),
                ),
            ];
            let grades: Vec<_> = live
                .state
                .grades
                .iter()
                .map(|grade| {
                    let next = Access::Only(toggled(some, grade.id));
                    (grade.name.as_str(), some.contains(&grade.id), change(next))
                })
                .collect();
            chips(first.into_iter().chain(grades))
        });
        (Some(hinted(gate, t.who_sees)), choices)
    }

    fn manage_grades(self, live: &'a HubLive) -> Element<'a, Message> {
        let t = &self.t.hub;
        let name = &self.hubs.new_grade;
        let ready = (!name.trim().is_empty()).then(|| send(HubMessage::AddGrade));
        let name = input(t.new_grade, name, |name| send(HubMessage::NewGrade(name)));
        let add = action(self.t.friends.add, Kind::Secondary, theme::SMALL);
        let new = row![name.on_submit_maybe(ready.clone()), add.on_press_maybe(ready)].spacing(8);
        let rows = live.state.grades.iter().map(|grade| {
            let name = text(shorten(&grade.name, 24)).size(14).font(fonts::SEMIBOLD);
            let name = name.style(theme::grade(grade.color)).width(Fill);
            if self.hubs.editing == Some(Editing::DroppingGrade(grade.id)) {
                let no = small(self.t.actions.cancel, Kind::Secondary, theme::SMALL);
                let yes = small(t.drop_sure, Kind::Danger, theme::MEDIUM);
                return row![
                    name,
                    no.on_press(send(HubMessage::Edit(None))),
                    yes.on_press(send(HubMessage::DropGrade(grade.id))),
                ]
                .spacing(8)
                .align_y(Center)
                .into();
            }
            let editing = Editing::Grade(grade.id);
            let is_open = self.hubs.editing == Some(editing);
            let kind = if is_open { Kind::Selected } else { Kind::Quiet };
            let edit = tool(Icon::Pencil, kind);
            let edit = edit.on_press(send(HubMessage::Edit((!is_open).then_some(editing))));
            let ask = HubMessage::Edit(Some(Editing::DroppingGrade(grade.id)));
            let drop = tool(Icon::Close, Kind::Quiet).on_press(send(ask));
            let line = row![name, hinted(edit, t.edit_grade), hinted(drop, t.drop_grade)];
            let line = line.spacing(8).align_y(Center);
            column![line].push(is_open.then(|| self.edit_grade(grade))).spacing(10).into()
        });
        let head = text(t.grades).size(14).font(fonts::SEMIBOLD);
        card(column![head].extend(rows).push(new).spacing(12)).width(Fill).into()
    }

    /// Nome, cor e o que o cargo deixa fazer.
    fn edit_grade(self, grade: &'a Grade) -> Element<'a, Message> {
        let t = &self.t.hub;
        let name = self.hubs.grade_name.trim();
        let is_new = !name.is_empty() && name != grade.name;
        let renamed = Grade { name: name.to_owned(), ..grade.clone() };
        let ready = is_new.then(|| send(HubMessage::ChangeGrade(renamed)));
        let name =
            input(&grade.name, &self.hubs.grade_name, |name| send(HubMessage::GradeName(name)));
        let save = action(t.save, Kind::Primary, theme::SMALL).on_press_maybe(ready.clone());
        let name = row![name.on_submit_maybe(ready), save].spacing(8);
        let colors = (0..Grade::COLORS).map(|color| {
            let swatch = container(space()).width(Fill).height(Fill);
            let swatch = swatch.style(theme::swatch(color, color == grade.color));
            button(swatch)
                .kind(Kind::Quiet)
                .padding(3)
                .width(theme::CONTROL_SMALL)
                .height(theme::CONTROL_SMALL)
                .on_press(send(HubMessage::ChangeGrade(Grade { color, ..grade.clone() })))
                .into()
        });
        let powers = Power::ALL.map(|power| {
            let label = match power {
                Power::Messages => t.power_messages,
                Power::People => t.power_people,
                Power::Channels => t.power_channels,
            };
            super::widgets::option(label, "", grade.powers.contains(&power), move |on| {
                let mut powers = grade.powers.clone();
                powers.retain(|it| *it != power);
                powers.extend(on.then_some(power));
                send(HubMessage::ChangeGrade(Grade { powers, ..grade.clone() }))
            })
        });
        // Um servidor antigo não sabe disto.
        let apart = grade.apart.map(|apart| {
            super::widgets::option(t.grade_apart, "", apart, move |on| {
                send(HubMessage::ChangeGrade(Grade { apart: Some(on), ..grade.clone() }))
            })
        });
        let content = column![name, row(colors).spacing(4)].extend(powers).push(apart);
        let content = content.spacing(12);
        container(content).padding(12).width(Fill).style(theme::inset).into()
    }

    fn leave(self, saved: &'a SavedServer, live: &'a HubLive) -> Element<'a, Message> {
        let t = &self.t.hub;
        let is_inside = live.state.phase == Phase::Open && live.state.role != Role::Owner;
        let button = |label, kind, message| {
            action(label, kind, 0.0).width(Fill).on_press(send(message)).into()
        };
        let buttons = if is_inside {
            vec![
                button(t.erase, Kind::Danger, HubMessage::Leave { erase: true }),
                button(t.leave, Kind::Secondary, HubMessage::Leave { erase: false }),
            ]
        } else if saved.here {
            // Primeiro para de hospedar: a chave dele sai junto da lista.
            Vec::new()
        } else {
            vec![button(t.remove, Kind::Secondary, HubMessage::Remove)]
        };
        column(buttons).spacing(8).into()
    }
}
