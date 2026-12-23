//! Alcançar tudo só com o teclado: Tab anda, Enter ou espaço aciona, as setas ajustam.
//!
//! O contorno só aparece para quem usa o teclado, porque clicar tira o foco dos controles.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::operation::{Focusable, Outcome, Scrollable, scrollable};
use iced::advanced::widget::{Id, Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Renderer as _, Shell, overlay, renderer};
use iced::keyboard::{self, Key, key::Named};
use iced::mouse::{self, Cursor, Interaction};
use iced::{Color, Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, border};

use super::theme;

/// Grossura do contorno. Por dentro há outro, da cor do fundo, para aparecer sobre qualquer cor.
const RING: f32 = 2.0;
/// Quanto o contorno se afasta de um controle que não é botão.
const GAP: f32 = 7.0;
/// Espaço em volta do controle em foco ao rolar até ele.
const MARGIN: f32 = 16.0;

/// Se um controle está em foco.
#[derive(Debug, Default)]
pub struct Focus(bool);

impl Focusable for Focus {
    fn is_focused(&self) -> bool {
        self.0
    }

    fn focus(&mut self) {
        self.0 = true;
    }

    fn unfocus(&mut self) {
        self.0 = false;
    }
}

/// O que o teclado pede ao controle em foco.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    Use,
    /// Abrir as opções: a tecla de menu, ou Shift com F10.
    Menu,
    Less,
    More,
}

impl Focus {
    /// O que esta tecla pede, se o controle está em foco. Clicar em qualquer lugar tira o foco.
    pub fn read<Message>(
        &mut self,
        event: &Event,
        shell: &mut Shell<'_, Message>,
    ) -> Option<Press> {
        if !self.0 {
            return None;
        }
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(_)) => {
                self.0 = false;
                shell.request_redraw();
                None
            }
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(key),
                modifiers,
                ..
            }) if (*key == Named::ContextMenu && modifiers.is_empty())
                || (*key == Named::F10 && *modifiers == keyboard::Modifiers::SHIFT) =>
            {
                Some(Press::Menu)
            }
            Event::Keyboard(keyboard::Event::KeyPressed { key, repeat, modifiers, .. })
                if modifiers.is_empty() =>
            {
                match key.as_ref() {
                    // Segurar não aciona de novo.
                    Key::Named(Named::Enter | Named::Space) | Key::Character(" ") => {
                        (!repeat).then_some(Press::Use)
                    }
                    Key::Named(Named::ArrowLeft | Named::ArrowDown) => Some(Press::Less),
                    Key::Named(Named::ArrowRight | Named::ArrowUp) => Some(Press::More),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    pub fn draw(&self, renderer: &mut Renderer, theme: &Theme, bounds: Rectangle, radius: f32) {
        if !self.0 {
            return;
        }
        let c = theme::colors(theme);
        for (inset, color) in [(0.0, c.focus), (RING, c.background)] {
            let quad = renderer::Quad {
                bounds: bounds.shrink(inset),
                border: border::rounded((radius - inset).max(0.0)).width(RING).color(color),
                ..renderer::Quad::default()
            };
            renderer.fill_quad(quad, Color::TRANSPARENT);
        }
    }
}

/// Dá o teclado a um controle que só atende o mouse.
pub fn reach<'a, Message>(
    content: impl Into<Element<'a, Message>>,
    on_press: impl Fn(Press) -> Option<Message> + 'a,
) -> Reach<'a, Message> {
    Reach { content: content.into(), on_press: Box::new(on_press), after: None }
}

/// Uma opção que liga e desliga.
pub fn toggle<'a, Message: Clone + 'a>(
    content: impl Into<Element<'a, Message>>,
    message: Message,
) -> Element<'a, Message> {
    reach(content, move |press| (press == Press::Use).then(|| message.clone())).into()
}

/// O valor ao lado, sem sair dos limites. `None` quando não há mais para onde ir.
pub fn step<T: Copy + Into<f64>>(value: T, press: Press, by: f64, limits: (T, T)) -> Option<f64> {
    let (now, low, high) = (value.into(), limits.0.into(), limits.1.into());
    let next = match press {
        Press::Use | Press::Menu => return None,
        Press::Less => (now - by).max(low),
        Press::More => (now + by).min(high),
    };
    ((next - now).abs() > f64::EPSILON).then_some(next)
}

pub struct Reach<'a, Message> {
    content: Element<'a, Message>,
    on_press: Box<dyn Fn(Press) -> Option<Message> + 'a>,
    after: Option<Message>,
}

impl<Message> Reach<'_, Message> {
    /// Enviada depois de cada mudança pelo teclado, como soltar o mouse.
    pub fn after(mut self, message: Message) -> Self {
        self.after = Some(message);
        self
    }
}

impl<Message: Clone> Widget<Message, Theme, Renderer> for Reach<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Focus>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Focus::default())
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
        operation.focusable(None, layout.bounds(), tree.state.downcast_mut::<Focus>());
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
        let press = tree.state.downcast_mut::<Focus>().read(event, shell);
        if let Some(message) = press.and_then(|press| (self.on_press)(press)) {
            shell.publish(message);
            if let Some(after) = &self.after {
                shell.publish(after.clone());
            }
        }
        if press.is_some() {
            shell.capture_event();
            return;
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
        let bounds = layout.bounds().expand(GAP);
        tree.state.downcast_ref::<Focus>().draw(renderer, theme, bounds, theme::RADIUS);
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

impl<'a, Message: Clone + 'a> From<Reach<'a, Message>> for Element<'a, Message> {
    fn from(reach: Reach<'a, Message>) -> Self {
        Self::new(reach)
    }
}

/// Fora do alcance do teclado enquanto `on`, como a tela atrás de uma pergunta. O foco de antes
/// fica guardado, e volta quando a pergunta fecha.
pub fn behind<'a, Message: 'a>(
    on: bool,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(Behind { on, content: content.into() })
}

struct Behind<'a, Message> {
    on: bool,
    content: Element<'a, Message>,
}

impl<Message> Widget<Message, Theme, Renderer> for Behind<'_, Message> {
    fn tag(&self) -> tree::Tag {
        struct Mark;
        tree::Tag::of::<Mark>()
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
        if !self.on {
            let child = &mut tree.children[0];
            self.content.as_widget_mut().operate(child, layout, renderer, operation);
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
        // Os modificadores passam, para ninguém achar que o Shift continua apertado.
        if self.on
            && matches!(
                event,
                Event::Keyboard(keyboard::Event::KeyPressed { .. }) | Event::InputMethod(_)
            )
        {
            return;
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

/// Vai ao próximo controle, ou ao anterior, e rola até ele aparecer inteiro. Depois do último
/// vem o primeiro.
pub fn walk<T: Send + 'static>(back: bool) -> impl Operation<T> {
    Look { back, seen: 0, focused: None }
}

struct Look {
    back: bool,
    seen: usize,
    focused: Option<usize>,
}

impl<T: Send + 'static> Operation<T> for Look {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<T>)) {
        operate(self);
    }

    fn focusable(&mut self, _: Option<&Id>, _: Rectangle, state: &mut dyn Focusable) {
        if state.is_focused() {
            self.focused = Some(self.seen);
        }
        self.seen += 1;
    }

    fn finish(&self) -> Outcome<T> {
        if self.seen == 0 {
            return Outcome::None;
        }
        let target = match (self.focused, self.back) {
            (None, false) => 0,
            (None, true) => self.seen - 1,
            (Some(now), false) => (now + 1) % self.seen,
            (Some(now), true) => (now + self.seen - 1) % self.seen,
        };
        Outcome::Chain(Box::new(Go { target, seen: 0 }))
    }
}

struct Go {
    target: usize,
    seen: usize,
}

impl<T: Send + 'static> Operation<T> for Go {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<T>)) {
        operate(self);
    }

    fn focusable(&mut self, _: Option<&Id>, _: Rectangle, state: &mut dyn Focusable) {
        if self.seen == self.target {
            state.focus();
        } else {
            state.unfocus();
        }
        self.seen += 1;
    }

    fn finish(&self) -> Outcome<T> {
        Outcome::Chain(Box::new(ShowFocused::default()))
    }
}

#[derive(Default)]
struct ShowFocused {
    /// O que cada área mostra, e quanto já rolou.
    areas: Vec<(Rectangle, Vector)>,
    /// A área em que a busca está.
    inside: Option<usize>,
    /// A área que acabou de ser vista. O que vem a seguir está dentro dela.
    entering: Option<usize>,
    /// A área a rolar, e quanto.
    wanted: Option<(usize, Vector)>,
}

/// Quanto rolar para um intervalo caber em outro.
fn missing(start: f32, size: f32, from: f32, space: f32) -> f32 {
    let (before, after) = (start - MARGIN - from, start + size + MARGIN - from - space);
    if before < 0.0 { before } else { after.max(0.0) }
}

impl<T: Send + 'static> Operation<T> for ShowFocused {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<T>)) {
        let before = self.inside;
        self.inside = self.entering.take().or(before);
        operate(self);
        self.inside = before;
    }

    fn scrollable(
        &mut self,
        _: Option<&Id>,
        bounds: Rectangle,
        _: Rectangle,
        moved: Vector,
        _: &mut dyn Scrollable,
    ) {
        self.entering = Some(self.areas.len());
        self.areas.push((bounds, moved));
    }

    fn focusable(&mut self, _: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
        if let Some(index) = self.inside.filter(|_| state.is_focused()) {
            let (area, moved) = self.areas[index];
            let place = bounds - moved;
            let by = Vector::new(
                missing(place.x, place.width, area.x, area.width),
                missing(place.y, place.height, area.y, area.height),
            );
            self.wanted = Some((index, by));
        }
    }

    fn finish(&self) -> Outcome<T> {
        match self.wanted {
            Some((index, by)) if by != Vector::ZERO => {
                Outcome::Chain(Box::new(Roll { index, by, seen: 0 }))
            }
            _ => Outcome::None,
        }
    }
}

struct Roll {
    index: usize,
    by: Vector,
    seen: usize,
}

impl<T> Operation<T> for Roll {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<T>)) {
        operate(self);
    }

    fn scrollable(
        &mut self,
        _: Option<&Id>,
        bounds: Rectangle,
        content: Rectangle,
        _: Vector,
        state: &mut dyn Scrollable,
    ) {
        if self.seen == self.index {
            let by = scrollable::AbsoluteOffset { x: self.by.x, y: self.by.y };
            state.scroll_by(by, bounds, content);
        }
        self.seen += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrows_stop_at_the_limits() {
        assert_eq!(step(50_u16, Press::More, 5.0, (0, 52)), Some(52.0));
        assert_eq!(step(0_u16, Press::Less, 5.0, (0, 52)), None);
        assert_eq!(step(10_u16, Press::Use, 5.0, (0, 52)), None);
    }

    #[test]
    fn scrolls_only_what_is_missing() {
        assert_eq!(missing(100.0, 40.0, 0.0, 300.0), 0.0);
        assert_eq!(missing(290.0, 40.0, 0.0, 300.0), 46.0);
        assert_eq!(missing(-30.0, 40.0, 0.0, 300.0), -46.0);
    }
}
