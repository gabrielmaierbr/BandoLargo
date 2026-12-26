//! O que fica em volta de cada tela: a barra do topo, os servidores à esquerda e, embaixo deles, a
//! chamada minimizada e o meu perfil. Nada disso sai do lugar ao trocar de tela.

use std::time::Duration;

use iced::widget::{column, container, row, space, text};
use iced::{Center, Element, Fill, Padding, Size};
use nekoyobu_i18n::Texts;
use nekoyobu_network::Person;
use nekoyobu_session::MuteState;

use super::button::{Button, button};
use super::call::hinted;
use super::frame::bar;
use super::home::Home;
use super::hubs::{HubView, tool};
use super::icons::{self, Icon};
use super::menu::{Menu, Target, opener, spot, with_menu};
use super::motion::enter;
use super::share::ShareMessage;
use super::stage::Heard;
use super::theme::{self, Kind};
use super::widgets::{caption, shorten};
use super::{fonts, hint};
use crate::app::{CallPlace, GameMessage, HubMessage, Message};

/// Entre os cartões, e em volta deles.
pub const GAP: f32 = 10.0;
/// O botão do gato, no topo.
const START: f32 = 40.0;
/// A coluna da esquerda, inteira e só com os ícones.
pub const SIDE: f32 = 284.0;
pub const RAIL: f32 = 66.0;

/// Altura da linha do jogo aberto.
const GAME: f32 = 42.0;

/// A chamada em andamento, enquanto se olha outra coisa.
#[derive(Clone, Copy)]
pub struct Mini<'a> {
    pub room: &'a str,
    /// Comigo.
    pub people: usize,
    pub others: &'a [Person],
    pub lasted: Duration,
    pub is_sharing: bool,
    /// O servidor na lista e o canal de voz, quando ela é de um.
    pub place: Option<(usize, i64)>,
    /// Maximizada: não aparece aqui de novo.
    pub is_large: bool,
    pub heard: Heard<'a>,
    /// Se sou eu quem fala agora.
    pub am_speaking: bool,
}

/// Há quanto tempo, como em um relógio.
pub fn clock(lasted: Duration) -> String {
    let seconds = lasted.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

/// Quantas pessoas, e há quanto tempo.
pub fn summary(t: &Texts, people: usize, lasted: Duration) -> String {
    let people = match people {
        0 | 1 => t.room.only_you.to_owned(),
        people => (t.room.people)(&people.to_string()),
    };
    format!("{people} · {}", clock(lasted))
}

/// Uma linha fina, deitada.
pub fn line<'a>() -> Element<'a, Message> {
    container(space()).width(Fill).height(1).style(theme::plain(|c| c.edge)).into()
}

fn upright<'a>() -> Element<'a, Message> {
    container(space()).width(1).height(Fill).style(theme::plain(|c| c.edge)).into()
}

/// Um cartão do tamanho da área.
pub fn block<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content).width(Fill).height(Fill).clip(true).style(theme::block).into()
}

/// Microfone e áudio total, só com o ícone.
pub fn voice_tools<'a>(t: &'a Texts, mute: MuteState) -> [(Button<'a, Message>, &'a str); 2] {
    let r = &t.room;
    let (icon, kind, label) = if mute.is_deafened() {
        (Icon::MicOff, Kind::Locked, r.mic_locked)
    } else if mute.is_hushed() {
        (Icon::MicOff, Kind::Locked, r.hushed_hint)
    } else if mute.is_mic_muted() {
        (Icon::MicOff, Kind::Muted, r.mic_muted)
    } else {
        (Icon::Mic, Kind::Quiet, r.mic)
    };
    let press = (!mute.is_deafened() && !mute.is_hushed()).then_some(Message::ToggleMic);
    let mic = (tool(icon, kind).on_press_maybe(press), label);
    let (icon, kind, label) = if mute.is_deafened() {
        (Icon::HeadphonesOff, Kind::Deaf, r.all_muted)
    } else if mute.cut() > 0 {
        (Icon::Headphones, Kind::Reduced, r.all)
    } else {
        (Icon::Headphones, Kind::Quiet, r.all)
    };
    [mic, (tool(icon, kind).on_press(Message::ToggleDeafen), label)]
}

/// Já no ar, oferece mudar ou parar.
fn share_tool<'a>(t: &'a Texts, is_sharing: bool) -> (Button<'a, Message>, &'a str) {
    let (kind, label) = if is_sharing {
        (Kind::Selected, t.share.sharing)
    } else {
        (Kind::Secondary, t.share.button)
    };
    let press = if is_sharing {
        Message::Menu(Some(Menu { target: Target::Sharing, at: None }))
    } else {
        Message::Share(ShareMessage::Open)
    };
    (tool(Icon::Screen, kind).on_press(press), label)
}

#[derive(Clone, Copy)]
pub struct Shell<'a> {
    pub home: Home<'a>,
    /// O servidor à vista, ou o da chamada: os canais dele ficam ao lado dos servidores.
    pub server: Option<usize>,
    /// A coluna inteira só a partir desta largura da janela. Sem espaço, ficam os ícones.
    pub roomy: f32,
    /// Já é a tela inicial. Nas outras, a marca no alto leva a ela.
    pub is_start: bool,
}

impl<'a> Shell<'a> {
    fn mini(self) -> Option<Mini<'a>> {
        self.home.mini.filter(|mini| !mini.is_large)
    }

    /// A chamada minimizada precisa de lugar: com ela, a coluna fica sempre inteira.
    pub fn is_whole(self, width: f32) -> bool {
        width >= self.roomy || self.mini().is_some()
    }

    /// O que sobra para o conteúdo.
    pub fn center(self, size: Size) -> f32 {
        let side = if self.is_whole(size.width) { SIDE } else { RAIL };
        size.width - side - 3.0 * GAP
    }

    /// `head` vai na barra do topo, e `center` ocupa o resto.
    pub fn around(
        self,
        size: Size,
        head: impl Into<Element<'a, Message>>,
        center: impl Into<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        // O gato fica sempre no mesmo lugar e do mesmo tamanho. Só o nome ao lado aparece e some.
        let cat = iced::widget::center(icons::symbol(self.home.dark, icons::CAT));
        let start: Element<'a, Message> = if self.is_start && size.width >= self.roomy {
            let left = (START - icons::CAT) / 2.0 + icons::CAT_TO_NAME;
            let name = container(icons::name(self.home.dark)).padding(Padding::ZERO.left(left));
            // O nome embaixo: é ele que dá a largura. Ao contrário, ficaria espremido na do gato.
            iced::widget::stack![name.center_y(START), cat.width(START).height(START)].into()
        } else {
            let start = button(cat).kind(Kind::Quiet).padding(0).width(START).height(START);
            let start = start.on_press(Message::Hub(HubMessage::Go(None)));
            hint::hint(start, self.home.t.home.start, hint::Side::Below)
        };
        let top = row![start, head.into()].spacing(14).align_y(Center);
        let center = container(center).width(Fill).height(Fill);
        let body = row![self.left(size.width), center].spacing(GAP);
        let body = container(body).padding(Padding::new(GAP).top(0)).height(Fill);
        column![bar(top), body].into()
    }

    fn left(self, width: f32) -> Element<'a, Message> {
        if !self.is_whole(width) {
            let game = self.home.game.map(|game| self.game_tile(&game.source.name));
            // Com a chamada na tela, os controles já estão embaixo dela.
            let has_dock = self.home.mini.is_some_and(|mini| mini.is_large);
            let tools = voice_tools(self.home.t, self.home.mute);
            let tools = tools.map(|(tool, label)| hinted(tool, label));
            let tools = (!has_dock).then(|| column(tools).spacing(2));
            let me = column![].push(game).push(self.home.my_tile()).push(tools);
            let me = me.push(self.home.gear());
            let me = me.spacing(6).align_x(Center);
            let me = container(me).padding([9, 0]).center_x(Fill).style(theme::block);
            return column![block(self.home.rail(self.server)), me].spacing(GAP).width(RAIL).into();
        }
        let hub = self.home.hub();
        let live = self.server.and_then(|index| {
            let live = self.home.hubs.lives.get(index)?;
            Some((index, self.home.servers.get(index)?, live))
        });
        let shown = live.as_ref().map_or(1, |(index, ..)| 2 + *index as u64);
        let list = match live {
            Some((index, saved, live)) => {
                let rail = container(self.home.rail(self.server)).width(RAIL - 2.0);
                row![rail, upright(), HubView::channels(hub, index, saved, live)].into()
            }
            None => self.home.list(),
        };
        let mini = self.mini().map(|mini| self.call(mini));
        column![block(enter(shown, list))]
            .push(self.home.game.map(|game| self.game(&game.source.name)))
            .push(mini)
            .push(self.home.me())
            .spacing(GAP)
            .width(SIDE)
            .into()
    }

    /// Posso mostrar o jogo a alguém: estou em uma chamada, e ainda não transmito.
    fn can_share_game(self) -> bool {
        self.home.mini.is_some_and(|mini| !mini.is_sharing)
    }

    /// O jogo aberto, discreto, em cima da chamada ou do meu perfil.
    fn game(self, name: &str) -> Element<'a, Message> {
        let name = text(shorten(name, 26)).size(13).font(fonts::SEMIBOLD);
        let name = name.wrapping(text::Wrapping::None).style(theme::tinted(|c| c.secondary));
        let share = self.can_share_game().then(|| {
            let share = super::button::mark(Icon::Screen, 15.0);
            let share = button(iced::widget::center(share)).kind(Kind::Quiet).padding(0);
            let share = share.width(theme::CONTROL_SMALL).height(theme::CONTROL_SMALL);
            hinted(share.on_press(Message::Game(GameMessage::Share)), self.home.t.share.button)
        });
        let line = row![
            super::friends::game_mark(self.home.portraits.icon(None), 18.0, |c| c.secondary),
            container(name).width(Fill).clip(true)
        ];
        let line = line.push(share).spacing(10).align_y(Center);
        let line = container(line).padding(Padding::from([0, 9]).left(15)).center_y(GAME);
        with_menu(line.width(Fill).style(theme::block), Target::Game)
    }

    /// O mesmo, onde só cabe o ícone.
    fn game_tile(self, name: &str) -> Element<'a, Message> {
        let share = self.can_share_game().then_some(Message::Game(GameMessage::Share));
        let icon = super::friends::game_mark(self.home.portraits.icon(None), 18.0, |c| c.secondary);
        let tile = button(iced::widget::center(icon)).kind(Kind::Quiet).padding(0);
        let tile = tile.width(theme::CONTROL_SMALL).height(theme::CONTROL_SMALL);
        let tile = tile.on_press_maybe(share);
        spot(hint::hint(tile, name.to_owned(), hint::Side::Above), Target::Game)
    }

    /// A chamada minimizada. O cartão de cima inteiro volta a ela. O microfone e o áudio total ficam
    /// no meu cartão, logo abaixo.
    fn call(self, mini: Mini<'a>) -> Element<'a, Message> {
        let t = self.home.t;
        let large = || Message::PlaceCall(CallPlace::Large);
        let name = text(shorten(mini.room, 22)).size(13).font(fonts::BOLD);
        let detail = caption(summary(t, mini.people, mini.lasted));
        let words = column![name, detail].spacing(1);
        let words = words.push(space().width(Fill));
        let words = row![
            icons::icon(Icon::Sound, 16.0, |c| c.success),
            words,
            super::button::mark(Icon::Expand, 15.0)
        ]
        .spacing(10)
        .align_y(Center);
        let words = button(container(words).center_y(Fill))
            .kind(Kind::Quiet)
            .padding([0, 6])
            .width(Fill)
            .height(theme::CONTROL_LARGE)
            .on_press(large());
        let head = hint::hint(words, t.hub.back_to_call, hint::Side::Above);
        let leave = tool(Icon::Exit, Kind::Danger).on_press(Message::Leave);
        // Todos do mesmo tamanho, do começo ao fim da linha.
        let wide = |(tool, label): (Button<'a, Message>, &'a str)| -> Element<'a, Message> {
            container(hinted(tool.width(Fill), label)).width(Fill).into()
        };
        let share = wide(share_tool(t, mini.is_sharing));
        let share = if mini.is_sharing { opener(share, Target::Sharing) } else { share };
        let tools = row![share, wide((leave, t.room.leave))].spacing(6);
        let content = column![head, tools].spacing(8);
        container(content).padding(9).width(Fill).style(theme::block).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_grows_only_when_needed() {
        let at = |seconds| clock(Duration::from_secs(seconds));
        assert_eq!([at(5), at(1452), at(3661)], ["00:05", "24:12", "1:01:01"]);
    }
}
