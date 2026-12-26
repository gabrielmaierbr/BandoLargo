//! Escolher a parte da foto ou da imagem larga do perfil: arrastar move, e a roda do mouse ou a barra aproxima.

use iced::mouse::{self, Button, Cursor, Interaction};
use iced::widget::canvas::{self, Action, Event, Frame, Path, Stroke};
use iced::widget::image::Handle;
use iced::widget::{column, container, opaque, responsive, row, stack, text};
use iced::{Center, Element, Fill, Padding, Point, Rectangle, Renderer, Size, Theme, border};
use nekoyobu_i18n::Texts;

use super::dialog;
use super::fonts;
use super::icons::{Icon, icon};
use super::theme::{self, Kind};
use super::widgets::{action, card, footer, measured, segmented, shorten, slide};
use crate::app::picker::Making;
use crate::app::{Message, PhotoMessage};
use crate::portraits::{Cut, Draft, Shape};
use crate::stickers::{Form, Look};

/// Lado da foto na janela, quando há altura, e largura da imagem larga.
const SIDE: f32 = 300.0;
const WIDE: f32 = 460.0;
const STICKER: f32 = 220.0;
/// Lado da amostra de um sticker.
const MADE: f32 = 132.0;
/// Título, barra, botões e espaços em volta dela.
const REST: f32 = 232.0;
/// E a prévia, em um canal: como ele fica na lista.
const SAMPLE: Size = Size::new(192.0, 50.0);

pub fn view<'a>(
    t: &'a Texts,
    (draft, cut): (&'a Draft, Cut),
    (channel, making): (Option<Channel>, Option<&'a Making>),
    frost: Option<&'a Handle>,
) -> Element<'a, Message> {
    let send = Message::Photo;
    let dialog = responsive(move |space| {
        let (most, title, use_it) = match cut.shape {
            Shape::Square | Shape::Effect => (SIDE, t.settings.photo_crop, t.settings.photo_use),
            Shape::Wide | Shape::Strip => (WIDE, t.settings.banner_crop, t.settings.banner_use),
            Shape::Sticker => (STICKER, t.picker.make, t.picker.use_it),
        };
        let ratio = cut.shape.ratio();
        let rest = match cut.shape {
            Shape::Sticker => REST + 90.0,
            _ if channel.is_some() => REST + SAMPLE.height + 20.0,
            _ => REST,
        };
        let width = most.min((space.height - rest) * ratio).max(120.0);
        let height = width / ratio;
        let cropper = |is_sample| Cropper { draft, cut, is_sample };
        let picture = canvas::Canvas::new(cropper(false)).width(width).height(height);
        let guides = canvas::Canvas::new(Guides).width(width).height(height);
        // O nome por cima, do tamanho que terá: o que ele esconde se vê aqui.
        let name = channel.as_ref().map(|it| it.over(width / SAMPLE.width));
        let round = theme::RADIUS * height / 96.0;
        let corners = canvas::Canvas::new(Corners(round)).width(width).height(height);
        let picture = stack![container(picture).clip(true)].push(name).push(corners).push(guides);
        let picture = picture.width(width).height(height);
        let picture = match making {
            // Ao lado, como ele fica.
            Some(making) => {
                let made = making.sample.as_ref().map(|made| {
                    iced::widget::image::Image::new(made.clone()).width(MADE).height(MADE)
                });
                let made = container(column![].push(made)).center_x(Fill).center_y(height);
                container(row![picture, made].spacing(16))
            }
            None => container(picture).center_x(Fill),
        };
        let sample = channel.as_ref().map(|it| {
            let Size { width, height } = SAMPLE;
            let picture = canvas::Canvas::new(cropper(true)).width(width).height(height);
            let corners = canvas::Canvas::new(Corners(theme::RADIUS - 2.0));
            let corners = corners.width(width).height(height);
            let picture = stack![container(picture).clip(true), it.over(1.0), corners];
            container(picture.width(width).height(height)).center_x(Fill)
        });
        let look = making.map(|making| {
            let look = making.look;
            let forms = [
                (Form::Whole, t.picker.form_whole),
                (Form::Rounded, t.picker.form_rounded),
                (Form::Circle, t.picker.form_circle),
            ];
            let set = move |look| send(PhotoMessage::Look(look));
            let forms = segmented(forms, &look.form, move |form| set(Look { form, ..look }));
            let outline = super::extra::check(t.picker.outline, look.outline, move |outline| {
                set(Look { outline, ..look })
            });
            column![forms, outline].spacing(12)
        });
        let near = move |zoom| send(PhotoMessage::Cut(Cut { zoom, ..cut }.inside(draft.size)));
        let zoom = slide(Cut::zooms(cut.shape), cut.zoom, 5, near);
        let zoom = measured(t.settings.photo_zoom, format!("{}%", cut.zoom), 53.0, near(100), zoom);
        let buttons = footer(
            action(t.actions.cancel, Kind::Secondary, theme::MEDIUM)
                .on_press(send(PhotoMessage::Cancel)),
            action(use_it, Kind::Primary, theme::MEDIUM).on_press(send(PhotoMessage::Use)),
        );
        let title = text(title).size(18).font(fonts::BOLD);
        let content = column![title, picture].push(sample).push(look).push(zoom).push(buttons);
        let beside = if making.is_some() { MADE + 40.0 } else { 0.0 };
        let card = card(content.spacing(16)).width(most + 80.0 + beside);
        dialog::over(frost, card, Some(send(PhotoMessage::Cancel)))
    });
    opaque(dialog)
}

struct Cropper<'a> {
    draft: &'a Draft,
    cut: Cut,
    /// Só para ver.
    is_sample: bool,
}

/// O canal que vai ter a imagem.
#[derive(Clone)]
pub struct Channel {
    pub name: String,
    pub is_voice: bool,
}

impl Channel {
    /// O nome sobre a sombra, como na lista, `scale` vezes maior.
    fn over<'a>(&self, scale: f32) -> Element<'a, Message> {
        let icon = self.is_voice.then(|| icon(Icon::Sound, 14.0 * scale, |c| c.secondary));
        let mark = if self.is_voice { "" } else { "# " };
        let name = text(format!("{mark}{}", shorten(&self.name, 20)));
        let name = name.size(13.0 * scale).font(fonts::MEDIUM).color(iced::Color::WHITE);
        let name = name.wrapping(text::Wrapping::None);
        let line = row![].push(icon).push(name).spacing(6.0 * scale).align_y(Center);
        let line = container(line).padding(Padding::from([4.0 * scale, 10.0 * scale]));
        line.width(Fill).align_bottom(Fill).style(theme::shade).into()
    }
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
        if self.is_sample {
            return None;
        }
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
        // Em volta de um sticker não há nada.
        if self.cut.zoom < 100 && self.cut.shape != Shape::Sticker {
            let whole = Rectangle::with_size(bounds.size());
            frame.draw_image(whole, &self.draft.backdrop);
        }
        frame.draw_image(self.cut.place(self.draft.size, bounds.width), &self.draft.handle);
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(&self, drag: &Self::State, bounds: Rectangle, at: Cursor) -> Interaction {
        match drag {
            _ if self.is_sample => Interaction::default(),
            Some(_) => Interaction::Grabbing,
            None if at.is_over(bounds) => Interaction::Grab,
            None => Interaction::default(),
        }
    }
}

/// Os cantos na cor do quadro, por cima da imagem: ela parece redonda, como na lista.
struct Corners(f32);

impl canvas::Program<Message> for Corners {
    type State = ();

    fn draw(
        &self,
        (): &(),
        renderer: &Renderer,
        theme: &Theme,
        bounds: Rectangle,
        _: Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let shape = Path::new(|path| {
            path.rectangle(Point::ORIGIN, bounds.size());
            path.rounded_rectangle(Point::ORIGIN, bounds.size(), border::Radius::new(self.0));
        });
        let rule = canvas::fill::Rule::EvenOdd;
        let style = canvas::Style::Solid(theme::colors(theme).surface);
        frame.fill(&shape, canvas::Fill { style, rule });
        vec![frame.into_geometry()]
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
