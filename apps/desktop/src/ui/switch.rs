//! Chave de ligar e desligar, que desliza de um lado ao outro. O modelo está em
//! `Identidade visual/Switches`, “Com símbolos”.

use std::cell::Cell;
use std::sync::LazyLock;
use std::time::Instant;

use iced::advanced::layout::{self, Layout};
use iced::advanced::svg::{self, Renderer as _};
use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{Clipboard, Renderer as _, Shell, renderer};
use iced::mouse::{self, Cursor, Interaction};
use iced::{
    Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, border, touch, window,
};

use super::motion::{self, HOVER, mix};
use super::theme::{self, EDGE};

const SIZE: Size = Size::new(44.0, 22.0);
/// Entre a borda e o botão que desliza.
const INSET: f32 = 3.5;

macro_rules! mark {
    ($path:literal) => {
        LazyLock::new(|| {
            let file = concat!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d=""##,
                $path,
                r##""/></svg>"##
            );
            svg::Handle::from_memory(file.as_bytes())
        })
    };
}

/// Os sinais de desligada e de ligada.
static DASH: LazyLock<svg::Handle> = mark!("M4.5 8h7");
static CHECK: LazyLock<svg::Handle> = mark!("M3.8 8.1 6.6 11 12.3 5.2");

pub fn switch<'a, Message: Clone + 'a>(on: bool, message: Message) -> Element<'a, Message> {
    Element::new(Switch { on, message })
}

struct Switch<Message> {
    on: bool,
    message: Message,
}

#[derive(Clone, Copy)]
struct State {
    on: bool,
    /// De onde o botão saiu, de 0 a 1, e quando.
    from: f32,
    since: Instant,
}

impl State {
    fn place(self) -> f32 {
        let to = f32::from(u8::from(self.on));
        self.from + (to - self.from) * motion::progress(self.since, HOVER)
    }

    fn is_moving(self) -> bool {
        (self.place() - f32::from(u8::from(self.on))).abs() > 0.001
    }
}

impl<Message: Clone> Widget<Message, Theme, Renderer> for Switch<Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Cell<State>>()
    }

    fn state(&self) -> tree::State {
        // Ao abrir a tela, já aparece no lugar.
        let from = f32::from(u8::from(self.on));
        tree::State::new(Cell::new(State { on: self.on, from, since: Instant::now() }))
    }

    fn diff(&self, tree: &mut Tree) {
        let state = tree.state.downcast_ref::<Cell<State>>();
        let now = state.get();
        if now.on != self.on {
            // Mudar de ideia no meio do caminho volta de onde estava.
            state.set(State { on: self.on, from: now.place(), since: Instant::now() });
        }
    }

    fn size(&self) -> Size<Length> {
        Size::new(SIZE.width.into(), SIZE.height.into())
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, _: &layout::Limits) -> layout::Node {
        layout::Node::new(SIZE)
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
            | Event::Touch(touch::Event::FingerPressed { .. })
                if cursor.is_over(layout.bounds()) =>
            {
                shell.publish(self.message.clone());
                shell.capture_event();
            }
            // A borda acende com o mouse em cima.
            Event::Mouse(mouse::Event::CursorMoved { .. })
                if cursor.is_over(layout.bounds().expand(8.0)) =>
            {
                shell.request_redraw();
            }
            Event::Window(window::Event::RedrawRequested(_))
                if tree.state.downcast_ref::<Cell<State>>().get().is_moving() =>
            {
                shell.request_redraw();
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        _: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        _: &Rectangle,
        _: &Renderer,
    ) -> Interaction {
        if cursor.is_over(layout.bounds()) { Interaction::Pointer } else { Interaction::None }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
        _: &Rectangle,
    ) {
        let c = theme::colors(theme);
        let place = tree.state.downcast_ref::<Cell<State>>().get().place();
        let bounds = layout.bounds();
        let (off, on) = if cursor.is_over(bounds) {
            (c.secondary, c.accent)
        } else {
            (c.switch_off, c.switch_on)
        };
        let edge = border::rounded(theme::SMALL_RADIUS).width(EDGE).color(mix(off, on, place));
        let back = renderer::Quad { bounds, border: edge, ..renderer::Quad::default() };
        renderer.fill_quad(back, mix(c.inset, mix(c.surface, c.accent, 0.14), place));
        let side = SIZE.height - 2.0 * INSET;
        let travel = SIZE.width - 2.0 * INSET - side;
        let at = Point::new(bounds.x + INSET + travel * place, bounds.y + INSET);
        let knob = Rectangle::new(at, Size::new(side, side));
        let quad = renderer::Quad {
            bounds: knob,
            border: border::rounded(theme::SMALL_RADIUS - 3.0),
            ..renderer::Quad::default()
        };
        renderer.fill_quad(quad, mix(c.secondary, c.accent, place));
        // O sinal não depende da cor. No meio do caminho, um dá lugar ao outro.
        let is_on = place > 0.5;
        let (mark, color) = if is_on { (&CHECK, c.on_accent) } else { (&DASH, c.inset) };
        let seen = ((place - 0.5).abs() * 2.0).min(1.0);
        let mark = svg::Svg::new((*mark).clone()).color(color).opacity(seen);
        renderer.draw_svg(mark, knob, knob);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knob_ends_on_the_right_side() {
        // Nos testes não há espera: chega na hora.
        let state = |on| State { on, from: 0.5, since: Instant::now() };
        assert!((state(true).place() - 1.0).abs() < 0.001 && state(false).place() < 0.001);
        assert!(!state(true).is_moving());
    }
}
