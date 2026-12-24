//! A tela que assisto, em um quadro pequeno por cima do programa, com a chamada minimizada. Fica
//! sempre dentro da janela: arrastar muda de lugar, e as bordas mudam o tamanho.

use iced::advanced::layout::{self, Layout};
use iced::advanced::mouse::click;
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, renderer};
use iced::mouse::{self, Cursor, Interaction};
use iced::widget::{column, container, row, space, text};
use iced::{Center, Element, Event, Fill, Length, Point, Rectangle, Renderer, Size, Theme, Vector};

use bandolargo_i18n::Texts;

use super::button::{Button, button, mark};
use super::fonts;
use super::hint::{self, hint};
use super::icons::Icon;
use super::motion::enter;
use super::screen;
use super::stage::{Owner, StageMessage, Tile};
use super::theme::{self, Kind};
use super::widgets::shorten;
use crate::app::{CallPlace, Message};

/// Largura ao aparecer, a menor e a maior.
const USUAL: f32 = 340.0;
const SMALLEST: f32 = 220.0;
const LARGEST: f32 = 640.0;
/// Nunca toma mais que esta parte da janela.
const MOST: f32 = 0.6;
/// Até a borda da janela, e a barra do alto, que ele não tapa.
const MARGIN: f32 = 10.0;
const TOP: f32 = 58.0;
/// Quanto da borda muda o tamanho.
const EDGE: f32 = 8.0;
/// Mais que isto é arrastar, e não clicar.
const DRAG: f32 = 4.0;
const CONTROL: f32 = 30.0;

/// Onde ele está: a distância até a direita e até embaixo, para acompanhar a janela, e a largura.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub right: f32,
    pub bottom: f32,
    pub width: f32,
}

impl Default for Spot {
    fn default() -> Self {
        Self { right: 20.0, bottom: 20.0, width: USUAL }
    }
}

impl Spot {
    /// O quadro, inteiro dentro da janela. `shape` é a largura sobre a altura.
    fn bounds(self, window: Size, shape: f32) -> Rectangle {
        let (wide, tall) = (window.width - 2.0 * MARGIN, window.height - TOP - MARGIN);
        let most = LARGEST.min(window.width * MOST).min(tall * shape).max(1.0);
        let width = self.width.clamp(SMALLEST.min(most), most).min(wide);
        let height = width / shape;
        let x = window.width - self.right - width;
        let y = window.height - self.bottom - height;
        let x = x.min(window.width - MARGIN - width).max(MARGIN);
        let y = y.min(window.height - MARGIN - height).max(TOP);
        Rectangle { x, y, width, height }
    }

    fn of(bounds: Rectangle, window: Size) -> Self {
        Self {
            right: window.width - bounds.x - bounds.width,
            bottom: window.height - bounds.y - bounds.height,
            width: bounds.width,
        }
    }
}

/// As bordas que o mouse pegou.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Edges {
    left: bool,
    right: bool,
    top: bool,
    bottom: bool,
}

impl Edges {
    fn at(bounds: Rectangle, at: Point) -> Option<Self> {
        let edges = Self {
            left: at.x < bounds.x + EDGE,
            right: at.x > bounds.x + bounds.width - EDGE,
            top: at.y < bounds.y + EDGE,
            bottom: at.y > bounds.y + bounds.height - EDGE,
        };
        (bounds.contains(at) && (edges.left || edges.right || edges.top || edges.bottom))
            .then_some(edges)
    }

    const fn interaction(self) -> Interaction {
        match (self.left || self.right, self.top || self.bottom) {
            (true, true) if self.left == self.top => Interaction::ResizingDiagonallyDown,
            (true, true) => Interaction::ResizingDiagonallyUp,
            (true, false) => Interaction::ResizingHorizontally,
            _ => Interaction::ResizingVertically,
        }
    }

    /// O quadro depois de o mouse andar `by`. O lado oposto não sai do lugar.
    fn pull(self, from: Rectangle, by: Vector, shape: f32, window: Size) -> Rectangle {
        let sideways = if self.right { by.x } else { -by.x };
        let upright = if self.bottom { by.y } else { -by.y } * shape;
        let grown = match (self.left || self.right, self.top || self.bottom) {
            (true, true) => sideways.max(upright),
            (true, false) => sideways,
            _ => upright,
        };
        // Até a borda da janela, sem empurrar o lado que está parado.
        let across =
            if self.left { from.x + from.width - MARGIN } else { window.width - MARGIN - from.x };
        let along =
            if self.top { from.y + from.height - TOP } else { window.height - MARGIN - from.y };
        let most = LARGEST.min(window.width * MOST).min(across).min(along * shape);
        let width = (from.width + grown).min(most).max(SMALLEST.min(most));
        let height = width / shape;
        let x = if self.left { from.x + from.width - width } else { from.x };
        let y = if self.top { from.y + from.height - height } else { from.y };
        Rectangle { x, y, width, height }
    }
}

#[derive(Debug, Clone, Copy, Default)]
enum Grab {
    #[default]
    None,
    /// O quadro e o mouse no começo.
    Moving(Rectangle, Point),
    Resizing(Edges, Rectangle, Point),
}

#[derive(Default)]
struct State {
    grab: Grab,
    /// Enquanto anda. Ao soltar, o programa passa a lembrar.
    now: Option<Spot>,
    last_click: Option<click::Click>,
}

struct Pip<'a> {
    content: Element<'a, Message>,
    spot: Spot,
    shape: f32,
}

/// A tela `shown`, por cima de tudo. `others`: há mais de uma para trocar.
pub fn view<'a>(
    t: &'a Texts,
    tile: &'a Tile,
    others: bool,
    is_hushed: bool,
    spot: Spot,
) -> Option<Element<'a, Message>> {
    let (Owner::Peer(id), Some(shown)) = (tile.owner, &tile.screen) else { return None };
    let picture = screen::View::new(shown.clone()).view();
    let picture = container(picture).style(theme::plain(|_| iced::Color::BLACK));
    let control = |icon, kind, message| -> Button<'a, Message> {
        button(iced::widget::center(mark(icon, 15.0)))
            .kind(kind)
            .padding(0)
            .width(CONTROL)
            .height(CONTROL)
            .on_press(message)
    };
    let send = Message::Stage;
    let name = (t.share.their_screen)(&shorten(&tile.name, 16));
    let name = text(name).size(12).font(fonts::BOLD).wrapping(text::Wrapping::None);
    let name = container(name).padding([4, 8]).style(theme::badge(|c| c.text));
    let large = control(Icon::Expand, Kind::Secondary, Message::PlaceCall(CallPlace::Large));
    let stop = StageMessage::Watch(bandolargo_network::Feed::Screen, id, false);
    let stop = control(Icon::Close, Kind::Secondary, send(stop));
    let top = row![
        container(name).width(Fill).clip(true),
        hint(large, t.hub.back_to_call, hint::Side::Below),
        hint(stop, t.share.unwatch, hint::Side::Below),
    ];
    let sound = tile.volume.map(|_| {
        let (icon, kind) =
            if is_hushed { (Icon::SoundOff, Kind::Muted) } else { (Icon::Sound, Kind::Secondary) };
        control(icon, kind, send(StageMessage::Hush(id, !is_hushed)))
    });
    let next = others.then(|| control(Icon::Next, Kind::Secondary, send(StageMessage::NextPip)));
    let bottom = row![].push(sound).push(space::horizontal()).push(next).spacing(6);
    let controls = column![top.spacing(6).align_y(Center), space::vertical(), bottom];
    let content = iced::widget::hover(picture, container(controls).padding(8));
    let content = container(content).padding(2).clip(true).style(theme::panel);
    let (width, height) = tile.stream.size;
    #[allow(clippy::cast_precision_loss)]
    let shape = if width > 0 && height > 0 { width as f32 / height as f32 } else { 16.0 / 9.0 };
    let shape = shape.clamp(0.8, 2.6);
    Some(Element::new(Pip { content: enter(1_u64, content), spot, shape }))
}

impl Pip<'_> {
    fn bounds(&self, state: &State, window: Size) -> Rectangle {
        state.now.unwrap_or(self.spot).bounds(window, self.shape)
    }
}

impl Widget<Message, Theme, Renderer> for Pip<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        Size::new(Fill, Fill)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let window = limits.max();
        let bounds = self.bounds(tree.state.downcast_ref(), window);
        let limits = layout::Limits::new(bounds.size(), bounds.size());
        let child = self.content.as_widget_mut();
        let node = child.layout(&mut tree.children[0], renderer, &limits);
        layout::Node::with_children(window, vec![node.move_to(bounds.position())])
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let Some(layout) = layout.children().next() else { return };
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
        let Some(inner) = layout.children().next() else { return };
        let is_idle = matches!(tree.state.downcast_ref::<State>().grab, Grab::None);
        if is_idle {
            let (child, tree) = (self.content.as_widget_mut(), &mut tree.children[0]);
            child.update(tree, event, inner, cursor, renderer, clipboard, shell, viewport);
            if shell.is_event_captured() {
                return;
            }
        }
        let state = tree.state.downcast_mut::<State>();
        let window = layout.bounds().size();
        let corner = layout.position() - Point::ORIGIN;
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(_)) => {
                let Some(at) = cursor.position_over(inner.bounds()) else { return };
                // Nada do que está embaixo recebe o clique.
                shell.capture_event();
                if !matches!(event, Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)))
                {
                    return;
                }
                let bounds = inner.bounds() - corner;
                state.grab = match Edges::at(bounds, at - corner) {
                    Some(edges) => Grab::Resizing(edges, bounds, at),
                    None => Grab::Moving(bounds, at),
                };
                let click = click::Click::new(at, mouse::Button::Left, state.last_click);
                if click.kind() == click::Kind::Double {
                    (state.grab, state.now) = (Grab::None, None);
                    shell.publish(Message::PlaceCall(CallPlace::Large));
                }
                state.last_click = Some(click);
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let Some(at) = cursor.position() else { return };
                let moved = match state.grab {
                    Grab::None => {
                        if cursor.is_over(inner.bounds()) {
                            shell.request_redraw();
                        }
                        return;
                    }
                    Grab::Moving(from, start) => {
                        if state.now.is_none() && start.distance(at) < DRAG {
                            return;
                        }
                        from + (at - start)
                    }
                    Grab::Resizing(edges, from, start) => {
                        edges.pull(from, at - start, self.shape, window)
                    }
                };
                // O que passa da borda não conta: voltar o mouse responde na hora.
                let spot = Spot::of(moved, window);
                state.now = Some(Spot::of(spot.bounds(window, self.shape), window));
                shell.invalidate_layout();
                shell.request_redraw();
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Mouse(mouse::Event::CursorLeft)
                if !is_idle =>
            {
                state.grab = Grab::None;
                if let Some(spot) = state.now {
                    shell.publish(Message::Stage(StageMessage::PlacePip(spot)));
                }
                if matches!(event, Event::Mouse(mouse::Event::ButtonReleased(_))) {
                    shell.capture_event();
                }
            }
            // A roda por cima dele não rola a lista de baixo.
            Event::Mouse(mouse::Event::WheelScrolled { .. }) if cursor.is_over(inner.bounds()) => {
                shell.capture_event();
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
        let Some(inner) = layout.children().next() else { return Interaction::None };
        match tree.state.downcast_ref::<State>().grab {
            Grab::Moving(..) => return Interaction::Grabbing,
            Grab::Resizing(edges, ..) => return edges.interaction(),
            Grab::None => {}
        }
        let Some(at) = cursor.position_over(inner.bounds()) else { return Interaction::None };
        let child = self.content.as_widget();
        let over = child.mouse_interaction(&tree.children[0], inner, cursor, viewport, renderer);
        if over != Interaction::None && over != Interaction::Idle {
            return over;
        }
        Edges::at(inner.bounds(), at).map_or(Interaction::Grab, Edges::interaction)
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
        let Some(inner) = layout.children().next() else { return };
        let child = self.content.as_widget();
        child.draw(&tree.children[0], renderer, theme, style, inner, cursor, viewport);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOWS: [Size; 3] =
        [Size::new(840.0, 440.0), Size::new(1280.0, 800.0), Size::new(2560.0, 1400.0)];

    fn is_inside(it: Rectangle, window: Size) -> bool {
        let (right, bottom) = (it.x + it.width, it.y + it.height);
        it.x >= MARGIN - 0.1
            && it.y >= TOP - 0.1
            && right <= window.width - MARGIN + 0.1
            && bottom <= window.height - MARGIN + 0.1
    }

    #[test]
    fn it_never_leaves_the_window() {
        for window in WINDOWS {
            for shape in [0.8, 16.0 / 9.0, 2.6] {
                for (right, bottom) in [(20.0, 20.0), (-500.0, 9000.0), (9000.0, -500.0)] {
                    for width in [10.0, USUAL, 5000.0] {
                        let it = Spot { right, bottom, width }.bounds(window, shape);
                        assert!(is_inside(it, window), "{it:?} em {window:?}");
                        assert!((it.width / it.height - shape).abs() < 0.01);
                    }
                }
            }
        }
    }

    /// Puxar uma borda até fora da janela para nela, e o lado oposto não anda.
    #[test]
    fn pulling_an_edge_keeps_the_other_side() {
        let shape = 16.0 / 9.0;
        for window in WINDOWS {
            let from = Spot { right: 100.0, bottom: 80.0, width: 240.0 }.bounds(window, shape);
            for by in [-3000.0, -40.0, 0.0, 40.0, 3000.0] {
                for (x, y) in [(1.0, 1.0), (from.width - 1.0, from.height - 1.0), (1.0, 60.0)] {
                    let edges = Edges::at(from, from.position() + Vector::new(x, y)).unwrap();
                    let to = edges.pull(from, Vector::new(by, by), shape, window);
                    assert!(is_inside(to, window), "{to:?} em {window:?}");
                    let (fixed, now) = if edges.left {
                        (from.x + from.width, to.x + to.width)
                    } else {
                        (from.x, to.x)
                    };
                    assert!((fixed - now).abs() < 0.1);
                }
            }
        }
        let middle = Spot::default().bounds(WINDOWS[1], shape).center();
        assert!(Edges::at(Spot::default().bounds(WINDOWS[1], shape), middle).is_none());
    }
}
