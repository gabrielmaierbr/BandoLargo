//! Botão com as transições da referência visual: só cor e borda mudam, nunca o tamanho.

use std::cell::Cell;
use std::time::Instant;

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay, renderer, svg};
use iced::mouse::{self, Cursor, Interaction};
use iced::{
    Color, Element, Event, Length, Padding, Rectangle, Renderer, Size, Theme, Vector, border,
    window,
};

use super::icons::Icon;
use super::motion::{self, HOVER, mix};
use super::reach::{Focus, Press};
use super::theme::{self, EDGE, Kind, Look, Touch};

pub fn button<'a, Message>(content: impl Into<Element<'a, Message>>) -> Button<'a, Message> {
    Button {
        content: content.into(),
        kind: Kind::Secondary,
        on_press: None,
        width: Length::Shrink,
        height: Length::Shrink,
        padding: Padding::ZERO,
        joint: Joint::Alone,
    }
}

/// Dois botões que formam um só: cada um tem cantos retos do lado em que encosta no outro.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Joint {
    Alone,
    Start,
    End,
}

impl Joint {
    /// Fresta entre os dois.
    pub const GAP: f32 = 2.0;

    fn corners(self, radius: f32) -> border::Radius {
        let flat = 2.0;
        match self {
            Self::Alone => radius.into(),
            Self::Start => border::Radius::new(radius).right(flat),
            Self::End => border::Radius::new(radius).left(flat),
        }
    }
}

pub struct Button<'a, Message> {
    content: Element<'a, Message>,
    kind: Kind,
    on_press: Option<Message>,
    width: Length,
    height: Length,
    padding: Padding,
    joint: Joint,
}

impl<Message> Button<'_, Message> {
    pub const fn joint(mut self, joint: Joint) -> Self {
        self.joint = joint;
        self
    }

    pub const fn kind(mut self, kind: Kind) -> Self {
        self.kind = kind;
        self
    }

    /// Sem isto o botão aparece apagado.
    pub fn on_press(mut self, message: Message) -> Self {
        self.on_press = Some(message);
        self
    }

    pub fn on_press_maybe(mut self, message: Option<Message>) -> Self {
        self.on_press = message;
        self
    }

    pub fn width(mut self, width: impl Into<Length>) -> Self {
        self.width = width.into();
        self
    }

    pub fn height(mut self, height: impl Into<Length>) -> Self {
        self.height = height.into();
        self
    }

    pub fn padding(mut self, padding: impl Into<Padding>) -> Self {
        self.padding = padding.into();
        self
    }
}

/// De uma aparência a outra.
#[derive(Clone, Copy)]
struct Change {
    from: Look,
    to: Look,
    since: Instant,
}

impl Change {
    fn now(self) -> Look {
        let amount = motion::progress(self.since, HOVER);
        let (from, to) = (self.from, self.to);
        Look {
            fill: mix(from.fill, to.fill, amount),
            edge: mix(from.edge, to.edge, amount),
            ink: mix(from.ink, to.ink, amount),
            icon: mix(from.icon, to.icon, amount),
        }
    }
}

#[derive(Default)]
struct State {
    focus: Focus,
    pressed: bool,
    /// O que valia no último desenho.
    shown: Option<(Kind, Touch)>,
    touch: Touch,
    change: Cell<Option<Change>>,
}

thread_local! {
    /// Cor dos ícones do botão que está sendo desenhado.
    static ICON: Cell<Color> = const { Cell::new(Color::WHITE) };
}

impl<Message: Clone> Widget<Message, Theme, Renderer> for Button<'_, Message> {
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
        Size { width: self.width, height: self.height }
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::padded(limits, self.width, self.height, self.padding, |limits| {
            self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
        })
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds());
        // Os botões da janela ficam de fora, como em qualquer programa do Windows.
        if self.on_press.is_some() && !matches!(self.kind, Kind::Frame | Kind::Close) {
            let state = tree.state.downcast_mut::<State>();
            operation.focusable(None, layout.bounds(), &mut state.focus);
        }
        operation.traverse(&mut |operation| {
            if let Some(inner) = layout.children().next() {
                let child = &mut tree.children[0];
                self.content.as_widget_mut().operate(child, inner, renderer, operation);
            }
        });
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
        if let Some(inner) = layout.children().next() {
            let child = &mut tree.children[0];
            self.content
                .as_widget_mut()
                .update(child, event, inner, cursor, renderer, clipboard, shell, viewport);
        }
        let state = tree.state.downcast_mut::<State>();
        let is_over = cursor.is_over(layout.bounds());
        if let Some(message) = &self.on_press
            && !shell.is_event_captured()
            && state.focus.read(event, shell) == Some(Press::Use)
        {
            shell.publish(message.clone());
            shell.capture_event();
        }
        if !shell.is_event_captured() {
            match (event, &self.on_press) {
                (Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)), Some(_))
                    if is_over =>
                {
                    state.pressed = true;
                    shell.capture_event();
                }
                (Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)), message)
                    if std::mem::take(&mut state.pressed) =>
                {
                    if let Some(message) = message.as_ref().filter(|_| is_over) {
                        shell.publish(message.clone());
                    }
                    shell.capture_event();
                }
                _ => {}
            }
        }
        let touch = match (&self.on_press, is_over, state.pressed) {
            (None, ..) => Touch::Disabled,
            (_, true, true) => Touch::Pressed,
            (_, true, false) => Touch::Hovered,
            (_, false, _) => Touch::Idle,
        };
        let now = Some((self.kind, touch));
        if matches!(event, Event::Window(window::Event::RedrawRequested(_))) {
            // O desenho só descobre a cor nova. Quem pede os próximos quadros é aqui.
            let is_moving = state
                .change
                .get()
                .is_some_and(|change| motion::progress(change.since, HOVER) < 1.0);
            if state.shown != now || is_moving {
                shell.request_redraw();
            }
            (state.shown, state.touch) = (now, touch);
        } else if state.shown.is_some() && state.shown != now {
            shell.request_redraw();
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
        let inner = layout.children().next().map_or(Interaction::None, |inner| {
            let child = &tree.children[0];
            self.content.as_widget().mouse_interaction(child, inner, cursor, viewport, renderer)
        });
        if inner != Interaction::None || !cursor.is_over(layout.bounds()) {
            inner
        } else if self.on_press.is_some() {
            Interaction::Pointer
        } else {
            Interaction::Idle
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;

        let state = tree.state.downcast_ref::<State>();
        let wanted = theme::look(self.kind, state.touch, theme::colors(theme));
        let change = match state.change.get() {
            Some(change) if change.to == wanted => change,
            Some(old) => Change { from: old.now(), to: wanted, since: Instant::now() },
            None => Change { from: wanted, to: wanted, since: Instant::now() },
        };
        state.change.set(Some(change));
        let look = change.now();
        // Uma borda transparente furaria o fundo, que ficaria menor que o botão.
        let edge = if look.edge.a > 0.0 { look.edge } else { look.fill };
        let quad = renderer::Quad {
            bounds: layout.bounds(),
            border: border::rounded(self.joint.corners(self.kind.radius())).width(EDGE).color(edge),
            ..renderer::Quad::default()
        };
        renderer.fill_quad(quad, look.fill);
        if let Some(inner) = layout.children().next() {
            let before = ICON.replace(look.icon);
            let style = renderer::Style { text_color: look.ink };
            let content = self.content.as_widget();
            content.draw(&tree.children[0], renderer, theme, &style, inner, cursor, viewport);
            ICON.set(before);
        }
        if self.on_press.is_some() {
            state.focus.draw(renderer, theme, layout.bounds(), self.kind.radius());
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let inner = layout.children().next()?;
        let child = &mut tree.children[0];
        self.content.as_widget_mut().overlay(child, inner, renderer, viewport, translation)
    }
}

impl<'a, Message: Clone + 'a> From<Button<'a, Message>> for Element<'a, Message> {
    fn from(button: Button<'a, Message>) -> Self {
        Self::new(button)
    }
}

/// Ícone que acompanha a cor do botão em que está.
pub fn mark<'a, Message: 'a>(icon: Icon, size: f32) -> Element<'a, Message> {
    Element::new(Mark { icon, size })
}

struct Mark {
    icon: Icon,
    size: f32,
}

impl<Message> Widget<Message, Theme, Renderer> for Mark {
    fn size(&self) -> Size<Length> {
        Size::new(self.size.into(), self.size.into())
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, _: &layout::Limits) -> layout::Node {
        layout::Node::new(Size::new(self.size, self.size))
    }

    fn draw(
        &self,
        _: &Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::svg::Renderer as _;

        let picture = svg::Svg::new(self.icon.handle()).color(ICON.get());
        renderer.draw_svg(picture, layout.bounds(), *viewport);
    }
}
