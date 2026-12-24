//! Telas, câmeras e pessoas lado a lado. Arrastar troca duas de lugar, as bordas mudam o tamanho,
//! clicar destaca, crescendo do lugar em que está, e o botão direito abre as opções.

use std::time::Instant;

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Renderer as _, Shell, overlay, renderer};
use iced::mouse::{self, Button, Cursor, Interaction};
use iced::{
    Color, Element, Event, Fill, Length, Point, Rectangle, Renderer, Size, Theme, Vector, border,
    window,
};

use bandolargo_network::{Feed, PeerId};

use super::menu::{Menu, Target};
use super::motion::{self, SCREEN, progress_at};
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
/// Quanto a borda pega para dentro e para fora, e o tamanho dos cantos.
const EDGE: f32 = 6.0;
const CORNER: f32 = 22.0;
/// Espaço em volta de tudo, por onde a borda também pega.
const MARGIN: Size = Size::new(16.0, 12.0);
/// O mesmo, para a que está em destaque, sozinha.
const ALONE: Size = Size::new(12.0, 8.0);

pub struct Mosaic<'a> {
    /// De quem é, e o tamanho em relação às outras.
    items: Vec<(Owner, f32)>,
    /// As mesmas e, se houver, a faixa com as pessoas, embaixo.
    elements: Vec<Element<'a, Message>>,
    /// A que está em destaque, ocupando tudo.
    focus: Option<usize>,
    /// As telas a que não assisto: um clique começa.
    unseen: Vec<PeerId>,
}

impl<'a> Mosaic<'a> {
    pub fn new(
        tiles: impl IntoIterator<Item = (Owner, f32, Element<'a, Message>)>,
        strip: Option<Element<'a, Message>>,
        focus: Option<Owner>,
    ) -> Self {
        let (items, mut elements): (Vec<_>, Vec<_>) =
            tiles.into_iter().map(|(owner, size, view)| ((owner, size), view)).unzip();
        elements.extend(strip);
        let focus = items.iter().position(|(owner, _)| Some(*owner) == focus);
        Self { items, elements, focus, unseen: Vec::new() }
    }

    pub fn unseen(mut self, unseen: Vec<PeerId>) -> Self {
        self.unseen = unseen;
        self
    }

    /// Com uma em destaque, só ela responde.
    fn answers(&self, index: usize) -> bool {
        self.focus.is_none_or(|focus| focus == index)
    }

    /// A que está embaixo do mouse. A faixa das pessoas não conta.
    fn under(&self, layout: Layout<'_>, at: Point) -> Option<(usize, Rectangle)> {
        let all = layout.children().map(|child| child.bounds()).enumerate().take(self.items.len());
        all.filter(|(index, _)| self.answers(*index)).find(|(_, it)| it.contains(at))
    }

    fn places(&self, area: Size) -> Vec<Rectangle> {
        let sizes: Vec<_> = self.items.iter().map(|(_, size)| *size).collect();
        let inside = Size::new(area.width - 2.0 * MARGIN.width, area.height - 2.0 * MARGIN.height);
        let mut places = arrange(&sizes, inside);
        for place in &mut places {
            *place = *place + Vector::new(MARGIN.width, MARGIN.height);
        }
        places
    }

    /// A borda embaixo do mouse, e de quem é.
    fn edge(&self, layout: Layout<'_>, at: Point) -> Option<(usize, Rectangle, Edge)> {
        if self.focus.is_some() {
            return None;
        }
        let all = layout.children().map(|child| child.bounds()).enumerate().take(self.items.len());
        all.filter_map(|(index, bounds)| Some((index, bounds, Edge::at(bounds, at)?))).next()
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
    // Todas menores que o normal ficam menores de verdade, mesmo sobrando espaço.
    let largest = sizes.iter().copied().fold(1.0, f32::max);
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
    /// Pela borda: a distância do meio dela e o tamanho de quando começou.
    Resizing {
        index: usize,
        edge: Edge,
        middle: Point,
        start: Point,
        size: f32,
    },
}

/// Lados que o mouse pega: -1, 0 ou 1 na horizontal, e 0 ou 1 na vertical.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Edge(i8, i8);

impl Edge {
    fn at(bounds: Rectangle, at: Point) -> Option<Self> {
        if at.y < bounds.y || !bounds.expand(EDGE).contains(at) {
            return None;
        }
        let side = |at: f32, start: f32, length: f32, reach: f32| {
            if at < start + reach {
                -1
            } else if at > start + length - reach {
                1
            } else {
                0
            }
        };
        let sides = |reach| {
            let x = side(at.x, bounds.x, bounds.width, reach);
            // A de cima não pega: fica encostada na barra do topo, que move a janela.
            Self(x, side(at.y, bounds.y, bounds.height, reach).max(0))
        };
        // Perto do canto, basta estar em uma das duas bordas.
        let (thin, wide) = (sides(EDGE), sides(CORNER));
        // O de baixo à direita tem a marca, e pega inteiro.
        if wide == Self(1, 1) || (thin != Self(0, 0) && wide.0 != 0 && wide.1 != 0) {
            return Some(wide);
        }
        (thin != Self(0, 0)).then_some(thin)
    }

    const fn interaction(self) -> Interaction {
        match (self.0, self.1) {
            (_, 0) => Interaction::ResizingHorizontally,
            (0, _) => Interaction::ResizingVertically,
            (x, y) if x == y => Interaction::ResizingDiagonallyDown,
            _ => Interaction::ResizingDiagonallyUp,
        }
    }

    /// Quantas vezes maior, levando a borda de `start` até `at`.
    fn growth(self, middle: Point, start: Point, at: Point) -> f32 {
        let along = |at: Point| {
            let x = (at.x - middle.x) * f32::from(self.0);
            let y = (at.y - middle.y) * f32::from(self.1);
            x + y
        };
        along(at) / along(start).max(1.0)
    }
}

/// O caminho de uma entre o lugar dela no mosaico e o destaque.
#[derive(Debug, Clone, Copy, Default)]
struct State {
    grab: Grab,
    /// Em destaque agora.
    focus: Option<Owner>,
    /// A que cresce ou volta.
    moving: Option<Owner>,
    /// Enquanto anda, desde quando e de onde.
    since: Option<Instant>,
    start: f32,
    /// 0 no mosaico, 1 em destaque.
    amount: f32,
}

impl State {
    fn new(focus: Option<Owner>) -> Self {
        let amount = if focus.is_some() { 1.0 } else { 0.0 };
        Self { focus, moving: focus, amount, ..Self::default() }
    }

    const fn end(&self) -> f32 {
        if self.focus.is_some() { 1.0 } else { 0.0 }
    }

    /// Mudou no meio do caminho: continua de onde está.
    fn turn(&mut self, focus: Option<Owner>) {
        if self.focus == focus {
            return;
        }
        self.start = if focus.is_some() && self.moving != focus { 0.0 } else { self.amount };
        self.moving = focus.or(self.moving);
        (self.focus, self.amount) = (focus, self.start);
        self.since = Some(Instant::now());
        if !motion::is_on() {
            (self.since, self.amount) = (None, self.end());
        }
    }

    /// Anda até `now`. Verdadeiro se algo saiu do lugar.
    fn advance(&mut self, now: Instant) -> bool {
        let Some(since) = self.since else { return false };
        let done = progress_at(since, now, SCREEN);
        let amount = self.start + (self.end() - self.start) * done;
        if done >= 1.0 {
            self.since = None;
        }
        (std::mem::replace(&mut self.amount, amount) - amount).abs() > f32::EPSILON
    }
}

/// Entre dois lugares.
fn between(from: Rectangle, to: Rectangle, amount: f32) -> Rectangle {
    let mix = |from: f32, to: f32| from + (to - from) * amount;
    Rectangle {
        x: mix(from.x, to.x),
        y: mix(from.y, to.y),
        width: mix(from.width, to.width),
        height: mix(from.height, to.height),
    }
}

impl Widget<Message, Theme, Renderer> for Mosaic<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State::new(self.focus.map(|index| self.items[index].0)))
    }

    fn children(&self) -> Vec<Tree> {
        self.elements.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        let state = tree.state.downcast_mut::<State>();
        if tree.children.len() != self.elements.len() {
            // Alguém chegou ou saiu: o que estava na mão pode ser outra.
            state.grab = Grab::None;
        }
        state.turn(self.focus.map(|index| self.items[index].0));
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
        let count = self.items.len();
        let strip = self.elements.get_mut(count).zip(tree.children.get_mut(count));
        let strip = strip.map(|(element, tree)| {
            let limits = layout::Limits::new(Size::ZERO, area);
            let node = element.as_widget_mut().layout(tree, renderer, &limits);
            let y = area.height - node.size().height;
            node.move_to(Point::new(0.0, y))
        });
        let taken = strip.as_ref().map_or(0.0, |strip| strip.size().height);
        let mut places = self.places(Size::new(area.width, (area.height - taken).max(0.0)));
        let state = tree.state.downcast_ref::<State>();
        let moving = self.items.iter().position(|(owner, _)| Some(*owner) == state.moving);
        if let Some(place) = moving.map(|index| &mut places[index]) {
            let size = Size::new(area.width - 2.0 * ALONE.width, area.height - 2.0 * ALONE.height);
            let size = Size::new(size.width.max(0.0), size.height.max(0.0));
            let whole = Rectangle::new(Point::new(ALONE.width, ALONE.height), size);
            *place = between(*place, whole, state.amount);
        }
        let children = self.elements.iter_mut().zip(&mut tree.children).zip(places);
        let children = children.map(|((element, tree), place)| {
            let limits = layout::Limits::new(place.size(), place.size());
            element.as_widget_mut().layout(tree, renderer, &limits).move_to(place.position())
        });
        layout::Node::with_children(area, children.chain(strip).collect())
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let focus = self.focus;
        let children = self.elements.iter_mut().zip(&mut tree.children).zip(layout.children());
        for (index, ((element, tree), layout)) in children.enumerate() {
            if focus.is_none_or(|focus| focus == index) {
                element.as_widget_mut().operate(tree, layout, renderer, operation);
            }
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
        if let Event::Window(window::Event::RedrawRequested(now)) = event {
            let state = tree.state.downcast_mut::<State>();
            if state.advance(*now) {
                shell.invalidate_layout();
            }
            if state.since.is_some() {
                shell.request_redraw();
            }
        }
        let focus = self.focus;
        let children = self.elements.iter_mut().zip(&mut tree.children).zip(layout.children());
        for (index, ((element, tree), layout)) in children.enumerate() {
            if focus.is_none_or(|focus| focus == index) {
                let child = element.as_widget_mut();
                child.update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
            }
        }
        // Um botão dentro dela já atendeu.
        if shell.is_event_captured() {
            return;
        }
        let state = &mut tree.state.downcast_mut::<State>().grab;
        let send = Message::Stage;
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(button)) => {
                let Some(at) = cursor.position() else { return };
                if *button == Button::Left
                    && let Some((index, bounds, edge)) = self.edge(layout, at)
                {
                    let (middle, size) = (bounds.center(), self.items[index].1);
                    *state = Grab::Resizing { index, edge, middle, start: at, size };
                    shell.capture_event();
                    return;
                }
                let Some((index, _)) = self.under(layout, at) else { return };
                let owner = self.items[index].0;
                match button {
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
                        if self.items.len() > 1 && self.focus.is_none() && from.distance(at) > DRAG
                        {
                            *state = Grab::Dragging(index, from);
                            shell.request_redraw();
                        }
                    }
                    Grab::Dragging(..) => shell.request_redraw(),
                    Grab::Resizing { index, edge, middle, start, size } => {
                        let wanted = size * edge.growth(middle, start, at);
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
                        shell.publish(send(match owner(index) {
                            Owner::Peer(id) if self.unseen.contains(&id) => {
                                StageMessage::Watch(Feed::Screen, id, true)
                            }
                            _ if self.focus.is_some() => StageMessage::Focus(None),
                            // Uma pessoa sem imagem não tem o que ampliar: abre o perfil dela.
                            Owner::Person(id) => StageMessage::Who(id),
                            other => StageMessage::Focus(Some(other)),
                        }));
                    }
                    Grab::Dragging(index, _) => {
                        let over = cursor.position().and_then(|at| self.under(layout, at));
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
        match &tree.state.downcast_ref::<State>().grab {
            Grab::Dragging(..) => return Interaction::Grabbing,
            Grab::Resizing { edge, .. } => return edge.interaction(),
            Grab::None | Grab::Pressed(..) => {}
        }
        let Some(at) = cursor.position() else { return Interaction::None };
        if let Some((_, _, edge)) = self.edge(layout, at) {
            return edge.interaction();
        }
        let strip = || layout.children().nth(self.items.len()).map(|it| it.bounds());
        let strip = || Some((self.items.len(), strip().filter(|it| it.contains(at))?));
        let found = self.under(layout, at).or_else(|| strip().filter(|_| self.focus.is_none()));
        let Some((index, _)) = found else { return Interaction::None };
        let Some(layout) = layout.children().nth(index) else { return Interaction::None };
        let child = self.elements[index].as_widget();
        let inner =
            child.mouse_interaction(&tree.children[index], layout, cursor, viewport, renderer);
        match (inner, self.items.get(index)) {
            (Interaction::None, None) => Interaction::None,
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
        let State { grab: state, moving, amount, .. } = *tree.state.downcast_ref::<State>();
        let moving = self.items.iter().position(|(owner, _)| Some(*owner) == moving);
        // A que cresce passa por cima das outras, que somem.
        let rising = moving.filter(|_| amount > 0.0);
        let rise = |renderer: &mut Renderer| {
            let child = rising.and_then(|index| Some((index, layout.children().nth(index)?)));
            let Some((index, place)) = child else { return };
            renderer.with_layer(layout.bounds(), |renderer| {
                let child = self.elements[index].as_widget();
                child.draw(&tree.children[index], renderer, theme, style, place, cursor, viewport);
            });
        };
        if rising.is_some() && amount >= 1.0 {
            return rise(renderer);
        }
        let over = cursor.position().and_then(|at| {
            let edge = self.edge(layout, at).map(|(index, ..)| index);
            edge.or_else(|| self.under(layout, at).map(|(index, _)| index))
        });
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
            if rising == Some(index) {
                continue;
            }
            if held == Some(index) {
                // O lugar que ela deixou.
                let border = border::rounded(theme::RADIUS).width(2).color(c.edge);
                let quad = renderer::Quad { bounds, border, ..renderer::Quad::default() };
                renderer.fill_quad(quad, c.subtle);
                continue;
            }
            let child = self.elements[index].as_widget();
            child.draw(&tree.children[index], renderer, theme, style, layout, cursor, viewport);
            if lit != Some(index) || amount > 0.0 {
                continue;
            }
            // Por cima da imagem, que cobre o que vem antes dela.
            renderer.with_layer(bounds, |renderer| {
                let border = border::rounded(theme::RADIUS).width(2).color(c.accent);
                let quad = renderer::Quad { bounds, border, ..renderer::Quad::default() };
                renderer.fill_quad(quad, Color::TRANSPARENT);
                if held.is_none() {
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
        if amount > 0.0 {
            renderer.with_layer(layout.bounds(), |renderer| {
                for (index, layout) in layout.children().enumerate() {
                    if rising != Some(index) {
                        let (bounds, veil) = (layout.bounds(), c.subtle.scale_alpha(amount));
                        let border = border::rounded(theme::RADIUS);
                        let quad = renderer::Quad { bounds, border, ..renderer::Quad::default() };
                        renderer.fill_quad(quad, veil);
                    }
                }
            });
            rise(renderer);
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
        let Some(index) = self.focus else {
            let all = &mut self.elements;
            return overlay::from_children(all, tree, layout, renderer, viewport, translation);
        };
        let (child, layout) = (&mut tree.children[index], layout.children().nth(index)?);
        let element = self.elements[index].as_widget_mut();
        element.overlay(child, layout, renderer, viewport, translation)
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
    fn edges_pull_except_the_top() {
        let bounds = Rectangle::new(Point::new(100.0, 100.0), Size::new(400.0, 260.0));
        let at = |x, y| Edge::at(bounds, Point::new(x, y));
        assert_eq!((at(300.0, 98.0), at(300.0, 102.0), at(98.0, 98.0)), (None, None, None));
        assert_eq!(at(300.0, 363.0), Some(Edge(0, 1)));
        assert_eq!(at(97.0, 230.0), Some(Edge(-1, 0)));
        assert_eq!(at(502.0, 230.0), Some(Edge(1, 0)));
        assert_eq!(at(98.0, 110.0), Some(Edge(-1, 0)));
        assert_eq!(at(98.0, 350.0), Some(Edge(-1, 1)));
        assert_eq!(at(485.0, 345.0), Some(Edge(1, 1)));
        assert_eq!((at(300.0, 230.0), at(300.0, 80.0)), (None, None));
        // Pela de baixo, descer cresce.
        let (middle, start) = (bounds.center(), Point::new(300.0, 360.0));
        assert!(Edge(0, 1).growth(middle, start, Point::new(300.0, 373.0)) > 1.09);
        assert!(Edge(0, 1).growth(middle, start, Point::new(300.0, 347.0)) < 0.91);
    }

    /// Uma sozinha também pode ficar menor.
    #[test]
    fn one_alone_shrinks() {
        let area = Size::new(1248.0, 620.0);
        let (full, half) = (arrange(&[1.0], area)[0], arrange(&[0.5], area)[0]);
        assert!((half.width / full.width - 0.5).abs() < 0.01, "{full:?} {half:?}");
        assert_eq!(arrange(&[3.0], area)[0], full);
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
