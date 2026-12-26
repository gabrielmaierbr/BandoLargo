//! O menu do ícone ao lado do relógio, em uma janela pequena do próprio programa.

use iced::widget::{column, container, row, space, text};
use iced::{Center, Element, Fill, Size};
use nekoyobu_window::{TrayEvent, TrayMenu};

use super::button::{button, mark};
use super::fonts;
use super::icons::Icon;
use super::theme::{self, Kind};
use super::widgets::level;
use crate::app::Message;

const WIDTH: f32 = 232.0;
const ITEM: f32 = 36.0;
const GAP: f32 = 2.0;
const PADDING: f32 = 6.0;
/// Linha que separa o que é da chamada.
const LINE: f32 = 9.0;

/// O que encerra algo fica depois de uma linha.
fn has_line_before(menu: &TrayMenu, index: usize) -> bool {
    let is_quick = |event| matches!(event, TrayEvent::ToggleMic | TrayEvent::ToggleAll);
    index > 0 && is_quick(menu[index].1) != is_quick(menu[index - 1].1)
}

/// Quanto a janela precisa ter.
#[allow(clippy::cast_precision_loss)]
pub fn size(menu: &TrayMenu) -> Size {
    let count = menu.len() as f32;
    let lines = (0..menu.len()).filter(|index| has_line_before(menu, *index)).count() as f32;
    let gaps = (count + lines - 1.0) * GAP;
    Size::new(WIDTH, count * ITEM + lines * LINE + gaps + 2.0 * PADDING)
}

pub fn view<'a>(menu: TrayMenu) -> Element<'a, Message> {
    let mut list = column![].spacing(GAP);
    for index in 0..menu.len() {
        if has_line_before(&menu, index) {
            let line = container(space()).width(Fill).height(1).style(theme::plain(|c| c.edge));
            list = list.push(container(line).padding([0, 8]).center_y(LINE));
        }
        let (label, event) = &menu[index];
        let icon = match event {
            TrayEvent::Open | TrayEvent::Menu(..) => Icon::Maximize,
            TrayEvent::ToggleMic => Icon::Mic,
            TrayEvent::ToggleAll => Icon::Headphones,
            TrayEvent::Leave => Icon::Exit,
            TrayEvent::LeaveProfile => Icon::Person,
            TrayEvent::Quit => Icon::Close,
        };
        let label = text(label.clone()).size(13).font(fonts::SEMIBOLD);
        let label = label.wrapping(text::Wrapping::None);
        let size = if *event == TrayEvent::Quit { 12.0 } else { 16.0 };
        let icon = container(mark(icon, size)).center_x(16);
        let content = row![icon, level(label)].spacing(10).align_y(Center);
        let item = button(container(content).center_y(Fill))
            .kind(Kind::Quiet)
            .padding([0, 10])
            .width(Fill)
            .height(ITEM)
            .on_press(Message::Tray(*event));
        list = list.push(item);
    }
    let back = container(list).padding(PADDING).width(Fill).height(Fill);
    back.style(theme::plain(|c| c.surface)).into()
}

#[cfg(test)]
mod tests {
    use nekoyobu_i18n::Language;
    use nekoyobu_session::MuteState;

    use super::*;

    #[test]
    fn the_window_is_as_tall_as_its_items() {
        let t = Language::PortugueseBrazil.texts();
        let shut = crate::tray::menu(t, None, false);
        assert_eq!((shut.len(), size(&shut).height), (2, 2.0 * ITEM + GAP + 2.0 * PADDING));
        let idle = crate::tray::menu(t, None, true);
        assert_eq!((idle.len(), idle[1].1), (3, TrayEvent::LeaveProfile));
        let busy = crate::tray::menu(t, Some(MuteState::new(true)), true);
        assert_eq!(busy.len(), 5);
        assert_eq!((busy[1].0.as_str(), busy[2].0.as_str()), (t.tray.mic_on, t.tray.all_off));
        assert_eq!(size(&busy).height, 5.0 * ITEM + 2.0 * LINE + 6.0 * GAP + 2.0 * PADDING);
    }
}
