//! O efeito em volta da foto. Ele passa das bordas dela sem ocupar lugar: nada em volta se mexe.

use iced::advanced::image::Renderer as _;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget};
use iced::advanced::{Clipboard, Renderer as _, Shell, image, renderer};
use iced::mouse::{Cursor, Interaction};
use iced::widget::image::Handle;
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme};

use crate::app::Message;
use crate::effect::RATIO;

/// A foto, com o efeito por cima e em volta dela, se houver.
pub fn halo<'a>(
    face: impl Into<Element<'a, Message>>,
    effect: Option<&Handle>,
) -> Element<'a, Message> {
    Element::new(Halo { face: face.into(), effect: effect.cloned(), is_front: false })
}

/// O que vem depois da foto e fica na frente do efeito dela.
pub fn front<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Halo { face: content.into(), effect: None, is_front: true })
}

struct Halo<'a> {
    face: Element<'a, Message>,
    effect: Option<Handle>,
    is_front: bool,
}

impl Widget<Message, Theme, Renderer> for Halo<'_> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.face)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.face));
    }

    fn size(&self) -> Size<Length> {
        self.face.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.face.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.face.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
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
        let child = &mut tree.children[0];
        self.face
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
        self.face.as_widget().mouse_interaction(child, layout, cursor, viewport, renderer)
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
        let face = self.face.as_widget();
        if self.is_front {
            return renderer.with_layer(*viewport, |renderer| {
                face.draw(child, renderer, theme, style, layout, cursor, viewport);
            });
        }
        face.draw(child, renderer, theme, style, layout, cursor, viewport);
        let Some(effect) = &self.effect else { return };
        let face = layout.bounds();
        let side = face.width.min(face.height) * RATIO;
        let whole = Rectangle {
            x: face.center_x() - side / 2.0,
            y: face.center_y() - side / 2.0,
            width: side,
            height: side,
        };
        let Some(seen) = whole.intersection(viewport) else { return };
        renderer.with_layer(seen, |renderer| {
            renderer.draw_image(image::Image::new(effect.clone()), whole, seen);
        });
    }
}
