//! Telas, câmeras e pessoas lado a lado. Arrastar troca duas de lugar, o canto muda o tamanho,
//! clicar destaca e o botão direito abre as opções.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Renderer as _, Shell, overlay, renderer};
use iced::mouse::{self, Button, Cursor, Interaction};
use iced::{
    Color, Element, Event, Fill, Length, Point, Rectangle, Renderer, Size, Theme, Vector, border,
};

use super::menu::{Menu, Target};
use super::stage::{Owner, StageMessage};
use super::theme;
use crate::app::Message;

pub const GAP: f32 = 12.0;
/// Nome e qualidade embaixo de cada imagem.
pub const FOOTER: f32 = 34.0;
const SHAPE: f32 = 9.0 / 16.0;
/// Quanto uma pode ser maior ou menor que as outras.
pub const SIZES: (f32, f32) = (0.4, 4.0);
/// Antes disto é um clique com a mão tremendo.
const DRAG: f32 = 6.0;
/// Canto que muda o tamanho.
const GRIP: f32 = 22.0;

pub struct Mosaic<'a> {
    /// De quem é, e o tamanho em relação às outras.
    items: Vec<(Owner, f32)>,
    elements: Vec<Element<'a, Message>>,
    /// Uma só, ocupando tudo.
    focused: bool,
}

impl<'a> Mosaic<'a> {
    pub fn new(tiles: impl IntoIterator<Item = (Owner, f32, Element<'a, Message>)>) -> Self {
        let (items, elements) =
            tiles.into_iter().map(|(owner, size, view)| ((owner, size), view)).unzip();
        Self { items, elements, focused: false }
    }

    pub fn focused(owner: Owner, view: Element<'a, Message>) -> Self {
        Self { items: vec![(owner, 1.0)], elements: vec![view], focused: true }
    }

    fn places(&self, area: Size) -> Vec<Rectangle> {
        if self.focused {
            return vec![Rectangle::with_size(area)];
        }
        let sizes: Vec<_> = self.items.iter().map(|(_, size)| *size).collect();
        arrange(&sizes, area)
    }

    /// Sozinha não há com o que comparar o tamanho.
    fn has_grips(&self) -> bool {
        !self.focused && self.items.len() > 1
    }
}

fn tile(width: f32) -> Size {
    Size::new(width.floor(), (width * SHAPE).floor() + FOOTER)
}

/// Em fileiras, da esquerda para a direita. Com `turned`, em colunas, de cima para baixo.
/// `None` se não couber.
fn flow(sizes: &[f32], unit: f32, area: Size, turned: bool) -> Option<Vec<Rectangle>> {
    let turn = |size: Size| if turned { Size::new(size.height, size.width) } else { size };
    let area = turn(area);
    let tiles: Vec<_> = sizes.iter().map(|size| turn(tile(size * unit))).collect();
    // Cada fileira: onde começa, quantas tem, a largura e a altura.
    let mut rows: Vec<(usize, usize, f32, f32)> = Vec::new();
    for (index, tile) in tiles.iter().enumerate() {
        match rows.last_mut() {
            Some((_, count, width, height)) if *width + GAP + tile.width <= area.width => {
                *count += 1;
                *width += GAP + tile.width;
                *height = height.max(tile.height);
            }
            _ => rows.push((index, 1, tile.width, tile.height)),
        }
    }
    #[allow(clippy::cast_precision_loss)]
    let gaps = GAP * rows.len().saturating_sub(1) as f32;
    let height: f32 = rows.iter().map(|(.., height)| height).sum::<f32>() + gaps;
    if height > area.height || rows.iter().any(|(_, _, width, _)| *width > area.width) {
        return None;
    }
    let mut places = Vec::with_capacity(sizes.len());
    let mut y = (area.height - height) / 2.0;
    for (start, count, width, tallest) in rows {
        let mut x = (area.width - width) / 2.0;
        for tile in &tiles[start..start + count] {
            let at = Point::new(x.floor(), (y + (tallest - tile.height) / 2.0).floor());
            let at = if turned { Point::new(at.y, at.x) } else { at };
            places.push(Rectangle::new(at, turn(*tile)));
            x += tile.width + GAP;
        }
        y += tallest + GAP;
    }
    Some(places)
}

/// Onde fica cada uma, no maior tamanho que deixa todas à vista.
pub fn arrange(sizes: &[f32], area: Size) -> Vec<Rectangle> {
    let largest = sizes.iter().copied().fold(SIZES.0, f32::max);
    let mut unit = area.width.min((area.height - FOOTER).max(1.0) / SHAPE) / largest;
    while unit > 1.0 {
        // Uma grande com várias pequenas ao lado só cabe bem em colunas.
        if let Some(places) =
            flow(sizes, unit, area, false).or_else(|| flow(sizes, unit, area, true))
        {
            return places;
        }
        unit *= 0.98;
    }
    // A janela não tem altura nem para os nomes.
    vec![Rectangle::with_size(Size::ZERO); sizes.len()]
}

/// O que o mouse está fazendo.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
enum Grab {
    #[default]
    None,
    /// Apertou nesta, sem andar.
    Pressed(usize, Point),
    Dragging(usize, Point),
    /// Pelo canto: a largura e o tamanho de quando começou.
    Resizing {
        index: usize,
        left: f32,
        width: f32,
        size: f32,
    },
}

fn grip(bounds: Rectangle) -> Rectangle {
    let at = Point::new(bounds.x + bounds.width - GRIP, bounds.y + bounds.height - GRIP);
    Rectangle::new(at, Size::new(GRIP, GRIP))
}

fn under(layout: Layout<'_>, at: Point) -> Option<(usize, Rectangle)> {
    layout.children().map(|child| child.bounds()).enumerate().find(|(_, it)| it.contains(at))
}

impl Widget<Message, Theme, Renderer> for Mosaic<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Grab>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Grab::default())
    }

    fn children(&self) -> Vec<Tree> {
        self.elements.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        if tree.children.len() != self.elements.len() {
            // Alguém chegou ou saiu: o que estava na mão pode ser outra.
            *tree.state.downcast_mut::<Grab>() = Grab::None;
        }
        tree.diff_children(&self.elements);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Fill, Fill)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let area = limits.max();
        let places = self.places(area);
        let children = self.elements.iter_mut().zip(&mut tree.children).zip(places);
        let children = children.map(|((element, tree), place)| {
            let limits = layout::Limits::new(place.size(), place.size());
            element.as_widget_mut().layout(tree, renderer, &limits).move_to(place.position())
        });
        layout::Node::with_children(area, children.collect())
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        for ((element, tree), layout) in
            self.elements.iter_mut().zip(&mut tree.children).zip(layout.children())
        {
            element.as_widget_mut().operate(tree, layout, renderer, operation);
        }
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
        for ((element, tree), layout) in
            self.elements.iter_mut().zip(&mut tree.children).zip(layout.children())
        {
            let child = element.as_widget_mut();
            child.update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
        }
        // Um botão dentro dela já atendeu.
        if shell.is_event_captured() {
            return;
        }
        let state = tree.state.downcast_mut::<Grab>();
        let send = Message::Stage;
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(button)) => {
                let Some(at) = cursor.position() else { return };
                let Some((index, bounds)) = under(layout, at) else { return };
                let (owner, size) = self.items[index];
                match button {
                    Button::Left if self.has_grips() && grip(bounds).contains(at) => {
                        let (left, width) = (bounds.x, at.x - bounds.x);
                        *state = Grab::Resizing { index, left, width, size };
                    }
                    Button::Left => *state = Grab::Pressed(index, at),
                    // Sobre mim, sem imagem, não há o que escolher.
                    Button::Right if owner != Owner::Person(None) => {
                        let target = Target::of(owner);
                        shell.publish(Message::Menu(Some(Menu { target, at: Some(at) })));
                    }
                    _ => return,
                }
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let Some(at) = cursor.position() else { return };
                match *state {
                    Grab::None => {
                        // A borda acende na que está embaixo do mouse.
                        shell.request_redraw();
                    }
                    Grab::Pressed(index, from) => {
                        if self.items.len() > 1 && !self.focused && from.distance(at) > DRAG {
                            *state = Grab::Dragging(index, from);
                            shell.request_redraw();
                        }
                    }
                    Grab::Dragging(..) => shell.request_redraw(),
                    Grab::Resizing { index, left, width, size } => {
                        let wanted = size * ((at.x - left) / width.max(1.0));
                        let wanted = wanted.clamp(SIZES.0, SIZES.1);
                        let (owner, now) = self.items[index];
                        if (wanted / now - 1.0).abs() > 0.01 {
                            shell.publish(send(StageMessage::Size(owner, wanted)));
                        }
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(Button::Left)) => {
                let before = std::mem::take(state);
                let owner = |index: usize| self.items[index].0;
                match before {
                    Grab::None => return,
                    Grab::Pressed(index, _) => {
                        let other = if self.focused { None } else { Some(owner(index)) };
                        // Uma pessoa sem imagem não tem o que ampliar.
                        if !matches!(other, Some(Owner::Person(_))) {
                            shell.publish(send(StageMessage::Focus(other)));
                        }
                    }
                    Grab::Dragging(index, _) => {
                        let over = cursor.position().and_then(|at| under(layout, at));
                        if let Some((other, _)) = over.filter(|(other, _)| *other != index) {
                            shell.publish(send(StageMessage::Swap(owner(index), owner(other))));
                        }
                    }
                    Grab::Resizing { .. } => {}
                }
                shell.capture_event();
                shell.request_redraw();
            }
            _ => {}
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
        match tree.state.downcast_ref::<Grab>() {
            Grab::Dragging(..) => return Interaction::Grabbing,
            Grab::Resizing { .. } => return Interaction::ResizingDiagonallyDown,
            Grab::None | Grab::Pressed(..) => {}
        }
        let Some((index, bounds)) = cursor.position().and_then(|at| under(layout, at)) else {
            return Interaction::None;
        };
        if self.has_grips() && cursor.is_over(grip(bounds)) {
            return Interaction::ResizingDiagonallyDown;
        }
        let Some(layout) = layout.children().nth(index) else { return Interaction::None };
        let child = self.elements[index].as_widget();
        let inner =
            child.mouse_interaction(&tree.children[index], layout, cursor, viewport, renderer);
        match (inner, self.items[index].0) {
            (Interaction::None, Owner::Person(_)) => Interaction::None,
            (Interaction::None, _) => Interaction::Pointer,
            (inner, _) => inner,
        }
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
        let c = theme::colors(theme);
        let state = *tree.state.downcast_ref::<Grab>();
        let over = cursor.position().and_then(|at| under(layout, at)).map(|(index, _)| index);
        let (held, moved) = match (state, cursor.position()) {
            (Grab::Dragging(index, from), Some(at)) => (Some(index), at - from),
            _ => (None, Vector::ZERO),
        };
        let lit = match state {
            Grab::Resizing { index, .. } => Some(index),
            _ => over,
        };
        for (index, layout) in layout.children().enumerate() {
            let bounds = layout.bounds();
            if held == Some(index) {
                // O lugar que ela deixou.
                let border = border::rounded(theme::RADIUS).width(2).color(c.edge);
                let quad = renderer::Quad { bounds, border, ..renderer::Quad::default() };
                renderer.fill_quad(quad, c.subtle);
                continue;
            }
            let child = self.elements[index].as_widget();
            child.draw(&tree.children[index], renderer, theme, style, layout, cursor, viewport);
            if lit != Some(index) || self.focused {
                continue;
            }
            // Por cima da imagem, que cobre o que vem antes dela.
            renderer.with_layer(bounds, |renderer| {
                let border = border::rounded(theme::RADIUS).width(2).color(c.accent);
                let quad = renderer::Quad { bounds, border, ..renderer::Quad::default() };
                renderer.fill_quad(quad, Color::TRANSPARENT);
                if held.is_none() && self.has_grips() {
                    // Dois traços no canto dizem que dá para puxar.
                    let (x, y) = (bounds.x + bounds.width - 8.0, bounds.y + bounds.height - 8.0);
                    for (width, height) in [(11.0, 3.0), (3.0, 11.0)] {
                        let at = Point::new(x - width, y - height);
                        let bounds = Rectangle::new(at, Size::new(width, height));
                        let border = border::rounded(1.5);
                        let quad = renderer::Quad { bounds, border, ..renderer::Quad::default() };
                        renderer.fill_quad(quad, c.accent);
                    }
                }
            });
        }
        if let Some((index, layout)) =
            held.and_then(|index| Some((index, layout.children().nth(index)?)))
        {
            renderer.with_layer(*viewport, |renderer| {
                renderer.with_translation(moved, |renderer| {
                    let child = self.elements[index].as_widget();
                    let tree = &tree.children[index];
                    child.draw(tree, renderer, theme, style, layout, Cursor::Unavailable, viewport);
                });
            });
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
        overlay::from_children(&mut self.elements, tree, layout, renderer, viewport, translation)
    }
}

impl<'a> From<Mosaic<'a>> for Element<'a, Message> {
    fn from(mosaic: Mosaic<'a>) -> Self {
        Self::new(mosaic)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overlap(a: &Rectangle, b: &Rectangle) -> bool {
        a.intersection(b).is_some_and(|both| both.width > 0.5 && both.height > 0.5)
    }

    #[test]
    fn everything_stays_in_sight_in_any_size() {
        for area in [Size::new(808.0, 190.0), Size::new(808.0, 260.0), Size::new(1248.0, 620.0)] {
            for count in 1..=18_usize {
                for odd in [1.0, 0.4, 2.5, 4.0] {
                    let mut sizes = vec![1.0; count];
                    sizes[count / 2] = odd;
                    let places = arrange(&sizes, area);
                    assert_eq!(places.len(), count);
                    for (index, place) in places.iter().enumerate() {
                        let is_inside = place.x >= 0.0
                            && place.y >= 0.0
                            && place.x + place.width <= area.width + 0.5
                            && place.y + place.height <= area.height + 0.5;
                        assert!(is_inside && place.width > 8.0, "{count} {odd} {area:?} {place:?}");
                        assert!(!places[..index].iter().any(|other| overlap(place, other)));
                    }
                }
            }
        }
    }

    #[test]
    fn a_big_one_leaves_the_small_ones_beside_it() {
        let area = Size::new(1248.0, 620.0);
        let places = arrange(&[3.0, 1.0, 1.0, 1.0], area);
        assert!(places[0].width > 800.0, "{places:?}");
        assert!(places[1..].iter().all(|place| place.x > places[0].x + places[0].width));
        assert!(places[0].width / places[1].width > 2.9);
    }
}
