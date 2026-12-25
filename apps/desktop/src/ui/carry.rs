//! Os canais de voz com quem está em cada um. Segurar uma pessoa e soltar em outro canal a leva.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Renderer as _, Shell, overlay, renderer};
use iced::mouse::{self, Button, Cursor, Interaction};
use iced::{
    Color, Element, Event, Fill, Length, Point, Rectangle, Renderer, Shrink, Size, Theme, Vector,
    border,
};
use nekoyobu_network::PublicKey;

use super::theme;
use crate::app::Message;

const GAP: f32 = 4.0;
/// Quem está no canal fica mais à direita que o nome dele.
const INDENT: f32 = 20.0;
/// Antes disto é um clique com a mão tremendo.
const DRAG: f32 = 5.0;

/// Um canal de voz.
pub struct Channel<'a> {
    pub id: i64,
    pub head: Element<'a, Message>,
    /// Quem está nele, e se dá para levar.
    pub people: Vec<(PublicKey, bool, Element<'a, Message>)>,
}

/// O que há na lista: um canal de voz, ou outra coisa, que não recebe ninguém.
pub enum Row<'a> {
    Voice(Channel<'a>),
    Other(Element<'a, Message>),
}

pub struct Carry<'a> {
    /// `None` no que não é um canal de voz.
    channels: Vec<Option<i64>>,
    /// De que canal é cada peça, e quem ela leva.
    pieces: Vec<(usize, Option<PublicKey>)>,
    elements: Vec<Element<'a, Message>>,
    on_drop: Box<dyn Fn(PublicKey, i64) -> Message + 'a>,
}

impl<'a> Carry<'a> {
    pub fn new(
        rows: impl IntoIterator<Item = Row<'a>>,
        on_drop: impl Fn(PublicKey, i64) -> Message + 'a,
    ) -> Self {
        let (mut ids, mut pieces, mut elements) = (Vec::new(), Vec::new(), Vec::new());
        for (index, row) in rows.into_iter().enumerate() {
            let channel = match row {
                Row::Voice(channel) => channel,
                Row::Other(element) => {
                    ids.push(None);
                    pieces.push((index, None));
                    elements.push(element);
                    continue;
                }
            };
            ids.push(Some(channel.id));
            pieces.push((index, None));
            elements.push(channel.head);
            for (key, can_go, person) in channel.people {
                pieces.push((index, can_go.then_some(key)));
                elements.push(person);
            }
        }
        Self { channels: ids, pieces, elements, on_drop: Box::new(on_drop) }
    }

    /// Em que canal está este ponto, e o espaço dele.
    fn under(&self, layout: Layout<'_>, at: Point) -> Option<(usize, Rectangle)> {
        let all = self.pieces.iter().zip(layout.children());
        let mut areas: Vec<Option<Rectangle>> = vec![None; self.channels.len()];
        for ((channel, _), layout) in all {
            let piece = layout.bounds();
            let area = &mut areas[*channel];
            *area = Some(area.map_or(piece, |area| area.union(&piece)));
        }
        let mut found = areas.into_iter().enumerate().filter_map(|(index, it)| Some((index, it?)));
        let is_near = |area: &Rectangle| area.expand(GAP / 2.0).contains(at);
        found.find(|(_, area)| is_near(area))
    }

    /// Para onde a pessoa na mão iria.
    fn target(&self, layout: Layout<'_>, held: usize, at: Point) -> Option<(usize, Rectangle)> {
        self.under(layout, at).filter(|(channel, _)| {
            *channel != self.pieces[held].0 && self.channels[*channel].is_some()
        })
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Grab {
    /// Qual peça, onde o mouse apertou, e se já andou.
    held: Option<(usize, Point, bool)>,
}

impl Widget<Message, Theme, Renderer> for Carry<'_> {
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
            // Alguém entrou ou saiu: quem estava na mão pode ser outro.
            tree.state.downcast_mut::<Grab>().held = None;
        }
        tree.diff_children(&self.elements);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Fill, Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let width = limits.max().width;
        let mut y = 0.0;
        let (mut last, mut rest) = (0, GAP);
        let all = self.elements.iter_mut().zip(&mut tree.children).enumerate();
        let children = all.map(|(index, (element, tree))| {
            let is_head = index == 0 || self.pieces[index - 1].0 != self.pieces[index].0;
            // Depois de quem está em um canal, um respiro até o seguinte.
            if is_head && index > 0 && index - last > 1 {
                y += rest;
            }
            if is_head {
                last = index;
            }
            let x = if is_head { 0.0 } else { INDENT };
            let most = Size::new((width - x).max(0.0), f32::INFINITY);
            let limits = layout::Limits::new(Size::ZERO, most);
            let node = element.as_widget_mut().layout(tree, renderer, &limits);
            let node = node.move_to(Point::new(x, y));
            // Recolhida, a pessoa não ocupa nem o espaço em volta.
            rest = if is_head { GAP } else { GAP.min(node.size().height) };
            y += node.size().height + rest;
            node
        });
        let children: Vec<_> = children.collect();
        layout::Node::with_children(Size::new(width, (y - rest).max(0.0)), children)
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
        let held = tree.state.downcast_ref::<Grab>().held;
        // Com alguém na mão, o mouse não clica em nada. Soltar longe do botão o deixa como estava.
        let is_carrying = held.is_some_and(|(.., is_moving)| is_moving);
        let is_mouse = matches!(event, Event::Mouse(_));
        let theirs = if is_carrying && is_mouse { Cursor::Unavailable } else { cursor };
        for ((element, tree), layout) in
            self.elements.iter_mut().zip(&mut tree.children).zip(layout.children())
        {
            let child = element.as_widget_mut();
            child.update(tree, event, layout, theirs, renderer, clipboard, shell, viewport);
        }
        let state = tree.state.downcast_mut::<Grab>();
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(Button::Left)) => {
                let Some(at) = cursor.position_over(layout.bounds()) else { return };
                let mut all = self.pieces.iter().zip(layout.children()).enumerate();
                let found = all.find(|(_, (_, layout))| layout.bounds().contains(at));
                state.held = found
                    .filter(|(_, ((_, key), _))| key.is_some())
                    .map(|(index, _)| (index, at, false));
            }
            Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                let Some(at) = cursor.land().position() else { return };
                if let Some((_, from, is_moving)) = &mut state.held {
                    *is_moving |= from.distance(at) > DRAG;
                    shell.request_redraw();
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(Button::Left)) => {
                let Some((held, _, true)) = state.held.take() else { return };
                let to = cursor.land().position().and_then(|at| self.target(layout, held, at));
                let to = to.and_then(|(channel, _)| self.channels[channel]);
                if let (Some(id), Some(key)) = (to, self.pieces[held].1) {
                    shell.publish((self.on_drop)(key, id));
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
        if let Some((.., true)) = tree.state.downcast_ref::<Grab>().held {
            return Interaction::Grabbing;
        }
        let children = self.elements.iter().zip(&tree.children).zip(layout.children());
        let all = children.map(|((element, tree), layout)| {
            element.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer)
        });
        all.max().unwrap_or_default()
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
        let held = tree.state.downcast_ref::<Grab>().held.filter(|(.., is_moving)| *is_moving);
        let held = held.zip(cursor.land().position());
        let theirs = if held.is_some() { Cursor::Unavailable } else { cursor };
        let children = self.elements.iter().zip(&tree.children).zip(layout.children());
        for (index, ((element, tree), layout)) in children.enumerate() {
            if held.is_none_or(|((held, ..), _)| held != index) {
                let child = element.as_widget();
                child.draw(tree, renderer, theme, style, layout, theirs, viewport);
            }
        }
        let Some(((index, from, _), at)) = held else { return };
        let Some(place) = layout.children().nth(index) else { return };
        let framed = |bounds, color| renderer::Quad {
            bounds,
            border: border::rounded(theme::RADIUS).width(theme::EDGE).color(color),
            ..renderer::Quad::default()
        };
        renderer.with_layer(*viewport, |renderer| {
            renderer.fill_quad(framed(place.bounds(), c.edge), c.inset);
            if let Some((_, area)) = self.target(layout, index, at) {
                renderer.fill_quad(framed(area, c.accent), Color::TRANSPARENT);
            }
        });
        let moved: Vector = at - from;
        renderer.with_layer(*viewport, |renderer| {
            renderer.with_translation(moved, |renderer| {
                renderer.fill_quad(framed(place.bounds(), c.strong_edge), c.elevated);
            });
        });
        // Outra camada: as letras saem depois dos fundos da mesma.
        renderer.with_layer(*viewport, |renderer| {
            renderer.with_translation(moved, |renderer| {
                let (child, tree) = (self.elements[index].as_widget(), &tree.children[index]);
                child.draw(tree, renderer, theme, style, place, theirs, viewport);
            });
        });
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

impl<'a> From<Carry<'a>> for Element<'a, Message> {
    fn from(carry: Carry<'a>) -> Self {
        Self::new(carry)
    }
}
