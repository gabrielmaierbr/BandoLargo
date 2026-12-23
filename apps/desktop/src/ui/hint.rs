//! Explicação que aparece ao passar o mouse, e some, com suavidade.

use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Renderer as _, Shell, overlay, renderer};
use iced::widget::text;
use iced::{
    Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector, mouse, window,
};

use super::motion::progress;
use super::theme;

const APPEAR: Duration = Duration::from_millis(180);
const PADDING: f32 = 8.0;
const WIDEST: f32 = 260.0;
/// Distância até o que ela explica, e até a borda da janela.
const GAP: f32 = 8.0;
/// Quanto ela se move enquanto aparece.
const SLIDE: f32 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Above,
    /// Para o que fica no topo da janela: em cima não há lugar, e a dica cobriria o botão.
    Below,
}

pub fn hint<'a, Message: 'a>(
    content: impl Into<Element<'a, Message>>,
    why: impl text::IntoFragment<'a>,
    side: Side,
) -> Element<'a, Message> {
    let words = text(why).size(12).into();
    Element::new(Hint { content: content.into(), words, side })
}

struct Hint<'a, Message> {
    content: Element<'a, Message>,
    words: Element<'a, Message>,
    side: Side,
}

/// Se o mouse está em cima, e desde quando. `None` antes da primeira vez.
#[derive(Default)]
struct Hover {
    is_over: bool,
    since: Option<Instant>,
}

impl Hover {
    /// Quanto da dica está à vista, de 0 a 1.
    fn shown(&self) -> f32 {
        let part = self.since.map_or(1.0, |since| progress(since, APPEAR));
        if self.is_over { part } else { 1.0 - part }
    }

    fn is_moving(&self) -> bool {
        self.since.is_some_and(|since| progress(since, APPEAR) < 1.0)
    }
}

impl<Message> Widget<Message, Theme, Renderer> for Hint<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Hover>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Hover::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content), Tree::new(&self.words)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.content, &self.words]);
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
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let hover = tree.state.downcast_mut::<Hover>();
        let has_left = matches!(event, Event::Mouse(mouse::Event::CursorLeft));
        if matches!(event, Event::Mouse(_) | Event::Window(window::Event::RedrawRequested(_))) {
            let is_over = !has_left && cursor.is_over(layout.bounds());
            if is_over != hover.is_over {
                (hover.is_over, hover.since) = (is_over, Some(Instant::now()));
                shell.invalidate_layout();
                shell.request_redraw();
            }
        }
        if matches!(event, Event::Window(window::Event::RedrawRequested(_))) && hover.is_moving() {
            shell.request_redraw();
        }
        let child = &mut tree.children[0];
        self.content
            .as_widget_mut()
            .update(child, event, layout, cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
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
        cursor: mouse::Cursor,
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
        let shown = tree.state.downcast_ref::<Hover>().shown();
        let [content, words] = tree.children.as_mut_slice() else { return None };
        let child = self.content.as_widget_mut();
        let inner = child.overlay(content, layout, renderer, viewport, translation);
        let note = (shown > 0.0).then(|| {
            let (tree, side) = (words, self.side);
            let target = layout.bounds() + translation;
            overlay::Element::new(Box::new(Note {
                words: &mut self.words,
                tree,
                target,
                side,
                shown,
            }))
        });
        let all: Vec<_> = inner.into_iter().chain(note).collect();
        (!all.is_empty()).then(|| overlay::Group::with_children(all).overlay())
    }
}

/// A própria dica, por cima de tudo.
struct Note<'a, 'b, Message> {
    words: &'b mut Element<'a, Message>,
    tree: &'b mut Tree,
    /// Do que ela fala.
    target: Rectangle,
    side: Side,
    shown: f32,
}

impl<Message> overlay::Overlay<Message, Theme, Renderer> for Note<'_, '_, Message> {
    fn layout(&mut self, renderer: &Renderer, window: Size) -> layout::Node {
        let most = Size::new(WIDEST.min(window.width) - 2.0 * PADDING, f32::INFINITY);
        let limits = layout::Limits::new(Size::ZERO, most);
        let words = self.words.as_widget_mut().layout(self.tree, renderer, &limits);
        let size = words.size().expand(Size::new(2.0 * PADDING, 2.0 * PADDING));
        let at = place(size, self.target, self.side, window);
        layout::Node::with_children(size, vec![words.move_to(Point::new(PADDING, PADDING))])
            .move_to(at)
    }

    fn draw(
        &self,
        renderer: &mut Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        let Some(words) = layout.children().next() else { return };
        let (bounds, c, shown) = (layout.bounds(), theme::colors(theme), self.shown);
        let away = if self.side == Side::Below { -SLIDE } else { SLIDE };
        // Nasce junto do que explica e se afasta até o lugar.
        renderer.with_translation(Vector::new(0.0, away * (1.0 - shown)), |renderer| {
            let border = iced::border::rounded(theme::RADIUS)
                .width(theme::EDGE)
                .color(c.edge.scale_alpha(shown));
            let quad = renderer::Quad { bounds, border, ..renderer::Quad::default() };
            renderer.fill_quad(quad, c.surface.scale_alpha(shown));
            let style = renderer::Style { text_color: c.text.scale_alpha(shown) };
            let child = self.words.as_widget();
            child.draw(self.tree, renderer, theme, &style, words, cursor, &bounds);
        });
    }
}

/// No meio do que ela explica, sem sair da janela.
fn place(size: Size, target: Rectangle, side: Side, window: Size) -> Point {
    let x = (target.center_x() - size.width / 2.0).min(window.width - size.width - GAP).max(GAP);
    let (above, below) = (target.y - GAP - size.height, target.y + target.height + GAP);
    let fits_below = below + size.height <= window.height;
    let y = match side {
        Side::Above if above < 0.0 && fits_below => below,
        Side::Below if !fits_below && above >= 0.0 => above,
        Side::Above => above,
        Side::Below => below,
    };
    Point::new(x.round(), y.round())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_stay_inside_the_window_and_off_the_target() {
        let (window, size) = (Size::new(800.0, 600.0), Size::new(200.0, 40.0));
        let target = |x, y| Rectangle { x, y, width: 32.0, height: 32.0 };
        assert_eq!(
            place(size, target(384.0, 300.0), Side::Above, window),
            Point::new(300.0, 252.0)
        );
        assert_eq!(
            place(size, target(384.0, 300.0), Side::Below, window),
            Point::new(300.0, 340.0)
        );
        // Nos cantos, encosta na borda. Sem lugar em cima, vai para baixo.
        assert_eq!(place(size, target(760.0, 4.0), Side::Above, window), Point::new(592.0, 44.0));
        assert_eq!(place(size, target(0.0, 564.0), Side::Below, window), Point::new(8.0, 516.0));
    }
}
