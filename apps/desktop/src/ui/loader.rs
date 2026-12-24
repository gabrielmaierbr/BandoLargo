//! O gato que dá a volta enquanto a internet responde. Só aparece se a espera for de verdade.
//!
//! O desenho e o movimento são os de `loader.svg`, separados em camadas: o programa não anima SVG,
//! e assim a placa só gira imagens já prontas.

use std::sync::LazyLock;
use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::svg::{self, Renderer as _};
use iced::advanced::widget::{Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, renderer};
use iced::mouse::Cursor;
use iced::{
    Element, Event, Length, Point, Radians, Rectangle, Renderer, Size, Theme, Vector, window,
};

use super::motion;

/// Uma resposta mais rápida que isto não mostra nada: um desenho que pisca atrapalha.
const WAIT: Duration = Duration::from_millis(400);
/// Quanto leva para aparecer.
const FADE: Duration = Duration::from_millis(200);
/// Uma volta.
const TURN: Duration = Duration::from_millis(1600);
/// Entre um desenho e outro.
const FRAME: Duration = Duration::from_millis(20);
/// Lado do desenho original, em que estão as medidas daqui.
const SIDE: f32 = 280.0;

macro_rules! layers {
    ($($name:ident => $file:literal),+ $(,)?) => {
        $(static $name: LazyLock<svg::Handle> = LazyLock::new(|| {
            let file = include_bytes!(concat!("../../../../assets/loader/", $file, ".svg"));
            svg::Handle::from_memory(file.as_slice())
        });)+
    };
}

layers! {
    RING => "ring",
    TRAIL => "trail",
    STAR => "star",
    BASE => "base",
    EYES => "eyes",
    EYES_HALF => "eyes-half",
    EYES_SHUT => "eyes-shut",
    TAIL => "tail",
    KNOT => "knot",
    FRONT => "front",
}

/// Onde cada peça gira, e o lado da imagem dela.
const MIDDLE: Point = Point::new(140.0, 140.0);
const STAR_AT: (Point, f32) = (Point::new(140.0, 24.0), 52.0);
const CAT_AT: (Point, f32) = (Point::new(140.0, 152.0), 224.0);
const KNOT_AT: (Point, f32) = (Point::new(142.0, 185.0), 180.0);
const TAIL_AT: (Point, f32) = (Point::new(174.0, 189.0), 90.0);

pub fn loader<'a, Message: 'a>(size: f32) -> Element<'a, Message> {
    Element::new(Loader { size })
}

struct Loader {
    size: f32,
}

struct Since(Instant);

/// Um giro em volta de um ponto e um passo, em graus e em pontos do desenho.
#[derive(Clone, Copy)]
struct Turn {
    around: Point,
    by: f32,
    step: Vector,
}

impl Turn {
    fn new(around: Point, by: f32) -> Self {
        Self { around, by, step: Vector::ZERO }
    }

    fn of(self, at: Point) -> Point {
        let (sin, cos) = self.by.to_radians().sin_cos();
        let from = at - self.around;
        let turned = Vector::new(from.x * cos - from.y * sin, from.x * sin + from.y * cos);
        self.around + turned + self.step
    }
}

/// O valor de agora entre os pontos (parte da volta, valor), macio na saída e na chegada.
fn between(points: &[(f32, f32)], now: f32) -> f32 {
    let next = points.iter().position(|(at, _)| *at > now).unwrap_or(points.len() - 1).max(1);
    let ((start, from), (end, to)) = (points[next - 1], points[next]);
    let part = ((now - start) / (end - start)).clamp(0.0, 1.0);
    from + (to - from) * part * part * (3.0 - 2.0 * part)
}

/// Cada peça com o centro, o lado e o giro, de trás para a frente. `now` é a parte da volta.
fn pieces(now: f32) -> [(&'static svg::Handle, Point, f32, f32); 8] {
    let orbit = Turn::new(MIDDLE, 36.0 + 360.0 * now);
    let cat = Turn {
        step: Vector::new(0.0, between(&[(0.0, 3.0), (0.5, -4.0), (1.0, 3.0)], now)),
        ..Turn::new(CAT_AT.0, between(&[(0.0, -1.5), (0.5, 1.5), (1.0, -1.5)], now))
    };
    let wind = [(0.0, -3.0), (0.25, 3.0), (0.5, -3.0), (0.75, 3.0), (1.0, -3.0)];
    let knot = Turn::new(KNOT_AT.0, between(&wind, now));
    let wave = [(0.0, 7.0), (0.25, -7.0), (0.5, 7.0), (0.75, -7.0), (1.0, 7.0)];
    let wave = between(&wave, now);
    let blink = [(0.0, 1.0), (0.58, 1.0), (0.62, 0.1), (0.63, 0.1), (0.68, 1.0), (1.0, 1.0)];
    let eyes = match between(&blink, now) {
        open if open > 0.75 => &EYES,
        open if open > 0.3 => &EYES_HALF,
        _ => &EYES_SHUT,
    };
    let whole = |piece, turn: Turn| (piece, turn.of(CAT_AT.0), CAT_AT.1, turn.by);
    [
        (&*RING, MIDDLE, SIDE, 0.0),
        (&*TRAIL, MIDDLE, SIDE, orbit.by),
        (&*STAR, orbit.of(STAR_AT.0), STAR_AT.1, orbit.by + 360.0 * now),
        whole(&*BASE, cat),
        whole(&**eyes, cat),
        (&*TAIL, cat.of(knot.of(TAIL_AT.0)), TAIL_AT.1, cat.by + knot.by + wave),
        (&*KNOT, cat.of(KNOT_AT.0), KNOT_AT.1, cat.by + knot.by),
        whole(&*FRONT, cat),
    ]
}

impl<Message> Widget<Message, Theme, Renderer> for Loader {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Since>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Since(Instant::now()))
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.size.into(), self.size.into())
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, _: &layout::Limits) -> layout::Node {
        // O lugar já fica reservado: nada pula quando o gato aparece.
        layout::Node::new(Size::new(self.size, self.size))
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        _: Layout<'_>,
        _: Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let since = tree.state.downcast_ref::<Since>().0;
            let shows = since + WAIT;
            if *now < shows {
                shell.request_redraw_at(shows);
            } else if motion::is_on() {
                shell.request_redraw_at(*now + FRAME);
            }
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: Cursor,
        _: &Rectangle,
    ) {
        let since = tree.state.downcast_ref::<Since>().0;
        // Sem animações, o gato só fica ali, e nos testes aparece na hora.
        let (now, opacity) = if motion::is_on() {
            let Some(shown) = since.elapsed().checked_sub(WAIT) else { return };
            let turn = shown.as_secs_f32() / TURN.as_secs_f32();
            (turn.fract(), (shown.as_secs_f32() / FADE.as_secs_f32()).min(1.0))
        } else {
            (0.0, 1.0)
        };
        let bounds = layout.bounds();
        let scale = self.size / SIDE;
        for (piece, at, side, turn) in pieces(now) {
            let side = side * scale;
            let corner = bounds.position() + Vector::new(at.x * scale, at.y * scale)
                - Vector::new(side / 2.0, side / 2.0);
            let place = Rectangle::new(corner, Size::new(side, side));
            let piece =
                svg::Svg::new(piece.clone()).rotation(Radians(turn.to_radians())).opacity(opacity);
            renderer.draw_svg(piece, place, bounds);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_ends_where_it_began() {
        for ((_, from, _, one), (_, to, _, two)) in pieces(0.0).iter().zip(pieces(0.999_99)) {
            assert!(from.distance(to) < 0.1, "{from:?} {to:?}");
            let apart = (two - one).rem_euclid(360.0);
            assert!(apart < 0.1 || apart > 359.9, "{one} {two}");
        }
        // No meio da volta, a estrela está do outro lado.
        let star = |now| pieces(now)[2].1;
        assert!((star(0.0).distance(star(0.5)) - 232.0).abs() < 0.1);
        // Tudo dentro do desenho.
        for step in 0_u8..50 {
            let at = star(f32::from(step) / 50.0);
            assert!((22.0..=258.0).contains(&at.x) && (22.0..=258.0).contains(&at.y), "{at:?}");
        }
    }

    #[test]
    fn values_ease_between_their_points() {
        let points = [(0.0, 0.0), (0.5, 10.0), (1.0, 0.0)];
        for (now, wanted) in [(0.0, 0.0), (0.25, 5.0), (0.5, 10.0), (0.75, 5.0), (1.0, 0.0)] {
            assert!((between(&points, now) - wanted).abs() < 0.001, "{now}");
        }
    }
}
