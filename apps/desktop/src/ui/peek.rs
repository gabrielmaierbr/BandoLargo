//! O cartão de alguém: aparece ao parar o mouse em cima da pessoa, e some quando ele sai.

use std::time::{Duration, Instant};

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay, renderer};
use iced::mouse::{self, Cursor, Interaction};
use iced::{Element, Event, Fill, Length, Point, Rectangle, Renderer, Size, Theme, Vector, window};
use nekoyobu_network::{PeerId, PublicKey};

use crate::app::Message;

/// Quanto o mouse precisa ficar parado em cima. Só de passar, nada aparece.
pub const WAIT: Duration = Duration::from_millis(800);
/// Até a borda da janela, e até a pessoa.
const MARGIN: f32 = 8.0;

/// De quem é. Na chamada, só se sabe a chave de quem já provou a sua.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Whom {
    Key(PublicKey),
    /// `None` sou eu.
    Peer(Option<PeerId>),
}

/// O cartão que está à vista, e o lugar da pessoa na janela.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Peek {
    pub whom: Whom,
    pub beside: Rectangle,
}

/// Parar o mouse aqui mostra quem é.
pub fn peek<'a>(content: impl Into<Element<'a, Message>>, whom: Whom) -> Element<'a, Message> {
    Element::new(Peeked { content: content.into(), whom })
}

struct Peeked<'a> {
    content: Element<'a, Message>,
    whom: Whom,
}

#[derive(Default)]
struct Watch {
    /// Desde quando o mouse está em cima.
    since: Option<Instant>,
    /// Já apareceu, ou a pessoa clicou: só de novo depois de sair e voltar.
    is_done: bool,
    /// Onde o mouse está na janela. Dentro de uma lista que rola, o que se recebe é outro lugar.
    at: Point,
}

impl Widget<Message, Theme, Renderer> for Peeked<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Watch>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Watch::default())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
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
        let watch = tree.state.downcast_mut::<Watch>();
        let over = cursor.position_over(layout.bounds());
        match event {
            Event::Mouse(mouse::Event::CursorLeft) => *watch = Watch::default(),
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                watch.at = *position;
                if over.is_none() {
                    *watch = Watch { at: *position, ..Watch::default() };
                } else if watch.since.is_none() {
                    let now = Instant::now();
                    watch.since = Some(now);
                    shell.request_redraw_at(now + WAIT);
                }
            }
            // Quem clica ou rola a lista está fazendo outra coisa.
            Event::Mouse(mouse::Event::ButtonPressed(_) | mouse::Event::WheelScrolled { .. })
                if over.is_some() =>
            {
                watch.is_done = true;
            }
            Event::Window(window::Event::RedrawRequested(now)) => {
                if let (Some(since), Some(inside), false) = (watch.since, over, watch.is_done) {
                    if now.saturating_duration_since(since) >= WAIT {
                        watch.is_done = true;
                        // Do lugar na lista ao lugar na janela.
                        let beside = layout.bounds() + (watch.at - inside);
                        shell.publish(Message::Peek(Some(Peek { whom: self.whom, beside })));
                    } else {
                        shell.request_redraw_at(since + WAIT);
                    }
                }
            }
            _ => {}
        }
        let child = &mut tree.children[0];
        self.content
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
        self.content.as_widget().mouse_interaction(child, layout, cursor, viewport, renderer)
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
        self.content.as_widget().draw(child, renderer, theme, style, layout, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let child = &mut tree.children[0];
        self.content.as_widget_mut().overlay(child, layout, renderer, viewport, translation)
    }
}

/// Onde pôr um cartão, depois de saber o tamanho dele.
#[derive(Debug, Clone, Copy)]
pub enum Spot {
    /// Onde o mouse clicou. Sem isto, no meio.
    At(Option<Point>),
    /// Ao lado da pessoa. Só para olhar: nada nele responde, e some quando o mouse sai dela.
    Beside(Rectangle),
}

/// Um cartão por cima da janela inteira, sem sair dela.
pub fn float<'a>(content: impl Into<Element<'a, Message>>, spot: Spot) -> Element<'a, Message> {
    Element::new(Floating { content: content.into(), spot })
}

struct Floating<'a> {
    content: Element<'a, Message>,
    spot: Spot,
}

fn place(size: Size, spot: Spot, window: Size) -> Point {
    let fit = |at: f32, part: f32, whole: f32| at.min(whole - part - MARGIN).max(MARGIN).round();
    let (x, y) = match spot {
        Spot::At(at) => {
            let middle =
                Point::new((window.width - size.width) / 2.0, (window.height - size.height) / 2.0);
            let at = at.unwrap_or(middle);
            (at.x, at.y)
        }
        Spot::Beside(target) => {
            let right = target.x + target.width + MARGIN;
            let left = target.x - MARGIN - size.width;
            let has_room = right + size.width + MARGIN <= window.width;
            (if has_room || left < MARGIN { right } else { left }, target.y)
        }
    };
    Point::new(fit(x, size.width, window.width), fit(y, size.height, window.height))
}

impl Widget<Message, Theme, Renderer> for Floating<'_> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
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
        let window = limits.max();
        let most = Size::new(window.width - 2.0 * MARGIN, window.height - 2.0 * MARGIN);
        let limits = layout::Limits::new(Size::ZERO, most);
        let child = self.content.as_widget_mut().layout(&mut tree.children[0], renderer, &limits);
        let at = place(child.size(), self.spot, window);
        layout::Node::with_children(window, vec![child.move_to(at)])
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let Some(inside) = layout.children().next() else { return };
        self.content.as_widget_mut().operate(&mut tree.children[0], inside, renderer, operation);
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
        let Some(inside) = layout.children().next() else { return };
        let child = &mut tree.children[0];
        let content = self.content.as_widget_mut();
        let Spot::Beside(target) = self.spot else {
            content.update(child, event, inside, cursor, renderer, clipboard, shell, viewport);
            return;
        };
        let is_over = match event {
            Event::Mouse(mouse::Event::CursorMoved { position }) => target.contains(*position),
            Event::Mouse(
                mouse::Event::CursorLeft
                | mouse::Event::ButtonPressed(_)
                | mouse::Event::WheelScrolled { .. },
            )
            | Event::Window(window::Event::Unfocused) => false,
            _ => true,
        };
        if !is_over {
            shell.publish(Message::Peek(None));
        }
        // Só o movimento dele: o mouse e o teclado são de quem está embaixo.
        if matches!(event, Event::Window(window::Event::RedrawRequested(_))) {
            let away = Cursor::Unavailable;
            content.update(child, event, inside, away, renderer, clipboard, shell, viewport);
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
        let inside = layout.children().next().filter(|_| matches!(self.spot, Spot::At(_)));
        let Some(inside) = inside else { return Interaction::None };
        let child = &tree.children[0];
        self.content.as_widget().mouse_interaction(child, inside, cursor, viewport, renderer)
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
        let Some(inside) = layout.children().next() else { return };
        let child = &tree.children[0];
        self.content.as_widget().draw(child, renderer, theme, style, inside, cursor, viewport);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let inside = layout.children().next()?;
        let child = &mut tree.children[0];
        self.content.as_widget_mut().overlay(child, inside, renderer, viewport, translation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_stays_beside_the_person_and_inside_the_window() {
        let (window, size) = (Size::new(840.0, 440.0), Size::new(300.0, 260.0));
        let beside = |x, y, width| {
            place(size, Spot::Beside(Rectangle { x, y, width, height: 40.0 }), window)
        };
        assert_eq!(beside(10.0, 60.0, 200.0), Point::new(218.0, 60.0));
        // Na lista da direita, vai para a esquerda. Embaixo, sobe.
        assert_eq!(beside(600.0, 60.0, 230.0), Point::new(292.0, 60.0));
        assert_eq!(beside(10.0, 400.0, 200.0), Point::new(218.0, 172.0));
        // Sem lugar dos dois lados, fica na borda.
        assert_eq!(beside(100.0, 60.0, 700.0).x, 532.0);
        let at = |x, y| place(size, Spot::At(Some(Point::new(x, y))), window);
        assert_eq!(at(20.0, 430.0), Point::new(20.0, 172.0));
        assert_eq!(place(size, Spot::At(None), window), Point::new(270.0, 90.0));
    }

    /// Só de passar o mouse, nada aparece. Parado, sim, e uma vez só. Quem clica não quer ver.
    #[test]
    fn it_takes_a_while_with_the_mouse_still() {
        let who = Whom::Key(PublicKey([3; 32]));
        let sent = |after: Duration, clicks: bool| {
            let person = iced::widget::space().width(200).height(40);
            let list = iced::widget::column![iced::widget::space().height(50), peek(person, who)];
            let mut screen = iced_test::simulator(list);
            let position = Point::new(20.0, 60.0);
            screen.point_at(position);
            let _ = screen.simulate([Event::Mouse(mouse::Event::CursorMoved { position })]);
            if clicks {
                let press = mouse::Event::ButtonPressed(mouse::Button::Left);
                let _ = screen.simulate([Event::Mouse(press)]);
            }
            for _ in 0..2 {
                let redraw = window::Event::RedrawRequested(Instant::now() + after);
                let _ = screen.simulate([Event::Window(redraw)]);
            }
            screen.into_messages().collect::<Vec<_>>()
        };
        assert!(sent(WAIT / 2, false).is_empty() && sent(WAIT, true).is_empty());
        let shown = sent(WAIT, false);
        let [Message::Peek(Some(Peek { whom, beside }))] = shown[..] else { panic!("{shown:?}") };
        let place = Rectangle { x: 0.0, y: 50.0, width: 200.0, height: 40.0 };
        assert_eq!((whom, beside), (who, place));
    }

    /// O cartão some assim que o mouse sai da pessoa.
    #[test]
    fn it_goes_away_with_the_mouse() {
        let beside = Rectangle { x: 0.0, y: 50.0, width: 200.0, height: 40.0 };
        let sent = |position| {
            let card = iced::widget::space().width(100).height(100);
            let mut screen = iced_test::simulator(float(card, Spot::Beside(beside)));
            screen.point_at(position);
            let _ = screen.simulate([Event::Mouse(mouse::Event::CursorMoved { position })]);
            screen.into_messages().count()
        };
        assert_eq!((sent(Point::new(30.0, 60.0)), sent(Point::new(30.0, 95.0))), (0, 1));
    }
}
