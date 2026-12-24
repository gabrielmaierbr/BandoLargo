//! Moldura da janela, desenhada pelo programa no lugar da do Windows.

use iced::advanced::layout::{self, Layout};
use iced::advanced::mouse::click;
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay, renderer};
use iced::mouse::{self, Cursor, Interaction};
use iced::widget::{column, container, mouse_area, row, space};
use iced::window::Direction;
use iced::{
    Bottom, Element, Event, Fill, Length, Point, Rectangle, Renderer, Size, Theme, Top, Vector,
};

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
/// Com a tela em 125%, muita coisa cai em meio ponto. Os fundos vão para o ponto seguinte, e os ícones
/// e as fotos, para o par mais próximo: alguns ficavam um ponto à esquerda. Um tiquinho a mais em
/// tudo, invisível, desfaz o empate do mesmo jeito para os dois.
pub fn settled<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    const LITTLE: f32 = 0.004;
    let content = container(content).width(Fill).height(Fill);
    content.padding(iced::Padding::ZERO.left(LITTLE).top(LITTLE)).into()
}

pub fn bar<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    let content = container(content)
        .center_y(BAR)
        .width(Fill)
        .padding(iced::Padding::ZERO.left(16).right(16.0 + CONTROLS))
        .style(theme::plain(|c| c.background));
    if !IS_OURS {
        return content.into();
    }
    Element::new(TitleBar { content: content.into() })
}

/// Quanto o mouse precisa andar, apertado, para a janela ir junto.
const DRAG: f32 = 4.0;

/// Move a janela só quando o mouse anda. Começar a mover já no aperto fazia o segundo clique mover
/// e maximizar ao mesmo tempo. No topo da tela, o Windows lia aquilo como “encostar em cima” e
/// maximizava de volta.
struct TitleBar<'a> {
    content: Element<'a, Message>,
}

#[derive(Default)]
struct Clicks {
    last: Option<click::Click>,
    pressed: Option<Point>,
}

impl Widget<Message, Theme, Renderer> for TitleBar<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Clicks>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Clicks::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let child = &mut tree.children[0];
        self.content
            .as_widget_mut()
            .update(child, event, layout, cursor, renderer, clipboard, shell, viewport);
        let clicks = tree.state.downcast_mut::<Clicks>();
        // Um botão da barra já atendeu.
        if shell.is_event_captured() {
            *clicks = Clicks::default();
            return;
        }
        let send = |message| Message::Frame(message);
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(button)) => {
                let Some(at) = cursor.position_over(layout.bounds()) else { return };
                match button {
                    mouse::Button::Left => {
                        let now = click::Click::new(at, *button, clicks.last);
                        if now.kind() == click::Kind::Double {
                            *clicks = Clicks::default();
                            shell.publish(send(FrameMessage::ToggleMaximize));
                        } else {
                            *clicks = Clicks { last: Some(now), pressed: Some(at) };
                        }
                    }
                    mouse::Button::Right => shell.publish(send(FrameMessage::Menu)),
                    _ => return,
                }
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let (Some(from), Some(at)) = (clicks.pressed, cursor.position())
                    && from.distance(at) > DRAG
                {
                    *clicks = Clicks::default();
                    shell.publish(send(FrameMessage::Drag));
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                clicks.pressed = None;
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> Interaction {
        let child = &tree.children[0];
        self.content.as_widget().mouse_interaction(child, layout, cursor, viewport, renderer)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
    ) {
        let child = &tree.children[0];
        self.content.as_widget().draw(child, renderer, theme, style, layout, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let child = &mut tree.children[0];
        self.content.as_widget_mut().overlay(child, layout, renderer, viewport, translation)
    }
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
