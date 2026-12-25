//! O desenho de todas as barras de arrastar, com ranhuras na peça. A de volume tem uma marca fixa em
//! 100%.
//!
//! Quem atende o mouse é a barra do Iced. Aqui só se troca o desenho.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Renderer as _, Shell, renderer};
use iced::mouse::{self, Cursor, Interaction};
use iced::{Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, border};

use super::theme::{self, Pick};

pub const HEIGHT: f32 = 26.0;
/// Largura da peça, com a folga em volta. A barra do Iced precisa usar a mesma.
const HANDLE: f32 = 20.0;
/// O volume normal.
pub const USUAL: u16 = 100;

pub struct Grip<'a, Message> {
    bar: Element<'a, Message>,
    /// De 0 a 1.
    part: f32,
    /// Onde fica a marca do valor de sempre, se ela tiver uma.
    usual: Option<f32>,
    /// As cores dos dois lados da peça, no lugar da de sempre à esquerda.
    sides: Option<(Pick, Pick)>,
}

/// `bar` é a barra do Iced, com [`HEIGHT`] de altura.
pub fn grip<'a, Message>(bar: impl Into<Element<'a, Message>>, part: f32) -> Grip<'a, Message> {
    Grip { bar: bar.into(), part: part.clamp(0.0, 1.0), usual: None, sides: None }
}

impl<Message> Grip<'_, Message> {
    pub fn usual(self, part: f32) -> Self {
        Self { usual: Some(part), ..self }
    }

    pub fn sides(self, left: Pick, right: Pick) -> Self {
        Self { sides: Some((left, right)), ..self }
    }
}

/// Quanto da barra um volume ocupa.
pub fn part(percent: u16, limit: u16) -> f32 {
    f32::from(percent.min(limit)) / f32::from(limit.max(1))
}

/// Onde fica o meio da peça, a partir da esquerda.
fn center(width: f32, part: f32) -> f32 {
    (width - HANDLE).mul_add(part, HANDLE / 2.0)
}

impl<Message> Widget<Message, Theme, Renderer> for Grip<'_, Message> {
    fn tag(&self) -> tree::Tag {
        self.bar.as_widget().tag()
    }

    fn state(&self) -> tree::State {
        self.bar.as_widget().state()
    }

    fn children(&self) -> Vec<Tree> {
        self.bar.as_widget().children()
    }

    fn diff(&self, tree: &mut Tree) {
        self.bar.as_widget().diff(tree);
    }

    fn size(&self) -> Size<Length> {
        self.bar.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.bar.as_widget_mut().layout(tree, renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.bar.as_widget_mut().operate(tree, layout, renderer, operation);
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
        let bar = self.bar.as_widget_mut();
        bar.update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> Interaction {
        self.bar.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        _style: &renderer::Style,
        layout: Layout<'_>,
        cursor: Cursor,
        viewport: &Rectangle,
    ) {
        let (all, c) = (layout.bounds(), theme::colors(theme));
        // Arrastando, vale mesmo com o mouse já fora dela.
        let is_held = self.mouse_interaction(tree, layout, cursor, viewport, renderer)
            != mouse::Interaction::None;
        let accent = if is_held { c.accent_hover } else { c.accent };
        let top = all.y + (all.height - HEIGHT) / 2.0;
        let mut paint = |x: f32, y: f32, width: f32, height: f32, radius: f32, color: Color| {
            if width > 0.0 {
                let at = Point::new(all.x + x, top + y);
                let quad = renderer::Quad {
                    bounds: Rectangle::new(at, Size::new(width, height)),
                    border: border::rounded(radius),
                    ..renderer::Quad::default()
                };
                renderer.fill_quad(quad, color);
            }
        };
        let at = center(all.width, self.part);
        let (left, right) =
            self.sides.map_or((accent, None), |(left, right)| (left(c), Some(right(c))));
        paint(0.0, 7.5, all.width, 11.0, 5.5, c.rail);
        paint(1.5, 9.0, all.width - 3.0, 8.0, 4.0, c.inset);
        if let Some(right) = right {
            paint(at, 10.5, all.width - 3.0 - at, 5.0, 2.5, right);
        }
        if self.part > 0.0 {
            let full = self.part >= 1.0;
            let width = if full { all.width - 6.0 } else { at - 3.0 };
            paint(3.0, 10.5, width, 5.0, 2.5, left);
        }
        if let Some(part) = self.usual {
            let usual = center(all.width, part);
            if (usual - at).abs() > HANDLE / 2.0 {
                let color = if self.part > part { c.on_accent } else { c.secondary };
                paint(usual - 1.0, 6.0, 2.0, 14.0, 1.0, color);
            }
        }
        paint(at - 10.0, 1.0, HANDLE, 24.0, 7.0, c.surface);
        paint(at - 8.0, 3.0, 16.0, 20.0, 5.0, accent);
        for line in [-3.0, 0.0, 3.0] {
            paint(at + line - 0.75, 9.0, 1.5, 8.0, 0.75, c.on_accent);
        }
    }
}

impl<'a, Message: 'a> From<Grip<'a, Message>> for Element<'a, Message> {
    fn from(grip: Grip<'a, Message>) -> Self {
        Self::new(grip)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_handle_stays_inside_the_bar() {
        let center = |width, percent, limit| center(width, part(percent, limit));
        assert_eq!([0, 100, 200].map(|now| center(260.0, now, 200)), [10.0, 130.0, 250.0]);
        // Quem já estava em 250% e desligou o aumento.
        assert_eq!(center(260.0, 250, 200), 250.0);
        assert_eq!(center(260.0, 0, 0), 10.0);
    }
}
