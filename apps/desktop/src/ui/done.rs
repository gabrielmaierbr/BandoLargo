//! Botões que respondem no próprio ícone: copiado ou colado, ele vira um visto verde e volta.

use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::svg::{self, Renderer as _};
use iced::advanced::widget::{Tree, Widget};
use iced::advanced::{Clipboard, Shell, renderer};
use iced::mouse::Cursor;
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, window};

use super::button::button;
use super::hint::{Side, hint};
use super::icons::Icon;
use super::motion::progress_at;
use super::theme::{self, Kind};
use crate::app::Message;

/// Quanto o visto fica, e quanto a troca demora.
const STAYS: Duration = Duration::from_millis(1600);
const TURN: Duration = Duration::from_millis(200);
const SIZE: f32 = 16.0;

/// Um botão quadrado com lado `size`. `done`: quando deu certo pela última vez.
pub fn done<'a>(
    icon: Icon,
    done: Option<Instant>,
    words: &'a str,
    size: f32,
    message: Message,
) -> Element<'a, Message> {
    let face = iced::widget::center(Element::new(Flip { icon, done }));
    let button = button(face).kind(Kind::Secondary).padding(0).width(size).height(size);
    hint(button.on_press(message), words, Side::Above)
}

struct Flip {
    icon: Icon,
    done: Option<Instant>,
}

impl Flip {
    /// Quanto do visto se vê, de 0 a 1.
    fn shown(&self, now: Instant) -> f32 {
        let Some(at) = self.done else { return 0.0 };
        let back = at + STAYS;
        if now < back { progress_at(at, now, TURN) } else { 1.0 - progress_at(back, now, TURN) }
    }
}

impl<Message> Widget<Message, Theme, Renderer> for Flip {
    fn size(&self) -> Size<Length> {
        Size::new(SIZE.into(), SIZE.into())
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::atomic(limits, SIZE, SIZE)
    }

    fn update(
        &mut self,
        _: &mut Tree,
        event: &Event,
        _: Layout<'_>,
        _: Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        let (Event::Window(window::Event::RedrawRequested(now)), Some(at)) = (event, self.done)
        else {
            return;
        };
        let back = at + STAYS;
        if *now < at + TURN || (back..back + TURN).contains(now) {
            shell.request_redraw();
        } else if *now < back {
            shell.request_redraw_at(back);
        }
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
        let (bounds, colors) = (layout.bounds(), theme::colors(theme));
        let shown = self.shown(Instant::now());
        for (icon, color, part) in
            [(self.icon, colors.text, 1.0 - shown), (Icon::Check, colors.success, shown)]
        {
            if part <= 0.01 {
                continue;
            }
            // O que sai encolhe um pouco, e o que chega cresce.
            let scale = 0.4f32.mul_add(part, 0.6);
            let side = SIZE * scale;
            let place = Rectangle::new(
                bounds.center() - iced::Vector::new(side / 2.0, side / 2.0),
                Size::new(side, side),
            );
            let picture = svg::Svg::new(icon.handle()).color(color).opacity(part);
            renderer.draw_svg(picture, place, *viewport);
        }
    }
}
