//! Marca uma parte do monitor arrastando sobre a imagem dele.

use bandolargo_video::Region;
use iced::mouse::{self, Button, Cursor, Interaction};
use iced::widget::canvas::{self, Action, Event, Frame, Path, Stroke};
use iced::{Element, Fill, Point, Rectangle, Renderer, Size, Theme};

use super::theme;

/// Menor que isto é um clique sem querer.
const SMALLEST: f32 = 0.02;

pub fn picker<'a, Message: 'a>(
    region: Option<Region>,
    on_pick: impl Fn(Region) -> Message + 'a,
) -> Element<'a, Message> {
    canvas::Canvas::new(Picker { region, on_pick }).width(Fill).height(Fill).into()
}

struct Picker<F> {
    region: Option<Region>,
    on_pick: F,
}

/// Onde o arraste começou e onde está.
type Drag = Option<(Point, Point)>;

/// Entre dois pontos, em qualquer direção, sem sair da imagem.
fn between((from, to): (Point, Point), area: Size) -> Region {
    let side = |a: f32, b: f32, whole: f32| {
        let (a, b) = ((a / whole).clamp(0.0, 1.0), (b / whole).clamp(0.0, 1.0));
        (a.min(b), (a - b).abs())
    };
    let (x, width) = side(from.x, to.x, area.width);
    let (y, height) = side(from.y, to.y, area.height);
    Region { x, y, width, height }
}

fn is_real(region: Region) -> bool {
    region.width >= SMALLEST && region.height >= SMALLEST
}

impl<Message, F: Fn(Region) -> Message> canvas::Program<Message> for Picker<F> {
    type State = Drag;

    fn update(
        &self,
        drag: &mut Drag,
        event: &Event,
        bounds: Rectangle,
        cursor: Cursor,
    ) -> Option<Action<Message>> {
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(Button::Left)) => {
                let start = cursor.position_in(bounds)?;
                *drag = Some((start, start));
                Some(Action::request_redraw().and_capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let (_, end) = drag.as_mut()?;
                *end = cursor.position_from(bounds.position())?;
                Some(Action::request_redraw().and_capture())
            }
            Event::Mouse(mouse::Event::ButtonReleased(Button::Left)) => {
                let region = between(drag.take()?, bounds.size());
                Some(if is_real(region) {
                    Action::publish((self.on_pick)(region)).and_capture()
                } else {
                    Action::request_redraw()
                })
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        drag: &Drag,
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let region = drag.map(|drag| between(drag, bounds.size())).or(self.region);
        if let Some(region) = region {
            let Size { width, height } = bounds.size();
            let (left, top) = (region.x * width, region.y * height);
            let (right, bottom) = (left + region.width * width, top + region.height * height);
            // Escurece o que fica de fora.
            for (start, size) in [
                (Point::ORIGIN, Size::new(width, top)),
                (Point::new(0.0, bottom), Size::new(width, height - bottom)),
                (Point::new(0.0, top), Size::new(left, bottom - top)),
                (Point::new(right, top), Size::new(width - right, bottom - top)),
            ] {
                frame.fill_rectangle(start, size, iced::Color::BLACK.scale_alpha(0.55));
            }
            let edge =
                Path::rectangle(Point::new(left, top), Size::new(right - left, bottom - top));
            let color = theme::colors(theme).accent;
            frame.stroke(&edge, Stroke::default().with_width(2.0).with_color(color));
        }
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(&self, _: &Drag, bounds: Rectangle, cursor: Cursor) -> Interaction {
        if cursor.is_over(bounds) { Interaction::Crosshair } else { Interaction::default() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_direction_gives_the_same_region_inside_the_image() {
        let area = Size::new(200.0, 100.0);
        let (a, b) = (Point::new(50.0, 25.0), Point::new(150.0, 75.0));
        let expected = Region { x: 0.25, y: 0.25, width: 0.5, height: 0.5 };
        assert_eq!(between((a, b), area), expected);
        assert_eq!(between((b, a), area), expected);
        let outside = between((a, Point::new(900.0, -40.0)), area);
        assert_eq!(outside, Region { x: 0.25, y: 0.0, width: 0.75, height: 0.25 });
        assert!(is_real(expected) && !is_real(between((a, a), area)));
    }
}
