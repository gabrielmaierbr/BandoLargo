//! Escolher a parte da foto ou da imagem larga do perfil: arrastar move, e a roda do mouse ou a barra aproxima.

use bandolargo_i18n::Texts;
use iced::mouse::{self, Button, Cursor, Interaction};
use iced::widget::canvas::{self, Action, Event, Frame, Path, Stroke};
use iced::widget::image::Handle;
use iced::widget::{column, container, opaque, responsive, stack, text};
use iced::{Element, Fill, Point, Rectangle, Renderer, Size, Theme, border};

use super::dialog;
use super::fonts;
use super::theme::{self, Kind};
use super::widgets::{action, card, footer, measured, slide};
use crate::app::{Message, PhotoMessage};
use crate::portraits::{Cut, Draft, Shape};

/// Lado da foto na janela, quando há altura, e largura da imagem larga.
const SIDE: f32 = 300.0;
const WIDE: f32 = 460.0;
/// Título, barra, botões e espaços em volta dela.
const REST: f32 = 232.0;

pub fn view<'a>(
    t: &'a Texts,
    draft: &'a Draft,
    cut: Cut,
    frost: Option<&'a Handle>,
) -> Element<'a, Message> {
    let send = Message::Photo;
    let dialog = responsive(move |space| {
        let (most, title, use_it) = match cut.shape {
            Shape::Square => (SIDE, t.settings.photo_crop, t.settings.photo_use),
            Shape::Wide | Shape::Strip => (WIDE, t.settings.banner_crop, t.settings.banner_use),
        };
        let ratio = cut.shape.ratio();
        let width = most.min((space.height - REST) * ratio).max(120.0);
        let height = width / ratio;
        let picture = canvas::Canvas::new(Cropper { draft, cut }).width(width).height(height);
        let guides = canvas::Canvas::new(Guides).width(width).height(height);
        let picture = container(stack![container(picture).clip(true), guides]).center_x(Fill);
        let near = move |zoom| send(PhotoMessage::Cut(Cut { zoom, ..cut }.inside(draft.size)));
        let zoom = slide(Cut::ZOOM, cut.zoom, 5, near);
        let zoom = measured(
            t.settings.photo_zoom,
            format!("{}%", cut.zoom),
            53.0,
            near(*Cut::ZOOM.start()),
            zoom,
        );
        let buttons = footer(
            action(t.actions.cancel, Kind::Secondary, theme::MEDIUM)
                .on_press(send(PhotoMessage::Cancel)),
            action(use_it, Kind::Primary, theme::MEDIUM).on_press(send(PhotoMessage::Use)),
        );
        let title = text(title).size(18).font(fonts::BOLD);
        let content = column![title, picture, zoom, buttons];
        let card = card(content.spacing(16)).width(most + 80.0);
        dialog::over(frost, card, Some(send(PhotoMessage::Cancel)))
    });
    opaque(dialog)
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
        let (width, height) = (bounds.width, bounds.height);
        let faint = Stroke::default().with_width(1.0);
        let faint = faint.with_color(iced::Color::WHITE.scale_alpha(0.28));
        for part in [1.0 / 3.0, 2.0 / 3.0] {
            let (x, y) = (width * part, height * part);
            lines.stroke(&Path::line(Point::new(x, 0.0), Point::new(x, height)), faint);
            lines.stroke(&Path::line(Point::new(0.0, y), Point::new(width, y)), faint);
        }
        // Os mesmos cantos com que a foto aparece.
        let edge = Path::rounded_rectangle(
            Point::new(1.0, 1.0),
            Size::new(width - 2.0, height - 2.0),
            border::Radius::new(theme::RADIUS * height / 96.0),
        );
        let color = theme::colors(theme).accent;
        lines.stroke(&edge, Stroke::default().with_width(2.0).with_color(color));
        vec![lines.into_geometry()]
    }
}
