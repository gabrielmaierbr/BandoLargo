//! Escolher a parte da foto de perfil: arrastar move, e a roda do mouse ou a barra aproxima.

use bandolargo_i18n::Texts;
use iced::mouse::{self, Button, Cursor, Interaction};
use iced::widget::canvas::{self, Action, Event, Frame, Path, Stroke};
use iced::widget::{column, container, mouse_area, opaque, responsive, stack, text};
use iced::{Element, Fill, Point, Rectangle, Renderer, Size, Theme, border};

use super::fonts;
use super::theme::{self, Kind};
use super::widgets::{action, card, field, footer, slide};
use crate::app::{Message, PhotoMessage};
use crate::portraits::{Cut, Draft};

/// Lado da imagem na janela, quando há altura.
const SIDE: f32 = 300.0;
/// Título, barra, botões e espaços em volta dela.
const REST: f32 = 232.0;

pub fn view<'a>(t: &'a Texts, draft: &'a Draft, cut: Cut) -> Element<'a, Message> {
    let send = Message::Photo;
    let dialog = responsive(move |space| {
        let side = SIDE.min(space.height - REST).max(120.0);
        let picture = canvas::Canvas::new(Cropper { draft, cut }).width(side).height(side);
        let guides = canvas::Canvas::new(Guides).width(side).height(side);
        let picture = container(stack![container(picture).clip(true), guides]).center_x(Fill);
        let zoom = slide(Cut::ZOOM, cut.zoom, 5, move |zoom| {
            send(PhotoMessage::Cut(Cut { zoom, ..cut }.inside(draft.size)))
        });
        let buttons = footer(
            action(t.actions.cancel, Kind::Secondary, theme::MEDIUM)
                .on_press(send(PhotoMessage::Cancel)),
            action(t.settings.photo_use, Kind::Primary, theme::MEDIUM)
                .on_press(send(PhotoMessage::Use)),
        );
        let title = text(t.settings.photo_crop).size(18).font(fonts::BOLD);
        let content = column![title, picture, field(t.settings.photo_zoom, zoom), buttons];
        let dialog = opaque(card(content.spacing(16)).width(SIDE + 80.0));
        container(dialog).center(Fill).into()
    });
    let back = container(dialog).padding(8).style(theme::veil);
    opaque(mouse_area(back).on_press(send(PhotoMessage::Cancel)))
}

struct Cropper<'a> {
    draft: &'a Draft,
    cut: Cut,
}

impl canvas::Program<Message> for Cropper<'_> {
    /// Onde o arraste começou, e o que estava escolhido.
    type State = Option<(Point, Cut)>;

    fn update(
        &self,
        drag: &mut Self::State,
        event: &Event,
        bounds: Rectangle,
        cursor: Cursor,
    ) -> Option<Action<Message>> {
        let send = |cut: Cut| {
            let cut = cut.inside(self.draft.size);
            Action::publish(Message::Photo(PhotoMessage::Cut(cut))).and_capture()
        };
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(Button::Left)) => {
                *drag = Some((cursor.position_over(bounds)?, self.cut));
                Some(Action::capture())
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let (from, cut) = (*drag)?;
                let moved = cursor.position()? - from;
                Some(send(cut.moved(self.draft.size, (moved.x, moved.y), bounds.width)))
            }
            Event::Mouse(mouse::Event::ButtonReleased(Button::Left)) => {
                drag.take().map(|_| Action::capture())
            }
            Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                cursor.position_over(bounds)?;
                let up = match delta {
                    mouse::ScrollDelta::Lines { y, .. } | mouse::ScrollDelta::Pixels { y, .. } => {
                        *y > 0.0
                    }
                };
                let zoom = self.cut.zoom;
                let zoom = if up { zoom + 10 } else { zoom.saturating_sub(10) };
                Some(send(Cut { zoom, ..self.cut }))
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        _: &Self::State,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        frame.draw_image(self.cut.place(self.draft.size, bounds.width), &self.draft.handle);
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(&self, drag: &Self::State, bounds: Rectangle, at: Cursor) -> Interaction {
        match drag {
            Some(_) => Interaction::Grabbing,
            None if at.is_over(bounds) => Interaction::Grab,
            None => Interaction::default(),
        }
    }
}

/// Linhas de guia, por cima da imagem.
struct Guides;

impl canvas::Program<Message> for Guides {
    type State = ();

    fn draw(
        &self,
        (): &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut lines = Frame::new(renderer, bounds.size());
        let side = bounds.width;
        let faint = Stroke::default().with_width(1.0);
        let faint = faint.with_color(iced::Color::WHITE.scale_alpha(0.28));
        for part in [side / 3.0, side * 2.0 / 3.0] {
            lines.stroke(&Path::line(Point::new(part, 0.0), Point::new(part, side)), faint);
            lines.stroke(&Path::line(Point::new(0.0, part), Point::new(side, part)), faint);
        }
        // Os mesmos cantos com que a foto aparece.
        let edge = Path::rounded_rectangle(
            Point::new(1.0, 1.0),
            Size::new(side - 2.0, side - 2.0),
            border::Radius::new(theme::RADIUS * side / 96.0),
        );
        let color = theme::colors(theme).accent;
        lines.stroke(&edge, Stroke::default().with_width(2.0).with_color(color));
        vec![lines.into_geometry()]
    }
}
