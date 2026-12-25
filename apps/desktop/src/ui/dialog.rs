//! Um quadro no meio da tela: o que está atrás fica desfocado e escuro, e ele surge e some com
//! suavidade.

use std::fmt::Debug;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use iced::advanced::image::Renderer as _;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Renderer as _, Shell, image, overlay, renderer};
use iced::keyboard::{self, Key, key};
use iced::mouse::{self, Cursor, Interaction};
use iced::widget::image::Handle;
use iced::widget::opaque;
use iced::{Color, Element, Event, Fill, Length, Rectangle, Renderer, Size, Theme, Vector, window};

use super::motion::{is_on, progress};

const OPEN: Duration = Duration::from_millis(200);
/// Primeiro o quadro some no desfoque, e depois o desfoque.
const FADE: Duration = Duration::from_millis(90);
const CLEAR: Duration = Duration::from_millis(110);
/// Se depois de fechar ele continua aqui, é porque não era para fechar.
const BACK: Duration = Duration::from_millis(300);
/// Quanto o quadro sobe enquanto aparece.
const RISE: f32 = 14.0;
/// Distância mínima até a borda da janela.
const MARGIN: f32 = 16.0;
/// Quanto o fundo escurece.
const SHADE: f32 = 0.45;

/// `frost` é a tela de trás já desfocada. Um clique fora do quadro ou Esc manda `close`, e um botão
/// de dentro que mande o mesmo também: nos três, só depois de o quadro sumir da tela.
pub fn over<'a, Message: Clone + Debug + 'a>(
    frost: Option<&Handle>,
    card: impl Into<Element<'a, Message>>,
    close: Option<Message>,
) -> Element<'a, Message> {
    opaque(Element::new(Dialog { frost: frost.cloned(), card: card.into(), close }))
}

/// Quando o último quadro sumiu com calma. O programa só fica sabendo que ele fechou depois disso.
static FADED: Mutex<Option<Instant>> = Mutex::new(None);

/// O quadro que acaba de fechar já sumiu da tela.
pub fn has_faded() -> bool {
    let faded = *FADED.lock().unwrap_or_else(PoisonError::into_inner);
    faded.is_some_and(|at| at.elapsed() < BACK)
}

/// Um quadro fechou de uma vez, por algo que a pessoa escolheu nele: o desfoque ainda vai embora aos
/// poucos.
pub fn clearing<'a, Message: 'a>(frost: &Handle) -> Element<'a, Message> {
    Element::new(Clearing(frost.clone()))
}

struct Clearing(Handle);

impl<Message> Widget<Message, Theme, Renderer> for Clearing {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Instant>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Instant::now())
    }

    fn size(&self) -> Size<Length> {
        Size::new(Fill, Fill)
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        _: Layout<'_>,
        _: Cursor,
        _: &Renderer,
        _: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        _: &Rectangle,
    ) {
        let since = *tree.state.downcast_ref::<Instant>();
        if matches!(event, Event::Window(window::Event::RedrawRequested(_)))
            && progress(since, CLEAR) < 1.0
        {
            shell.request_redraw();
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: Cursor,
        _: &Rectangle,
    ) {
        let left = 1.0 - progress(*tree.state.downcast_ref::<Instant>(), CLEAR);
        if left > 0.0 {
            behind(Some(&self.0), renderer, layout.bounds(), layout.bounds(), left);
        }
    }
}

/// O fundo desta parte da tela.
fn behind(
    frost: Option<&Handle>,
    renderer: &mut Renderer,
    whole: Rectangle,
    part: Rectangle,
    amount: f32,
) {
    renderer.with_layer(part, |renderer| {
        if let Some(frost) = frost {
            let picture = image::Image::new(frost.clone()).opacity(amount);
            renderer.draw_image(picture, whole, part);
        }
    });
    renderer.with_layer(part, |renderer| {
        let quad = renderer::Quad { bounds: whole, ..renderer::Quad::default() };
        renderer.fill_quad(quad, Color::BLACK.scale_alpha(SHADE * amount));
    });
}

/// Em que lugar da tela, contando as peças, está o quadro aberto.
#[cfg(test)]
pub fn place_in(screen: &Element<'_, crate::app::Message>) -> Option<Vec<usize>> {
    fn look(tree: &Tree) -> Option<Vec<usize>> {
        if tree.tag == tree::Tag::of::<Stay>() {
            return Some(Vec::new());
        }
        tree.children
            .iter()
            .enumerate()
            .find_map(|(index, child)| Some([vec![index], look(child)?].concat()))
    }
    look(&Tree::new(screen))
}

struct Dialog<'a, Message> {
    frost: Option<Handle>,
    card: Element<'a, Message>,
    close: Option<Message>,
}

struct Stay {
    opened: Instant,
    closing: Option<Instant>,
    /// Já avisei que fechou.
    told: bool,
}

impl Stay {
    fn new() -> Self {
        Self { opened: Instant::now(), closing: None, told: false }
    }
}

impl<Message> Dialog<'_, Message> {
    fn behind(&self, renderer: &mut Renderer, whole: Rectangle, part: Rectangle, amount: f32) {
        behind(self.frost.as_ref(), renderer, whole, part, amount);
    }
}

impl<Message: Clone + Debug> Dialog<'_, Message> {
    fn start_closing(&self, stay: &mut Stay, shell: &mut Shell<'_, Message>) {
        shell.capture_event();
        // Sem animação, fecha na hora.
        if !is_on() {
            self.close.iter().for_each(|close| shell.publish(close.clone()));
            return;
        }
        stay.closing = Some(Instant::now());
        shell.request_redraw();
    }
}

impl<Message: Clone + Debug> Widget<Message, Theme, Renderer> for Dialog<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Stay>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Stay::new())
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.card)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.card));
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
        let whole = limits.max();
        let inside = Size::new(whole.width - 2.0 * MARGIN, whole.height - 2.0 * MARGIN);
        let limits = layout::Limits::new(Size::ZERO, inside);
        let card = self.card.as_widget_mut().layout(&mut tree.children[0], renderer, &limits);
        let size = card.size();
        let middle = |whole: f32, part: f32| ((whole - part) / 2.0).round();
        let at = (middle(whole.width, size.width), middle(whole.height, size.height));
        layout::Node::with_children(whole, vec![card.move_to(at)])
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        let Some(card) = layout.children().next() else { return };
        self.card.as_widget_mut().operate(&mut tree.children[0], card, renderer, operation);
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
        let is_redraw = matches!(event, Event::Window(window::Event::RedrawRequested(_)));
        let stay = tree.state.downcast_mut::<Stay>();
        if let Some(since) = stay.closing {
            // Sumindo, ele não ouve mais nada.
            if !is_redraw {
                if !matches!(event, Event::Window(_)) {
                    shell.capture_event();
                }
                return;
            }
            let passed = since.elapsed();
            if passed >= BACK {
                *stay = Stay::new();
            } else if passed >= FADE + CLEAR && !stay.told {
                stay.told = true;
                *FADED.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
                self.close.iter().for_each(|close| shell.publish(close.clone()));
            }
            shell.request_redraw();
            return;
        }
        if is_redraw && progress(stay.opened, OPEN) < 1.0 {
            shell.request_redraw();
        }
        let Some(card) = layout.children().next() else { return };
        let child = &mut tree.children[0];
        let mut messages = Vec::new();
        let mut inner = Shell::new(&mut messages);
        self.card
            .as_widget_mut()
            .update(child, event, card, cursor, renderer, clipboard, &mut inner, viewport);
        let is_captured = inner.is_event_captured();
        if is_captured {
            shell.capture_event();
        }
        if inner.is_layout_invalid() {
            shell.invalidate_layout();
        }
        if inner.are_widgets_invalid() {
            shell.invalidate_widgets();
        }
        shell.request_redraw_at(inner.redraw_request());
        let writing = inner.input_method().clone();
        shell.request_input_method(&writing);
        // Cancelar é o mesmo que clicar fora, e se fecha do mesmo jeito.
        let is_close = |message: &Message| {
            let close = self.close.as_ref();
            close.is_some_and(|close| format!("{close:?}") == format!("{message:?}"))
        };
        let mut closes = false;
        for message in messages {
            if is_close(&message) {
                closes = true;
            } else {
                shell.publish(message);
            }
        }
        let is_outside =
            matches!(event, Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)))
                && !cursor.is_over(card.bounds());
        let is_escape = matches!(
            event,
            Event::Keyboard(keyboard::Event::KeyPressed {
                key: Key::Named(key::Named::Escape),
                repeat: false,
                ..
            })
        );
        closes |= self.close.is_some() && !is_captured && (is_outside || is_escape);
        if closes {
            self.start_closing(tree.state.downcast_mut::<Stay>(), shell);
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
        let Some(card) = layout.children().next() else { return Interaction::None };
        let child = &tree.children[0];
        self.card.as_widget().mouse_interaction(child, card, cursor, viewport, renderer)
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
        let stay = tree.state.downcast_ref::<Stay>();
        let shown = progress(stay.opened, OPEN);
        let whole = layout.bounds();
        let Some(card) = layout.children().next() else { return };
        let content = self.card.as_widget();
        let child = &tree.children[0];
        if let Some(since) = stay.closing {
            let gone = progress(since, FADE);
            let clear = since + FADE;
            let left = if Instant::now() < clear { 1.0 } else { 1.0 - progress(clear, CLEAR) };
            self.behind(renderer, whole, whole, left);
            if gone < 1.0 {
                let sink = Vector::new(0.0, RISE * gone);
                renderer.with_layer(whole, |renderer| {
                    renderer.with_translation(sink, |renderer| {
                        content.draw(child, renderer, theme, style, card, cursor, viewport);
                    });
                });
                self.behind(renderer, whole, card.bounds() + sink, gone);
            }
            return;
        }
        self.behind(renderer, whole, whole, shown);
        if shown >= 1.0 {
            renderer.with_layer(whole, |renderer| {
                content.draw(child, renderer, theme, style, card, cursor, viewport);
            });
            return;
        }
        let rise = Vector::new(0.0, RISE * (1.0 - shown));
        renderer.with_layer(whole, |renderer| {
            renderer.with_translation(rise, |renderer| {
                content.draw(child, renderer, theme, style, card, cursor, viewport);
            });
        });
        // O fundo volta por cima do quadro, sumindo: ele parece surgir de dentro do desfoque.
        self.behind(renderer, whole, card.bounds() + rise, 1.0 - shown);
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let card = layout.children().next()?;
        let child = &mut tree.children[0];
        self.card.as_widget_mut().overlay(child, card, renderer, viewport, translation)
    }
}
