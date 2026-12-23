//! Moldura da janela, desenhada pelo programa no lugar da do Windows.

use iced::mouse::Interaction;
use iced::widget::{column, container, mouse_area, row, space};
use iced::window::Direction;
use iced::{Bottom, Element, Fill, Top};

use super::button::{button, mark};
use super::icons::Icon;
use super::theme::{self, Kind};
use crate::app::Message;

/// O Linux desenha a própria moldura.
pub const IS_OURS: bool = cfg!(windows);
/// Altura da barra do topo, a mesma em todas as telas.
pub const BAR: f32 = 52.0;
/// Minimizar, maximizar e fechar.
const CONTROL: f32 = 46.0;
/// Largura dos três, que cada tela deixa livre no canto.
pub const CONTROLS: f32 = if IS_OURS { CONTROL * 3.0 } else { 0.0 };
/// Borda que redimensiona a janela.
const GRIP: f32 = 5.0;

#[derive(Debug, Clone, Copy)]
pub enum FrameMessage {
    Drag,
    Resize(Direction),
    Minimize,
    ToggleMaximize,
    Close,
    /// Menu do Windows, com o botão direito.
    Menu,
    /// A janela mudou de tamanho.
    Resized,
    Maximized(bool),
}

/// Barra do topo. Arrastar move a janela, dois cliques maximizam.
pub fn bar<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    let content = container(content)
        .center_y(BAR)
        .width(Fill)
        .padding(iced::Padding::ZERO.left(16).right(16.0 + CONTROLS))
        .style(theme::plain(|c| c.subtle));
    if !IS_OURS {
        return content.into();
    }
    mouse_area(content)
        .on_press(Message::Frame(FrameMessage::Drag))
        .on_double_click(Message::Frame(FrameMessage::ToggleMaximize))
        .on_right_press(Message::Frame(FrameMessage::Menu))
        .into()
}

/// Botões e bordas por cima da tela inteira.
pub fn around<'a>(maximized: bool) -> Element<'a, Message> {
    let control = |icon, kind, message| {
        button(iced::widget::center(mark(icon, 12.0)))
            .kind(kind)
            .width(CONTROL)
            .height(BAR)
            .on_press(Message::Frame(message))
    };
    let size = if maximized { Icon::Restore } else { Icon::Maximize };
    let controls = row![
        control(Icon::Minimize, Kind::Frame, FrameMessage::Minimize),
        control(size, Kind::Frame, FrameMessage::ToggleMaximize),
        control(Icon::Close, Kind::Close, FrameMessage::Close),
    ];
    let controls = container(controls).align_right(Fill).height(BAR);
    if maximized {
        return controls.into();
    }
    let grips = grips(|to| Message::Frame(FrameMessage::Resize(to)));
    // A primeira peça dá o tamanho às outras. Se fosse a dos botões, a borda de baixo da janela
    // ficaria embaixo da barra do topo.
    let whole = space().width(Fill).height(Fill);
    iced::widget::stack![whole, controls, grips].into()
}

/// Bordas que redimensionam uma janela sem moldura.
pub fn grips<'a>(resize: impl Fn(Direction) -> Message) -> Element<'a, Message> {
    let grip = |width: iced::Length, height: iced::Length, interaction, direction| {
        mouse_area(space().width(width).height(height))
            .interaction(interaction)
            .on_press(resize(direction))
    };
    let thin = iced::Length::Fixed(GRIP);
    let corner = |interaction, direction| grip(thin, thin, interaction, direction);
    let (falling, rising) =
        (Interaction::ResizingDiagonallyDown, Interaction::ResizingDiagonallyUp);
    column![
        row![
            corner(falling, Direction::NorthWest),
            grip(Fill, thin, Interaction::ResizingVertically, Direction::North),
            corner(rising, Direction::NorthEast),
        ]
        .align_y(Top),
        row![
            grip(thin, Fill, Interaction::ResizingHorizontally, Direction::West),
            space::horizontal(),
            grip(thin, Fill, Interaction::ResizingHorizontally, Direction::East),
        ]
        .height(Fill),
        row![
            corner(rising, Direction::SouthWest),
            grip(Fill, thin, Interaction::ResizingVertically, Direction::South),
            corner(falling, Direction::SouthEast),
        ]
        .align_y(Bottom),
    ]
    .into()
}
