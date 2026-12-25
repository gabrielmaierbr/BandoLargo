//! Palavras desfocadas, que só se leem com o mouse em cima.
//!
//! O texto é desenhado muitas vezes, quase transparente e um pouco fora do lugar. Somadas, as cópias
//! viram um borrão do tamanho das palavras.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay, renderer, text};
use iced::mouse::{self, Cursor, Interaction};
use iced::{
    Element, Event, Fill, Font, Length, Point, Rectangle, Renderer, Size, Theme, Vector, window,
};

use super::theme::{self, Pick};

/// Até onde as cópias vão, para os lados e para cima.
const WIDE: f32 = 7.0;
const TALL: f32 = 4.0;
const RINGS: usize = 3;
const EACH: usize = 9;
/// Quanto cada cópia pinta. Uma letra ocupa só parte do lugar dela.
const INK: f32 = 0.055;

/// Uma linha de palavras que não dá para ler.
pub fn blurred<'a, Message: 'a>(
    words: String,
    size: f32,
    font: Font,
    color: Pick,
) -> Element<'a, Message> {
    Element::new(Blurred { words, size, font, color })
}

struct Blurred {
    words: String,
    size: f32,
    font: Font,
    color: Pick,
}

fn offsets() -> impl Iterator<Item = Vector> {
    (1..=RINGS).flat_map(|ring| {
        #[allow(clippy::cast_precision_loss)]
        (0..EACH).map(move |at| {
            let far = ring as f32 / RINGS as f32;
            // Cada volta começa em outro ponto, para as cópias não se alinharem.
            let turn = (at as f32 + ring as f32 * 0.37) / EACH as f32 * std::f32::consts::TAU;
            Vector::new(turn.cos() * WIDE * far, turn.sin() * TALL * far)
        })
    })
}

impl<Message> Widget<Message, Theme, Renderer> for Blurred {
    fn size(&self) -> Size<Length> {
        Size::new(Fill, Length::Shrink)
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        let tall = text::LineHeight::default().to_absolute(self.size.into());
        layout::atomic(limits, Fill, tall)
    }

    fn draw(
        &self,
        _: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: Cursor,
        viewport: &Rectangle,
    ) {
        use text::Renderer as _;
        let bounds = layout.bounds();
        let room = Rectangle {
            x: bounds.x - WIDE,
            y: bounds.y - TALL,
            width: bounds.width + WIDE,
            height: 2.0f32.mul_add(TALL, bounds.height),
        };
        let Some(room) = room.intersection(viewport) else { return };
        let color = (self.color)(theme::colors(theme)).scale_alpha(INK);
        for offset in offsets() {
            let words = text::Text {
                content: self.words.clone(),
                bounds: Size::new(f32::INFINITY, bounds.height),
                size: self.size.into(),
                line_height: text::LineHeight::default(),
                font: self.font,
                align_x: text::Alignment::Default,
                align_y: iced::alignment::Vertical::Top,
                shaping: text::Shaping::Advanced,
                wrapping: text::Wrapping::None,
            };
            renderer.fill_text(words, Point::new(bounds.x, bounds.y) + offset, color, room);
        }
    }
}

/// `hidden` até o mouse chegar, e `shown` enquanto ele estiver ali. Os dois têm o mesmo tamanho.
pub fn reveal<'a, Message: 'a>(
    hidden: impl Into<Element<'a, Message>>,
    shown: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(Reveal { both: [hidden.into(), shown.into()] })
}

struct Reveal<'a, Message> {
    both: [Element<'a, Message>; 2],
}

/// Se o mouse estava em cima da última vez.
#[derive(Default)]
struct IsOver(bool);

impl<Message> Widget<Message, Theme, Renderer> for Reveal<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<IsOver>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(IsOver::default())
    }

    fn children(&self) -> Vec<Tree> {
        self.both.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.both);
    }

    fn size(&self) -> Size<Length> {
        self.both[1].as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let mut nodes = self.both.iter_mut().zip(&mut tree.children);
        let mut next = || {
            let (view, tree) = nodes.next()?;
            Some(view.as_widget_mut().layout(tree, renderer, limits))
        };
        let nodes: Vec<_> = [next(), next()].into_iter().flatten().collect();
        let size = nodes.last().map_or(Size::ZERO, layout::Node::size);
        layout::Node::with_children(size, nodes)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let Some(layout) = layout.children().nth(1) else { return };
        self.both[1].as_widget_mut().operate(&mut tree.children[1], layout, renderer, operation);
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
        if matches!(event, Event::Mouse(_) | Event::Window(window::Event::RedrawRequested(_))) {
            let has_left = matches!(event, Event::Mouse(mouse::Event::CursorLeft));
            let is_over = !has_left && cursor.is_over(layout.bounds());
            let state = tree.state.downcast_mut::<IsOver>();
            if state.0 != is_over {
                state.0 = is_over;
                shell.request_redraw();
            }
        }
        let Some(inner) = layout.children().nth(1) else { return };
        let (view, tree) = (self.both[1].as_widget_mut(), &mut tree.children[1]);
        view.update(tree, event, inner, cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> Interaction {
        let Some(inner) = layout.children().nth(1) else { return Interaction::None };
        let view = self.both[1].as_widget();
        view.mouse_interaction(&tree.children[1], inner, cursor, viewport, renderer)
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
        let which = usize::from(cursor.is_over(layout.bounds()));
        let Some(inner) = layout.children().nth(which) else { return };
        let view = self.both[which].as_widget();
        view.draw(&tree.children[which], renderer, theme, style, inner, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let inner = layout.children().nth(1)?;
        let view = self.both[1].as_widget_mut();
        view.overlay(&mut tree.children[1], inner, renderer, viewport, translation)
    }
}
