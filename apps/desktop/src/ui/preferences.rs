//! Preferências. Tudo vale na hora, sem botão de salvar.

use iced::widget::{column, container, progress_bar, responsive, row, space, text};
use iced::{Center, Element, Fill};
use nekoyobu_audio::Cue;
use nekoyobu_i18n::{Language, Texts};
use nekoyobu_network::{Nat, PublicKey};
use nekoyobu_storage::{Computer, SavedServer, Shortcuts, Sounds, ThemeChoice, Video};
use nekoyobu_window::{Corner, Firewall};

use super::fonts;
use super::frame::bar;
use super::icons::Icon;
use super::loader::loader;
use super::lobby::{self, Lobby};
use super::motion::enter;
use super::profile;
use super::safety::{POLICY, Safety};
use super::share::{self, ShareMessage};
use super::shell::{GAP, SIDE, block};
use super::theme::{self, Kind, Pick, Voice};
use super::widgets::{
    action, alert, avatar, caption, card, columns, field, footer, input, measured, option, scroll,
    segmented, select, shorten, slide, small, title, volume,
};
use crate::app::{
    Carry, CarryMessage, Computers, GameMessage, HubMessage, Hubs, Message, OverlayMessage,
    PhotoMessage, PinForm, PinMessage,
};
use crate::effect::Ready;
use crate::portraits::{Portraits, Shape};
use crate::shortcuts::{Action, name};
use crate::update::{Status, version};

/// A partir destas larguras os cartões ficam lado a lado.
/// O atalho comum de lá usa outra tecla.
const IS_MAC: bool = cfg!(target_os = "macos");
const TWO_COLUMNS: f32 = 1060.0;
const THREE_COLUMNS: f32 = 1500.0;
/// Largura da amostra da imagem larga.
const BANNER: f32 = 200.0;
/// O lugar da foto, com o efeito em volta dela.
const EFFECT: f32 = 200.0;
/// Linhas mais compridas que isto cansam a leitura.
const ONE_COLUMN: f32 = 720.0;
const WIDEST: f32 = 1760.0;

const SITE: &str = "https://nekoyobu.gmaier.com.br/";
const SOURCE: &str = "https://github.com/gabrielmaierbr/Nekoyobu";
const NEWS: &str = "https://github.com/gabrielmaierbr/Nekoyobu/releases/latest";
pub const BOTS: &str = "https://github.com/gabrielmaierbr/Nekoyobu/blob/main/BOTS.md";
pub const TROUBLE: &str = "https://github.com/gabrielmaierbr/Nekoyobu/issues";

/// Como a rede trata quem vem de fora, quando a pessoa pede para ver.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NatTest {
    Running,
    Done(Nat),
}

/// O teste dos servidores, pedido pela pessoa.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServersTest {
    Running,
    /// Se cada um respondeu, na ordem da lista.
    Done(Vec<bool>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Profile,
    Voice,
    Keys,
    Stream,
    /// O jogo aberto e o que aparece por cima dele. Só onde se sabe que há um.
    Games,
    Sounds,
    Look,
    Connection,
    /// O PIN deste perfil e a verificação em duas etapas.
    Security,
    Privacy,
    Updates,
    About,
}

impl Tab {
    /// Quem eu sou, e depois do que mais se muda durante uma chamada ao que quase nunca se muda.
    pub const ALL: [Self; 12] = [
        Self::Profile,
        Self::Voice,
        Self::Keys,
        Self::Stream,
        Self::Games,
        Self::Sounds,
        Self::Look,
        Self::Connection,
        Self::Security,
        Self::Privacy,
        Self::Updates,
        Self::About,
    ];

    /// Sem saber que jogo está aberto, não há o que mostrar por cima dele.
    pub fn shown() -> impl Iterator<Item = Self> {
        let has_games = nekoyobu_video::KNOWS_GAMES;
        Self::ALL.into_iter().filter(move |tab| has_games || *tab != Self::Games)
    }
}

/// A opacidade de sempre, em porcentagem.
const OPACITY: u16 = 70;

/// Um canto do jogo, com o nome dele.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Place(Corner, &'static str);

impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.1)
    }
}

/// O dia, no jeito de quem lê.
fn day(at: u64) -> String {
    nekoyobu_window::local_moment(at)
        .map_or_else(String::new, |it| format!("{:02}/{:02}/{}", it.day, it.month, it.year))
}

/// Pergunta antes de tirar um computador da conta.
pub fn unlink<'a>(
    t: &'a Texts,
    (key, name): (PublicKey, &str),
    frost: Option<&iced::widget::image::Handle>,
) -> Element<'a, Message> {
    let s = &t.settings;
    let close = Message::Carry(CarryMessage::AskUnlink(None));
    let buttons = footer(
        action(t.actions.cancel, Kind::Secondary, theme::MEDIUM).on_press(close.clone()),
        action(s.unlink, Kind::Danger, theme::MEDIUM)
            .on_press(Message::Carry(CarryMessage::Unlink(key))),
    );
    let content = column![
        text((s.unlink_ask)(&shorten(name, 24))).size(18).font(fonts::BOLD),
        super::widgets::quiet(s.unlink_text),
        buttons
    ];
    let content = card(content.spacing(14)).width(Fill);
    super::dialog::over(frost, container(content).width(440), Some(close))
}

#[derive(Clone, Copy)]
pub struct Preferences<'a> {
    pub t: &'a Texts,
    pub tab: Tab,
    pub dark: bool,
    pub language: Language,
    pub theme: ThemeChoice,
    pub nickname: &'a str,
    pub portraits: &'a Portraits,
    /// A última imagem escolhida não abriu.
    pub bad_photo: bool,
    pub sounds: &'a Sounds,
    pub shortcuts: &'a Shortcuts,
    /// Esperando as teclas desta ação.
    pub recording: Option<Action>,
    /// A ação que acabou de perder o atalho para outra.
    pub robbed: Option<Action>,
    pub devices: Lobby<'a>,
    pub video: &'a Video,
    /// Os amigos veem o jogo aberto.
    pub show_game: bool,
    /// E o que ouço no Spotify.
    pub show_music: bool,
    /// Para a verificação em duas etapas de cada um.
    pub servers: &'a [SavedServer],
    pub hubs: &'a Hubs,
    /// Mostrar quem fala por cima do jogo: o canto e a opacidade. `None` desligado.
    pub overlay: Option<(Corner, u8)>,
    /// Os que podem usar a conta. Vazio enquanto não vinculei nenhum.
    pub computers: &'a Computers,
    /// A frase do perfil, enquanto se escreve.
    pub phrase: &'a str,
    /// Nomes das placas de vídeo.
    pub cards: &'a [String],
    pub auto_update: bool,
    pub update: &'a Status,
    /// Com uma sala aberta, trocar o programa sai dela e volta.
    pub in_call: bool,
    /// Fechar a janela deixa o programa na bandeja. `None` quando não há bandeja.
    pub to_tray: Option<bool>,
    /// O programa abre junto com o computador.
    pub starts: bool,
    /// Buscar a prévia dos links que mando.
    pub previews: bool,
    /// Nos canais de voz da tela inicial, só quem é amigo.
    pub only_friends: bool,
    /// O meu ID, e se acabou de ser copiado.
    pub code: Option<&'a str>,
    pub code_copied: Option<std::time::Instant>,
    /// Resultado do último teste.
    pub servers_test: Option<&'a ServersTest>,
    pub nat: Option<NatTest>,
    pub carrying: &'a Carry,
    pub pin_form: Option<&'a PinForm>,
    pub has_pin: bool,
    pub safety: Safety<'a>,
    /// O medidor só existe com o microfone aberto.
    pub show_level: bool,
}

impl<'a> Preferences<'a> {
    pub fn view(self) -> Element<'a, Message> {
        let t = &self.t.settings;
        let top = row![lobby::back(t.back).on_press(Message::CloseSettings), title(t.title)]
            .spacing(12)
            .align_y(Center);
        let side = responsive(move |size| {
            // Em uma janela baixa, todas continuam à vista.
            let gap = if size.height < 480.0 { 2.0 } else { 4.0 };
            #[allow(clippy::cast_precision_loss)]
            let count = Tab::shown().count() as f32;
            let height = ((size.height - 24.0 - gap * (count - 1.0)) / count).floor();
            let height = height.clamp(26.0, theme::CONTROL);
            let tabs = Tab::shown().map(|tab| {
                let (icon, label) = match tab {
                    Tab::Profile => (Icon::Person, t.profile),
                    Tab::Voice => (Icon::Mic, t.voice),
                    Tab::Keys => (Icon::Keyboard, self.t.keys.tab),
                    Tab::Stream => (Icon::Screen, self.t.share.settings),
                    Tab::Games => (Icon::Game, self.t.over.games),
                    Tab::Sounds => (Icon::Sound, t.sounds),
                    Tab::Look => (Icon::Gear, t.look),
                    Tab::Connection => (Icon::Pulse, t.connection),
                    Tab::Security => (Icon::Lock, t.security),
                    Tab::Privacy => (Icon::Shield, self.t.safety.tab),
                    Tab::Updates => (Icon::Refresh, self.t.update.tab),
                    Tab::About => (Icon::Heart, self.t.about.tab),
                };
                super::widgets::tab(icon, label, tab == self.tab, height)
                    .width(Fill)
                    .on_press(Message::Tab(tab))
                    .into()
            });
            container(column(tabs).spacing(gap)).padding(12).into()
        });
        let side = container(block(side)).width(SIDE);
        let body = responsive(move |size| {
            let is_wide = size.width > TWO_COLUMNS;
            let page = match self.tab {
                Tab::Profile => self.profile(is_wide),
                Tab::Voice => self.voice(is_wide),
                Tab::Sounds => self.sounds(size.width),
                Tab::Keys => self.keys(is_wide),
                Tab::Stream => self.stream(is_wide),
                Tab::Games => self.games(is_wide),
                Tab::Security => self.security(is_wide),
                Tab::Look => self.look(is_wide),
                Tab::Connection => self.connection(is_wide),
                Tab::Privacy => {
                    Self::page(title(self.t.safety.tab), is_wide, self.safety.cards(self.t))
                }
                Tab::Updates => self.updates(is_wide),
                Tab::About => self.about(is_wide),
            };
            let page = column![].push(page).spacing(16).max_width(if is_wide {
                WIDEST
            } else {
                ONE_COLUMN
            });
            scroll(page)
        });
        let body = row![side, enter(10 + self.tab as u64, body)].spacing(GAP);
        let body = container(body).padding(iced::Padding::new(GAP).top(0));
        column![bar(top), body].into()
    }

    /// Título e cartões.
    fn page(
        heading: impl Into<Element<'a, Message>>,
        is_wide: bool,
        cards: [Vec<Element<'a, Message>>; 2],
    ) -> Element<'a, Message> {
        column![heading.into(), columns(is_wide, cards)].spacing(16).into()
    }

    /// Como os outros me veem, e como me acham.
    fn profile(self, is_wide: bool) -> Element<'a, Message> {
        let t = &self.t.settings;
        let face = avatar(self.nickname, 0, 80.0, Voice::Quiet, self.portraits.of(None));
        let send = Message::Photo;
        let choose = small(t.photo_choose, Kind::Secondary, theme::LARGE);
        let remove = self.portraits.mine().0.map(|_| {
            let remove = small(t.photo_remove, Kind::Quiet, theme::MEDIUM);
            remove.on_press(send(PhotoMessage::Remove))
        });
        let buttons = row![choose.on_press(send(PhotoMessage::Choose))].push(remove).spacing(8);
        let trouble =
            self.bad_photo.then(|| caption(t.photo_bad).style(theme::tinted(|c| c.danger)));
        let words = column![text(t.photo).size(14).font(super::fonts::SEMIBOLD), buttons];
        // O efeito cabe em volta da foto, do tamanho que os outros veem.
        let face = super::halo::halo(face, self.portraits.effect(None));
        let face = container(face).center(EFFECT).clip(true);
        let words = column![words.push(trouble).spacing(8), self.effect()].spacing(16);
        let photo = row![face, words.width(Fill)].spacing(16).align_y(Center);
        let banner = profile::banner(self.portraits.banner(None), 0, theme::RADIUS.into());
        let banner = container(banner).width(BANNER).height(BANNER / Shape::Wide.ratio());
        let choose = small(t.photo_choose, Kind::Secondary, theme::LARGE);
        let remove = self.portraits.my_banner().still.map(|_| {
            let remove = small(t.banner_remove, Kind::Quiet, theme::MEDIUM);
            remove.on_press(send(PhotoMessage::RemoveBanner))
        });
        let buttons =
            row![choose.on_press(send(PhotoMessage::ChooseBanner))].push(remove).spacing(8);
        let words = column![text(t.banner).size(14).font(super::fonts::SEMIBOLD), buttons];
        let banner = row![banner, words.spacing(8)].spacing(16).align_y(Center);
        let name = input(self.t.home.nickname_hint, self.nickname, Message::Nickname)
            .on_submit(Message::Persist);
        let later = self.in_call.then(|| caption(t.name_later));
        let name = column![field(t.name, name)].push(later).spacing(6);
        let phrase = input(t.phrase_hint, self.phrase, Message::Phrase).on_submit(Message::Persist);
        let phrase = field(t.phrase, phrase);
        let who = card(column![photo, banner, name, phrase].spacing(20)).width(Fill);
        let f = &self.t.friends;
        let id = self.code.map(|code| {
            let line = super::friends::id_line(self.t, code, self.code_copied, theme::CONTROL);
            card(column![line, caption(f.id_hint)].spacing(6)).width(Fill).into()
        });
        let music = option(self.t.moods.show_music, "", self.show_music, Message::ShowMusic);
        let music = card(music).width(Fill).into();
        let right = id.into_iter().chain([music, self.others(), self.carry()]).collect();
        Self::page(title(t.profile), is_wide, [vec![who.into()], right])
    }

    /// O que há em volta da foto: nada, um pronto ou um que a pessoa criou.
    fn effect(self) -> Element<'a, Message> {
        let t = &self.t.settings;
        let send = |message| Message::Photo(message);
        let mine = self.portraits.my_effect();
        let has_one = mine.still.is_some();
        let ready = mine.motion.as_ref().and_then(|motion| Ready::of(motion));
        let chip = |label, is_on, message| {
            let kind = if is_on { Kind::Selected } else { Kind::Secondary };
            small(label, kind, theme::SMALL).on_press(send(message)).into()
        };
        let none = chip(t.effect_none, !has_one, PhotoMessage::Effect(None));
        let all = Ready::ALL
            .map(|it| chip(it.name(self.t), ready == Some(it), PhotoMessage::Effect(Some(it))));
        let own = chip(t.effect_own, has_one && ready.is_none(), PhotoMessage::ChooseEffect);
        let template = small(t.effect_template, Kind::Quiet, theme::MEDIUM);
        let template = template.on_press(send(PhotoMessage::Template)).into();
        let all = [none].into_iter().chain(all).chain([own, template]);
        let all = row(all).spacing(8).wrap();
        let name = text(t.effect).size(14).font(super::fonts::SEMIBOLD);
        column![name, all.vertical_spacing(8)].spacing(8).into()
    }

    /// Os outros perfis deste computador.
    fn others(self) -> Element<'a, Message> {
        let p = &self.t.profiles;
        let head = text(p.head).size(14).font(super::fonts::SEMIBOLD).width(Fill);
        let switch = (!self.in_call).then_some(Message::SwitchProfile);
        let switch = action(p.switch, Kind::Secondary, theme::LARGE).on_press_maybe(switch);
        card(row![head, switch].spacing(16).align_y(Center)).width(Fill).into()
    }

    /// Pôr, trocar ou tirar o PIN deste perfil.
    fn pin(self) -> Element<'a, Message> {
        let (p, send) = (&self.t.profiles, Message::Pin);
        let head = text(p.pin).size(14).font(super::fonts::SEMIBOLD);
        let Some(form) = self.pin_form else {
            let label = if self.has_pin { p.pin_change } else { p.pin_put };
            let (words, color): (_, Pick) = if self.has_pin {
                (self.t.settings.is_on, |c| c.success)
            } else {
                (self.t.settings.is_off, |c| c.secondary)
            };
            let words = column![head, caption(words).style(theme::tinted(color))].spacing(2);
            let put = action(label, Kind::Secondary, theme::LARGE);
            let put = put.on_press(send(PinMessage::Open));
            let drop = self.has_pin.then(|| {
                let drop = action(p.pin_drop, Kind::Quiet, theme::LARGE);
                drop.on_press(send(PinMessage::AskRemove))
            });
            let line = row![words.width(Fill)].push(drop).push(put).spacing(8).align_y(Center);
            return card(line).width(Fill).into();
        };
        if form.drops {
            let ready = (!form.old.is_empty()).then(|| send(PinMessage::Remove));
            let old = input(p.pin_old, &form.old, move |old| send(PinMessage::Old(old)));
            let old = old.secure(true).on_submit_maybe(ready.clone());
            let trouble = form.trouble.map(|trouble| {
                caption(super::gate::trouble(self.t, trouble)).style(theme::tinted(|c| c.danger))
            });
            let buttons = footer(
                action(self.t.actions.cancel, Kind::Quiet, theme::MEDIUM)
                    .on_press(send(PinMessage::Close)),
                action(p.pin_drop, Kind::Primary, theme::LARGE).on_press_maybe(ready),
            );
            let content = column![head, old].push(trouble).push(buttons).spacing(12);
            return card(content).width(Fill).into();
        }
        let is_ready = !form.new.is_empty()
            && form.new == form.again
            && (!self.has_pin || !form.old.is_empty());
        let save = is_ready.then(|| send(PinMessage::Save));
        let old = self.has_pin.then(|| {
            input(p.pin_old, &form.old, move |old| send(PinMessage::Old(old))).secure(true)
        });
        let new = input(p.pin_new, &form.new, move |new| send(PinMessage::New(new))).secure(true);
        let again = input(p.pin_again, &form.again, move |new| send(PinMessage::Again(new)));
        let again = again.secure(true).on_submit_maybe(save.clone());
        let trouble = form.trouble.map(|trouble| {
            caption(super::gate::trouble(self.t, trouble)).style(theme::tinted(|c| c.danger))
        });
        let buttons = footer(
            action(self.t.actions.cancel, Kind::Quiet, theme::MEDIUM)
                .on_press(send(PinMessage::Close)),
            action(self.t.hub.save, Kind::Primary, theme::MEDIUM).on_press_maybe(save),
        );
        let note = caption(p.pin_note).style(theme::tinted(|c| c.warning));
        let content = column![head].push(old).push(new).push(again).push(trouble).push(note);
        card(content.push(buttons).spacing(12)).width(Fill).into()
    }

    /// Um dos computadores que podem usar a conta.
    fn computer(self, (key, it, is_here): &'a (PublicKey, Computer, bool)) -> Element<'a, Message> {
        let t = &self.t.settings;
        let detail = match (is_here, self.computers.is_main) {
            (true, true) => t.link_here.to_owned(),
            (true, false) => t.link_guest.to_owned(),
            _ => (t.link_since)(&day(it.since)),
        };
        let icon = super::icons::icon(Icon::Screen, 18.0, |c| c.secondary);
        let words = column![text(shorten(&it.name, 28)).size(14), caption(detail)].spacing(1);
        let unlink = (self.computers.is_main && !is_here).then(|| {
            let ask = Message::Carry(CarryMessage::AskUnlink(Some(*key)));
            small(t.unlink, Kind::Secondary, theme::MEDIUM).on_press(ask)
        });
        let line = row![icon, words.width(Fill)].push(unlink).spacing(12).align_y(Center);
        container(line).padding([8, 12]).width(Fill).style(theme::inset).into()
    }

    /// Sair deste computador com o perfil, ou chegar com ele.
    fn carry(self) -> Element<'a, Message> {
        let (t, send) = (&self.t.settings, Message::Carry);
        let head = text(t.carry).size(14).font(super::fonts::SEMIBOLD);
        let content = match self.carrying {
            Carry::Idle => {
                let import = action(t.carry_in, Kind::Secondary, theme::LARGE);
                let import =
                    import.on_press_maybe((!self.in_call).then(|| send(CarryMessage::Import)));
                let all = self.computers.all.iter().map(|it| self.computer(it)).collect::<Vec<_>>();
                let all = (!all.is_empty()).then(|| column(all).spacing(4));
                let content = column![head].push(all);
                // Só o principal muda a lista, e só a cópia dele serve para alguma coisa.
                if self.computers.is_main {
                    let link = action(t.link, Kind::Secondary, theme::LARGE);
                    let copy = small(t.carry_out, Kind::Quiet, theme::LARGE);
                    content
                        .push(footer(import, link.on_press(send(CarryMessage::Link))))
                        .push(copy.on_press(send(CarryMessage::Export)))
                } else {
                    content.push(footer(space(), import))
                }
            }
            Carry::Naming(name) => {
                let ready = (!name.trim().is_empty()).then(|| send(CarryMessage::Make));
                let typed = input(t.link_name, name, move |name| send(CarryMessage::Name(name)))
                    .on_submit_maybe(ready.clone());
                column![head, field(t.link_name, typed)].push(footer(
                    action(self.t.actions.cancel, Kind::Quiet, theme::MEDIUM)
                        .on_press(send(CarryMessage::Close)),
                    action(t.link, Kind::Primary, theme::LARGE).on_press_maybe(ready),
                ))
            }
            Carry::Saved { code, copied, links } => {
                let f = &self.t.friends;
                let copy = send(CarryMessage::Copy);
                let copy = super::done::done(Icon::Copy, *copied, f.copy, theme::CONTROL, copy);
                let code = text(code).size(18).font(super::fonts::BOLD).width(Fill);
                let words = column![
                    caption(t.carry_code),
                    row![code, copy].spacing(12).align_y(Center),
                    caption(t.carry_note).style(theme::tinted(|c| c.warning)),
                ];
                let hint = links.then(|| text(t.link_hint).size(14));
                let back = action(t.back, Kind::Secondary, theme::MEDIUM);
                let back = back.on_press(send(CarryMessage::Close));
                column![head].push(hint).push(words.spacing(4)).push(back)
            }
            Carry::Opening { code, is_wrong, .. } => {
                let typed = input(t.carry_code, code, move |code| send(CarryMessage::Code(code)))
                    .on_submit(send(CarryMessage::Open));
                let wrong =
                    is_wrong.then(|| caption(t.carry_wrong).style(theme::tinted(|c| c.danger)));
                let open =
                    (!code.trim().is_empty() && !self.in_call).then(|| send(CarryMessage::Open));
                column![head, typed].push(wrong).push(footer(
                    action(self.t.actions.cancel, Kind::Quiet, theme::MEDIUM)
                        .on_press(send(CarryMessage::Close)),
                    action(t.carry_in, Kind::Primary, theme::LARGE).on_press_maybe(open),
                ))
            }
        };
        card(content.spacing(12)).width(Fill).into()
    }

    fn voice(self, is_wide: bool) -> Element<'a, Message> {
        let microphone = card(lobby::microphone(self.devices, self.show_level, true));
        let listening = card(lobby::listening(self.devices, true));
        let t = &self.t.lobby;
        let before = option(t.show_before, "", !self.devices.skips, |on| Message::SkipLobby(!on));
        let cards = [vec![microphone.into()], vec![listening.into(), card(before).into()]];
        Self::page(title(self.t.settings.voice), is_wide, cards)
    }

    fn sounds(self, width: f32) -> Element<'a, Message> {
        let t = &self.t.settings;
        let switch =
            option(t.play_sounds, t.play_sounds_hint, self.sounds.enabled, Message::SoundsEnabled);
        let volume = volume(t.volume, self.sounds.volume.into(), 100, |now| {
            Message::SoundsVolume(u8::try_from(now).unwrap_or(100))
        });
        let c = &self.t.cues;
        let cues = [
            (Cue::MicOff, c.mic_off),
            (Cue::MicOn, c.mic_on),
            (Cue::DeafenOn, c.deafen_on),
            (Cue::DeafenOff, c.deafen_off),
            (Cue::CallJoinSelf, c.join_self),
            (Cue::CallLeaveSelf, c.leave_self),
            (Cue::CallJoinPeer, c.join_peer),
            (Cue::CallLeavePeer, c.leave_peer),
            (Cue::CallEnded, c.ended),
            (Cue::FriendCall, c.friend_call),
            (Cue::JoinRequest, c.join_request),
            (Cue::FriendRequest, c.friend_request),
            (Cue::ScreenStartPeer, c.share_peer),
            (Cue::ScreenStopPeer, c.unshare_peer),
            (Cue::ScreenStopSelf, c.unshare_self),
            (Cue::ScreenAudioOffSelf, c.sound_off),
            (Cue::ScreenAudioOnSelf, c.sound_on),
            (Cue::CameraOnSelf, c.camera_on_self),
            (Cue::CameraOffSelf, c.camera_off_self),
            (Cue::CameraOnPeer, c.camera_on),
            (Cue::CameraOffPeer, c.camera_off),
            (Cue::FileOffer, c.file_offer),
            (Cue::FileComplete, c.file_done),
            (Cue::MessageGroup, c.message_all),
            (Cue::MessagePrivate, c.message_private),
        ];
        let cues = cues.into_iter().map(|(cue, name)| {
            let listen = super::widgets::small(t.listen, Kind::Secondary, theme::SMALL)
                .on_press(Message::TryCue(cue));
            row![text(name).size(14).width(Fill), listen].align_y(Center).into()
        });
        // Em quantas colunas a lista couber, lida de cima para baixo.
        let count = if width > THREE_COLUMNS { 3 } else { 1 + usize::from(width > TWO_COLUMNS) };
        let mut cues: Vec<_> = cues.collect();
        let each = cues.len().div_ceil(count);
        let mut lists = row![].spacing(40);
        while !cues.is_empty() {
            let rest = cues.split_off(each.min(cues.len()));
            lists = lists.push(column(cues).spacing(8).width(Fill));
            cues = rest;
        }
        column![title(t.sounds), card(column![switch, volume].spacing(16)), card(lists)]
            .spacing(16)
            .into()
    }

    fn keys(self, is_wide: bool) -> Element<'a, Message> {
        let t = &self.t.keys;
        let is_push = self.shortcuts.push_to_talk;
        let modes = [(false, t.open), (true, t.push)];
        let mode = field(t.mode, segmented(modes, &is_push, Message::PushToTalk));
        let missing = (is_push && Action::Talk.combo(self.shortcuts).is_none())
            .then(|| alert(|c| c.warning, "", t.missing, None));
        let label = |action| match action {
            Action::Talk => t.talk,
            Action::ToggleMic => t.toggle_mic,
            Action::ToggleDeafen => t.toggle_all,
        };
        let all = Action::ALL.into_iter().filter(|action| is_push || *action != Action::Talk);
        let rows = all.map(|action| {
            let combo = action.combo(self.shortcuts);
            let (words, kind) = if self.recording == Some(action) {
                (t.press.to_owned(), Kind::Selected)
            } else {
                let name = combo.map(|combo| name(&combo, self.t));
                (name.unwrap_or_else(|| t.choose.to_owned()), Kind::Secondary)
            };
            let words = shorten(&words, 26);
            let choose = super::button::button(iced::widget::center(
                text(words).size(13).font(super::fonts::SEMIBOLD),
            ))
            .kind(kind)
            .padding([0, theme::BUTTON_PADDING])
            .width(theme::LARGE)
            .height(theme::CONTROL)
            .on_press(Message::Record(action));
            let clear =
                super::button::button(iced::widget::center(super::button::mark(Icon::Close, 11.0)))
                    .kind(Kind::Quiet)
                    .padding(0)
                    .width(theme::CONTROL)
                    .height(theme::CONTROL)
                    .on_press_maybe(combo.is_some().then_some(Message::ClearShortcut(action)));
            let clear = super::call::hinted(clear, t.clear);
            row![text(label(action)).size(14).width(Fill), choose, clear]
                .spacing(8)
                .align_y(Center)
                .into()
        });
        let robbed = self.robbed.map(|action| caption((t.moved)(label(action))));
        // O aviso some no mesmo grupo, para não tirar o foco de quem usa o teclado.
        let mode = column![column![mode].push(missing).spacing(16), column(rows).spacing(12)];
        let left = card(mode.push(robbed).spacing(20)).into();
        let fixed = [
            (if IS_MAC { "Command + M" } else { "Ctrl + M" }, t.toggle_mic),
            (if IS_MAC { "Command + D" } else { "Ctrl + D" }, t.toggle_all),
            ("Esc", t.window_escape),
            ("Tab", t.window_tab),
            (t.enter, t.window_enter),
            ("Shift + F10", t.window_menu),
        ];
        let fixed = fixed.into_iter().map(|(keys, what)| {
            let keys = container(text(keys).size(12).font(super::fonts::SEMIBOLD))
                .padding([4, 10])
                .style(theme::inset);
            row![text(what).size(14).width(Fill), keys].spacing(8).align_y(Center).into()
        });
        let words =
            column![text(t.window).size(14).font(super::fonts::BOLD), caption(t.window_hint)];
        let right = card(column![words.spacing(2), column(fixed).spacing(12)].spacing(16)).into();
        Self::page(title(t.tab), is_wide, [vec![left], vec![right]])
    }

    fn stream(self, is_wide: bool) -> Element<'a, Message> {
        let t = &self.t.share;
        let send = |limit| Message::Share(ShareMessage::Upload(limit));
        let bar = slide(Video::UPLOAD, self.video.upload, 5, send);
        let usual = send(Video::default().upload);
        let upload = measured(t.upload, format!("{} Mbps", self.video.upload), 88.0, usual, bar);
        let format = share::format(self.t, self.video);
        let picture =
            column![share::quality(self.t, self.video), share::bitrate(self.t, self.video)];
        let picture = card(picture.spacing(16));
        let encoding = column![format, share::encoder(self.t, self.video, self.cards)].spacing(16);
        let right = vec![card(encoding).into()];
        let cards = [vec![picture.into(), card(upload).into()], right];
        Self::page(title(t.settings), is_wide, cards)
    }

    /// O jogo aberto: sugerir a janela dele, mostrar aos amigos e quem fala por cima.
    fn games(self, is_wide: bool) -> Element<'a, Message> {
        let (t, o) = (&self.t.share, &self.t.over);
        let send = Message::Game;
        let suggest = option(t.suggest, t.suggest_hint, self.video.suggest_games, |on| {
            Message::Game(GameMessage::Suggest(on))
        });
        let ignored = self.video.not_games.iter().rev().map(|program| {
            let name = text(shorten(program, 30)).size(13).width(Fill);
            let drop = small(self.t.friends.yes_remove, Kind::Quiet, theme::SMALL)
                .on_press(send(GameMessage::Allow(program.clone())));
            row![name, drop].align_y(Center).into()
        });
        let ignored: Vec<_> = ignored.collect();
        let show = option(self.t.moods.show_game, "", self.show_game, |on| {
            Message::Game(GameMessage::Show(on))
        });
        let list =
            (!ignored.is_empty()).then(|| column![caption(t.not_games)].extend(ignored).spacing(4));
        let found = card(column![suggest, show].push(list).spacing(14)).width(Fill).into();
        let [over, sample] = self.overlay();
        let sample = sample.into_iter().collect();
        let left = std::iter::once(found).chain(over).collect();
        Self::page(title(o.games), is_wide, [left, sample])
    }

    /// Quem fala, por cima do jogo, e uma amostra de como fica.
    fn overlay(self) -> [Option<Element<'a, Message>>; 2] {
        let (t, send) = (&self.t.over, Message::Overlay);
        let on = option(t.on, t.on_hint, self.overlay.is_some(), move |on| {
            send(OverlayMessage::Enable(on))
        });
        let Some((corner, opacity)) = self.overlay else {
            return [Some(card(on).width(Fill).into()), None];
        };
        let name = |corner| match corner {
            Corner::TopLeft => t.top_left,
            Corner::TopRight => t.top_right,
            Corner::BottomLeft => t.bottom_left,
            Corner::BottomRight => t.bottom_right,
        };
        let all = Corner::ALL.map(|corner| Place(corner, name(corner)));
        let place = select(all.to_vec(), Some(Place(corner, name(corner))), move |place| {
            send(OverlayMessage::Corner(place.0))
        });
        let fade =
            move |opacity: u16| send(OverlayMessage::Opacity(u8::try_from(opacity).unwrap_or(100)));
        let bar = slide(30..=100, u16::from(opacity), 5, fade);
        let bar = measured(t.opacity, format!("{opacity}%"), 53.0, fade(OPACITY), bar);
        let look = card(column![on, field(t.place, place), bar].spacing(16)).width(Fill);
        let people = [self.nickname, t.friend];
        let sample = super::overlay::sample(people, corner, f32::from(opacity) / 100.0);
        let head = text(t.sample).size(14).font(fonts::SEMIBOLD);
        let sample = card(column![head, sample].spacing(12)).width(Fill);
        [Some(look.into()), Some(sample.into())]
    }

    /// O PIN deste perfil, e a verificação em duas etapas de cada servidor.
    fn security(self, is_wide: bool) -> Element<'a, Message> {
        let t = &self.t.hub;
        let head = text(t.guard).size(14).font(fonts::SEMIBOLD);
        let mut rows: Vec<Element<'a, Message>> = Vec::new();
        for (index, (saved, live)) in self.servers.iter().zip(&self.hubs.lives).enumerate() {
            let Some(rules) = live.state.rules else { continue };
            let (words, color): (_, Pick) = if rules.guarded {
                (self.t.settings.is_on, |c| c.success)
            } else {
                (self.t.settings.is_off, |c| c.secondary)
            };
            let label = if rules.guarded { t.guard_off } else { t.guard_on };
            let turn = small(label, Kind::Secondary, theme::SMALL)
                .on_press(Message::Hub(HubMessage::GuardOf(index)));
            let words = column![
                text(shorten(&saved.name, 28)).size(14),
                caption(words).style(theme::tinted(color))
            ];
            let line = row![words.spacing(1).width(Fill), turn].spacing(12).align_y(Center);
            rows.push(container(line).padding([8, 12]).width(Fill).style(theme::inset).into());
        }
        let none = rows.is_empty().then(|| super::widgets::quiet(self.t.settings.guard_none));
        let guard = column![column![head, caption(t.guard_hint)].spacing(2)].push(none);
        let guard = card(guard.push(column(rows).spacing(6)).spacing(12)).width(Fill);
        let cards = [vec![self.pin()], vec![guard.into()]];
        Self::page(title(self.t.settings.security), is_wide, cards)
    }

    fn connection(self, is_wide: bool) -> Element<'a, Message> {
        let t = &self.t.settings;
        let previews = option(t.previews, t.previews_hint, self.previews, Message::Previews);
        let head = row![
            text(t.servers).size(14).font(fonts::SEMIBOLD).width(Fill),
            action(t.meeting_test, Kind::Secondary, theme::LARGE).on_press_maybe(
                (!matches!(self.servers_test, Some(ServersTest::Running)))
                    .then_some(Message::TestServers)
            ),
        ]
        .spacing(16)
        .align_y(Center);
        let result = self.servers_test.map(|test| match test {
            ServersTest::Running => column![caption(t.testing)],
            ServersTest::Done(works) => {
                let names = [t.server_main, t.server_backup];
                let lines = names.iter().zip(works).map(|(name, works)| {
                    let status = if *works {
                        caption(t.server_ok).style(theme::tinted(|c| c.success))
                    } else {
                        caption(t.server_bad).style(theme::tinted(|c| c.warning))
                    };
                    row![caption(*name), space::horizontal(), status].into()
                });
                column(lines).spacing(4)
            }
        });
        let servers = column![head].push(result).spacing(12);
        // Nome, como está e o que dá para fazer, sempre do mesmo jeito.
        let line = |name, status: Option<(&'a str, Pick)>, button| {
            let status = status.map(|(words, color)| caption(words).style(theme::tinted(color)));
            let words = column![text(name).size(14).font(fonts::SEMIBOLD)].push(status).spacing(4);
            card(row![words.width(Fill), button].spacing(16).align_y(Center)).width(Fill).into()
        };
        let nat: (&str, Pick) = match self.nat {
            None => (t.nat_unknown, |c| c.secondary),
            Some(NatTest::Running) => (t.testing, |c| c.secondary),
            Some(NatTest::Done(Nat::Open)) => (t.nat_open, |c| c.success),
            Some(NatTest::Done(Nat::Moderate)) => (t.nat_moderate, |c| c.success),
            Some(NatTest::Done(Nat::Unsure)) => (t.nat_unsure, |c| c.warning),
            Some(NatTest::Done(Nat::Strict)) => (t.nat_strict, |c| c.warning),
            Some(NatTest::Done(Nat::Blocked)) => (t.nat_blocked, |c| c.danger),
        };
        let check = action(t.check, Kind::Secondary, theme::LARGE)
            .on_press_maybe((self.nat != Some(NatTest::Running)).then_some(Message::CheckNat));
        let nat = line(t.nat, Some(nat), check);
        // Nos outros sistemas não há o que perguntar.
        let firewall = cfg!(windows).then(|| {
            let (status, label): ((&str, Pick), _) = match self.devices.firewall {
                Firewall::Open => ((t.firewall_ok, |c| c.success), t.check),
                Firewall::Unasked => ((t.firewall_no, |c| c.warning), t.firewall_allow),
                Firewall::Blocked => ((t.firewall_blocked, |c| c.warning), t.firewall_open),
            };
            let button = action(label, Kind::Secondary, theme::LARGE);
            line(t.firewall, Some(status), button.on_press(Message::AllowFirewall))
        });
        let left = [card(servers).into(), nat].into_iter().chain(firewall).collect();
        let open = action(t.show_log, Kind::Secondary, theme::LARGE);
        let log = line(t.connection_log, None, open.on_press(Message::ConnectionLog));
        let cards = [left, vec![card(previews).into(), log]];
        Self::page(title(t.connection), is_wide, cards)
    }

    fn updates(self, is_wide: bool) -> Element<'a, Message> {
        let t = &self.t.update;
        let status = match self.update {
            Status::Unknown => None,
            Status::Unavailable => Some(t.unavailable.to_owned()),
            Status::Checking => Some(t.checking.to_owned()),
            Status::Latest => Some(t.latest.to_owned()),
            Status::Failed => Some(t.failed.to_owned()),
            Status::Found(version) => Some((t.found)(version)),
            Status::Downloading(version, percent) => {
                Some((t.downloading)(version, &percent.to_string()))
            }
            Status::Ready(version) => Some((t.ready)(version)),
            Status::NotInstalled => Some(t.not_installed.to_owned()),
        };
        // O mesmo botão, no mesmo lugar e do mesmo tamanho.
        let button = match self.update {
            Status::Ready(_) => {
                action(t.install, Kind::Primary, theme::LARGE).on_press(Message::InstallUpdate)
            }
            Status::Found(_) => {
                action(t.get, Kind::Primary, theme::LARGE).on_press(Message::DownloadUpdate)
            }
            Status::Downloading(..) => action(t.getting, Kind::Secondary, theme::LARGE),
            status => action(t.check, Kind::Secondary, theme::LARGE)
                .on_press_maybe((*status != Status::Checking).then_some(Message::LookForUpdate)),
        };
        let version = row![
            text((t.version)(version())).size(14).font(super::fonts::BOLD).width(Fill),
            button
        ]
        .align_y(Center);
        let is_ready = matches!(self.update, Status::Ready(_));
        let comes_back = (is_ready && self.in_call).then(|| caption(t.comes_back));
        let updates = column![version]
            .push(status.map(|status| {
                let is_busy = matches!(self.update, Status::Checking | Status::Downloading(..));
                let cat = is_busy.then(|| loader(44.0));
                row![].push(cat).push(text(status).size(14)).spacing(12).align_y(Center)
            }))
            .push(match self.update {
                Status::Downloading(_, percent) => Some(
                    progress_bar(0.0..=100.0, f32::from(*percent)).girth(6).style(theme::meter),
                ),
                _ => None,
            })
            .push(comes_back)
            .push(option(t.auto, t.auto_hint, self.auto_update, Message::AutoUpdate))
            .spacing(16);
        let news = Self::link(t.news, t.news_hint, t.see_news, NEWS);
        Self::page(title(t.tab), is_wide, [vec![card(updates).into()], vec![news]])
    }

    /// Um assunto com o botão que abre a página dele.
    fn link(
        name: &'a str,
        detail: &'a str,
        button: &'a str,
        page: &'static str,
    ) -> Element<'a, Message> {
        let detail = (!detail.is_empty()).then(|| caption(detail));
        let words = column![text(name).size(14).font(super::fonts::BOLD)].push(detail);
        let open = action(button, Kind::Secondary, theme::LARGE).on_press(Message::OpenPage(page));
        card(row![words.spacing(2).width(Fill), open].spacing(16).align_y(Center)).into()
    }

    fn about(self, is_wide: bool) -> Element<'a, Message> {
        let t = &self.t.about;
        let name = column![
            text("Nekoyobu").size(22).font(super::fonts::BOLD),
            caption((self.t.update.version)(version())),
        ];
        let who = row![super::icons::symbol(self.dark, 64.0), name.spacing(2)];
        let who = column![who.spacing(16).align_y(Center), text(t.what).size(14)].spacing(16);
        let left = vec![
            card(who).width(Fill).into(),
            Self::link(t.site, "", t.see_site, SITE),
            Self::link(t.source, "", t.see_source, SOURCE),
            Self::link(t.trouble, "", t.tell, TROUBLE),
        ];
        let block = |name, detail| {
            let words = column![text(name).size(14).font(super::fonts::BOLD), caption(detail)];
            card(words.spacing(4)).width(Fill).into()
        };
        // O texto fica em um lugar só, sempre em dia: a política, no repositório.
        let right =
            vec![Self::link(t.privacy, "", t.see_policy, POLICY), block(t.license, t.license_text)];
        Self::page(title(t.tab), is_wide, [left, right])
    }

    fn look(self, is_wide: bool) -> Element<'a, Message> {
        let t = &self.t.settings;
        let languages = select(Language::ALL.to_vec(), Some(self.language), Message::Language);
        let themes = segmented(
            [
                (ThemeChoice::Dark, t.dark),
                (ThemeChoice::Light, t.light),
                (ThemeChoice::Oled, t.oled),
                (ThemeChoice::Contrast, t.contrast),
                (ThemeChoice::System, t.system),
            ],
            &self.theme,
            Message::Theme,
        );
        let looks = column![field(t.language, languages), field(t.theme, themes)].spacing(16);
        let tray = &self.t.tray;
        let starts = option(tray.starts, tray.starts_hint, self.starts, Message::StartWithSystem);
        let to_tray =
            self.to_tray.map(|on| option(tray.option, tray.option_hint, on, Message::CloseToTray));
        let friends =
            option(t.only_friends, t.only_friends_hint, self.only_friends, Message::OnlyFriends);
        let right =
            vec![card(column![starts].push(to_tray).spacing(16)).into(), card(friends).into()];
        Self::page(title(t.look), is_wide, [vec![card(looks).into()], right])
    }
}
