//! Uma lista destravada: segurar um item e arrastar muda o lugar dele.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Renderer as _, Shell, overlay, renderer};
use iced::mouse::{self, Button, Cursor, Interaction};
use iced::{
    Element, Event, Fill, Length, Point, Rectangle, Renderer, Shrink, Size, Theme, Vector, border,
};

use super::theme;
use crate::app::Message;

const GAP: f32 = 4.0;
/// Antes disto é um clique com a mão tremendo.
const DRAG: f32 = 4.0;

pub struct Order<'a> {
    elements: Vec<Element<'a, Message>>,
    /// Este item, antes deste outro, ou no fim.
    on_move: Box<dyn Fn(usize, Option<usize>) -> Message + 'a>,
}

impl<'a> Order<'a> {
    pub fn new(
        elements: Vec<Element<'a, Message>>,
        on_move: impl Fn(usize, Option<usize>) -> Message + 'a,
    ) -> Self {
        Self { elements, on_move: Box::new(on_move) }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Grab {
    /// Qual, onde o mouse apertou, e se já andou.
    held: Option<(usize, Point, bool)>,
}

/// Antes de qual ele ficaria, solto nesta altura. `None` é o fim.
fn before(layout: Layout<'_>, held: usize, at: Point) -> Option<usize> {
    let mut all = layout.children().map(|it| it.bounds()).enumerate();
    all.find(|(index, it)| *index != held && at.y < it.center_y()).map(|(index, _)| index)
}

/// A altura de cada um, com este já no lugar novo.
fn places(layout: Layout<'_>, held: usize, before: Option<usize>) -> Vec<f32> {
    let all: Vec<_> = layout.children().map(|it| it.bounds()).collect();
    let mut order: Vec<_> = (0..all.len()).filter(|index| *index != held).collect();
    let at = order.iter().position(|index| Some(*index) == before).unwrap_or(order.len());
    order.insert(at, held);
    let (mut y, mut places) = (layout.bounds().y, vec![0.0; all.len()]);
    for index in order {
        places[index] = y;
        y += all[index].height + GAP;
    }
    places
}

/// Se ele sairia do lugar.
fn moves(held: usize, before: Option<usize>, len: usize) -> bool {
    before.unwrap_or(len) != held + 1
}

impl Widget<Message, Theme, Renderer> for Order<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Grab>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Grab::default())
    }

    fn children(&self) -> Vec<Tree> {
        self.elements.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        if tree.children.len() != self.elements.len() {
            // Um canal chegou ou saiu: o que estava na mão pode ser outro.
            tree.state.downcast_mut::<Grab>().held = None;
        }
        tree.diff_children(&self.elements);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Fill, Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let width = limits.max().width;
        let limits = layout::Limits::new(Size::ZERO, Size::new(width, f32::INFINITY));
        let mut y = 0.0;
        let children = self.elements.iter_mut().zip(&mut tree.children).map(|(element, tree)| {
            let node = element.as_widget_mut().layout(tree, renderer, &limits);
            let node = node.move_to(Point::new(0.0, y));
            y += node.size().height + GAP;
            node
        });
        let children = children.collect();
        layout::Node::with_children(Size::new(width, (y - GAP).max(0.0)), children)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        for ((element, tree), layout) in
            self.elements.iter_mut().zip(&mut tree.children).zip(layout.children())
        {
            element.as_widget_mut().operate(tree, layout, renderer, operation);
        }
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
        // O mouse aqui só arrasta: não abre canal nem entra na voz.
        let Event::Mouse(event) = event else {
            for ((element, tree), layout) in
                self.elements.iter_mut().zip(&mut tree.children).zip(layout.children())
            {
                let (child, away) = (element.as_widget_mut(), Cursor::Unavailable);
                child.update(tree, event, layout, away, renderer, clipboard, shell, viewport);
            }
            return;
        };
        let state = tree.state.downcast_mut::<Grab>();
        match event {
            mouse::Event::ButtonPressed(Button::Left) => {
                let Some(at) = cursor.position_over(layout.bounds()) else { return };
                let mut all = layout.children().map(|it| it.bounds()).enumerate();
                let under = all.find(|(_, it)| it.contains(at));
                state.held = under.map(|(index, _)| (index, at, false));
                shell.capture_event();
            }
            mouse::Event::CursorMoved { .. } => {
                // Na mão, segue mesmo com o mouse fora da lista.
                let Some(at) = cursor.land().position() else { return };
                if let Some((_, from, is_moving)) = &mut state.held {
                    *is_moving |= from.distance(at) > DRAG;
                    shell.request_redraw();
                }
            }
            mouse::Event::ButtonReleased(Button::Left) => {
                let Some((held, _, is_moving)) = state.held.take() else { return };
                if let Some(at) = cursor.land().position().filter(|_| is_moving) {
                    let before = before(layout, held, at);
                    if moves(held, before, self.elements.len()) {
                        shell.publish((self.on_move)(held, before));
                    }
                }
                shell.capture_event();
                shell.request_redraw();
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> Interaction {
        if tree.state.downcast_ref::<Grab>().held.is_some() {
            Interaction::Grabbing
        } else if cursor.is_over(layout.bounds()) {
            Interaction::Grab
        } else {
            Interaction::None
        }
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
        let c = theme::colors(theme);
        let away = Cursor::Unavailable;
        let held = tree.state.downcast_ref::<Grab>().held.filter(|(.., is_moving)| *is_moving);
        let held = held.zip(cursor.land().position()).map(|((index, from, _), at)| {
            (index, Vector::new(0.0, at.y - from.y), before(layout, index, at))
        });
        let to = held.map(|(index, _, before)| places(layout, index, before));
        let children = self.elements.iter().zip(&tree.children).zip(layout.children());
        for (index, ((element, tree), layout)) in children.enumerate() {
            if held.is_some_and(|(held, ..)| held == index) {
                continue;
            }
            // Os outros já abrem o lugar em que ele vai ficar.
            let y = to.as_ref().map_or(0.0, |to| to[index] - layout.bounds().y);
            renderer.with_translation(Vector::new(0.0, y), |renderer| {
                let child = element.as_widget();
                child.draw(tree, renderer, theme, style, layout, away, viewport);
            });
        }
        let (Some((index, moved, _)), Some(to)) = (held, to) else { return };
        let Some(place) = layout.children().nth(index) else { return };
        let bounds = place.bounds();
        let border = border::rounded(theme::RADIUS).width(1).color(c.edge);
        let free = Rectangle { y: to[index], ..bounds };
        let quad = renderer::Quad { bounds: free, border, ..renderer::Quad::default() };
        renderer.fill_quad(quad, c.inset);
        renderer.with_layer(*viewport, |renderer| {
            renderer.with_translation(moved, |renderer| {
                let border = border.color(c.strong_edge);
                let quad = renderer::Quad { bounds, border, ..renderer::Quad::default() };
                renderer.fill_quad(quad, c.elevated);
            });
        });
        // Outra camada: as letras saem depois dos fundos da mesma.
        renderer.with_layer(*viewport, |renderer| {
            renderer.with_translation(moved, |renderer| {
                let (child, tree) = (self.elements[index].as_widget(), &tree.children[index]);
                child.draw(tree, renderer, theme, style, place, away, viewport);
            });
        });
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        overlay::from_children(&mut self.elements, tree, layout, renderer, viewport, translation)
    }
}

impl<'a> From<Order<'a>> for Element<'a, Message> {
    fn from(order: Order<'a>) -> Self {
        Self::new(order)
    }
}
