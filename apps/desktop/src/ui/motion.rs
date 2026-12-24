//! Movimento da interface: curto, suave e desligado quando o Windows pede menos animação.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use iced::Color;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay, renderer};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, mouse, window};

use super::theme;

/// Mudança de cor de um botão.
pub const HOVER: Duration = Duration::from_millis(200);
/// Entrada de uma tela, e uma imagem que cresce no palco.
pub const SCREEN: Duration = Duration::from_millis(200);
/// Quanto a tela sobe enquanto aparece.
const RISE: f32 = 10.0;

/// Desligado até o programa ligar. Nos testes, tudo aparece pronto.
static ENABLED: AtomicBool = AtomicBool::new(false);

pub fn enable(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn is_on() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// De 0 a 1, rápido no começo e macio no fim, como na referência visual.
pub fn progress(since: Instant, duration: Duration) -> f32 {
    progress_at(since, Instant::now(), duration)
}

pub fn progress_at(since: Instant, now: Instant, duration: Duration) -> f32 {
    if !is_on() {
        return 1.0;
    }
    let time = now.saturating_duration_since(since).as_secs_f32();
    let time = (time / duration.as_secs_f32()).min(1.0);
    1.0 - (1.0 - time).powi(4)
}

/// Cor entre duas. Do transparente, só a transparência muda.
pub fn mix(from: Color, to: Color, amount: f32) -> Color {
    if amount >= 1.0 {
        return to;
    }
    let (from, to) = match (from.a > 0.0, to.a > 0.0) {
        (false, true) => (Color { a: 0.0, ..to }, to),
        (true, false) => (from, Color { a: 0.0, ..from }),
        _ => (from, to),
    };
    let between = |a: f32, b: f32| a + (b - a) * amount;
    Color {
        r: between(from.r, to.r),
        g: between(from.g, to.g),
        b: between(from.b, to.b),
        a: between(from.a, to.a),
    }
}

/// Faz o conteúdo aparecer com suavidade quando `key` muda.
pub fn enter<'a, Message: 'a>(
    key: impl Into<u64>,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(Enter { key: key.into(), content: content.into() })
}

struct Enter<'a, Message> {
    key: u64,
    content: Element<'a, Message>,
}

struct Entering {
    key: u64,
    since: Instant,
}

impl<Message> Widget<Message, Theme, Renderer> for Enter<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Entering>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Entering { key: self.key, since: Instant::now() })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        let state = tree.state.downcast_mut::<Entering>();
        if state.key != self.key {
            *state = Entering { key: self.key, since: Instant::now() };
        }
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
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let since = tree.state.downcast_ref::<Entering>().since;
        if matches!(event, Event::Window(window::Event::RedrawRequested(_)))
            && progress(since, SCREEN) < 1.0
        {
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
        use iced::advanced::Renderer as _;

        let shown = progress(tree.state.downcast_ref::<Entering>().since, SCREEN);
        let content = self.content.as_widget();
        let child = &tree.children[0];
        if shown >= 1.0 {
            content.draw(child, renderer, theme, style, layout, cursor, viewport);
            return;
        }
        let bounds = layout.bounds();
        renderer.with_layer(bounds, |renderer| {
            renderer.with_translation(Vector::new(0.0, RISE * (1.0 - shown)), |renderer| {
                content.draw(child, renderer, theme, style, layout, cursor, viewport);
            });
        });
        // O fundo da janela por cima, sumindo.
        renderer.with_layer(bounds, |renderer| {
            let veil = theme::colors(theme).background.scale_alpha(1.0 - shown);
            renderer.fill_quad(renderer::Quad { bounds, ..renderer::Quad::default() }, veil);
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
        let child = &mut tree.children[0];
        self.content.as_widget_mut().overlay(child, layout, renderer, viewport, translation)
    }
}

/// Menu que se abre a partir de `from`, a altura de onde a pessoa clicou, com o conteúdo surgindo.
pub fn unfold<'a, Message: 'a>(
    from: f32,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(Unfold { from, content: content.into() })
}

/// Abertura de um menu.
const OPEN: Duration = Duration::from_millis(160);
/// Parte da altura com que ele já começa.
const START: f32 = 0.55;

struct Unfold<'a, Message> {
    /// De 0, em cima, a 1, embaixo.
    from: f32,
    content: Element<'a, Message>,
}

struct Unfolding(Instant);

impl<Message> Widget<Message, Theme, Renderer> for Unfold<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Unfolding>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Unfolding(Instant::now()))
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
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let since = tree.state.downcast_ref::<Unfolding>().0;
        if matches!(event, Event::Window(window::Event::RedrawRequested(_)))
            && progress(since, OPEN) < 1.0
        {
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
        use iced::advanced::Renderer as _;

        let shown = progress(tree.state.downcast_ref::<Unfolding>().0, OPEN);
        let content = self.content.as_widget();
        let child = &tree.children[0];
        if shown >= 1.0 {
            content.draw(child, renderer, theme, style, layout, cursor, viewport);
            return;
        }
        let (bounds, c) = (layout.bounds(), theme::colors(theme));
        let open = opening(bounds, self.from, shown);
        // O conteúdo acompanha a abertura, em vez de só ser descoberto.
        let slide = (open.center_y() - bounds.center_y()) * 0.35;
        renderer.with_layer(open, |renderer| {
            renderer.with_translation(Vector::new(0.0, slide), |renderer| {
                content.draw(child, renderer, theme, style, layout, cursor, viewport);
            });
        });
        // A mesma moldura do menu, no tamanho de agora, com o fundo cobrindo o conteúdo e sumindo.
        renderer.with_layer(open, |renderer| {
            let border = iced::border::rounded(theme::RADIUS).width(theme::EDGE).color(c.edge);
            let quad = renderer::Quad { bounds: open, border, ..renderer::Quad::default() };
            renderer.fill_quad(quad, c.surface.scale_alpha(1.0 - shown));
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
        let child = &mut tree.children[0];
        self.content.as_widget_mut().overlay(child, layout, renderer, viewport, translation)
    }
}

/// A parte do menu à vista neste momento.
fn opening(bounds: Rectangle, from: f32, shown: f32) -> Rectangle {
    let height = bounds.height * (START + (1.0 - START) * shown);
    let y = bounds.y + (bounds.height - height) * from.clamp(0.0, 1.0);
    Rectangle { y, height, ..bounds }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menus_open_from_where_the_click_was() {
        let whole = Rectangle { x: 10.0, y: 100.0, width: 200.0, height: 300.0 };
        let (above, below) = (opening(whole, 0.0, 0.0), opening(whole, 1.0, 0.0));
        assert_eq!(above.y, whole.y);
        assert!(above.height < whole.height);
        assert!((below.y + below.height - 400.0).abs() < 0.01);
        assert_eq!(opening(whole, 0.4, 1.0), whole);
    }

    #[test]
    fn colors_fade_without_passing_through_black() {
        let pink = Color::from_rgb(1.0, 0.2, 0.6);
        let half = mix(Color::TRANSPARENT, pink, 0.5);
        assert_eq!((half.r, half.a), (pink.r, 0.5));
        assert_eq!(mix(pink, Color::TRANSPARENT, 0.5).g, pink.g);
        assert_eq!(mix(Color::BLACK, pink, 1.0), pink);
        // Nos testes não há espera.
        assert_eq!(progress(Instant::now(), HOVER), 1.0);
    }
}
