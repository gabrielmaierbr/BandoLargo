//! Movimento da interface: curto, suave e desligado quando o Windows pede menos animação.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use iced::Color;
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget, tree};
use iced::advanced::{Clipboard, Shell, overlay, renderer};
use iced::{Element, Event, Length, Rectangle, Renderer, Size, Theme, Vector, mouse, window};

use super::theme;

/// Mudança de cor de um botão.
pub const HOVER: Duration = Duration::from_millis(200);
/// Entrada de uma tela, e uma imagem que cresce no palco.
pub const SCREEN: Duration = Duration::from_millis(200);
/// Quanto a tela sobe enquanto aparece.
const RISE: f32 = 10.0;

/// Desligado até o programa ligar. Nos testes, tudo aparece pronto.
static ENABLED: AtomicBool = AtomicBool::new(false);

pub fn enable(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn is_on() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// De 0 a 1, rápido no começo e macio no fim, como na referência visual.
pub fn progress(since: Instant, duration: Duration) -> f32 {
    progress_at(since, Instant::now(), duration)
}

pub fn progress_at(since: Instant, now: Instant, duration: Duration) -> f32 {
    if !is_on() {
        return 1.0;
    }
    let time = now.saturating_duration_since(since).as_secs_f32();
    let time = (time / duration.as_secs_f32()).min(1.0);
    1.0 - (1.0 - time).powi(4)
}

/// Cor entre duas. Do transparente, só a transparência muda.
pub fn mix(from: Color, to: Color, amount: f32) -> Color {
    if amount >= 1.0 {
        return to;
    }
    let (from, to) = match (from.a > 0.0, to.a > 0.0) {
        (false, true) => (Color { a: 0.0, ..to }, to),
        (true, false) => (from, Color { a: 0.0, ..from }),
        _ => (from, to),
    };
    let between = |a: f32, b: f32| a + (b - a) * amount;
    Color {
        r: between(from.r, to.r),
        g: between(from.g, to.g),
        b: between(from.b, to.b),
        a: between(from.a, to.a),
    }
}

/// Faz o conteúdo aparecer com suavidade quando `key` muda.
pub fn enter<'a, Message: 'a>(
    key: impl Into<u64>,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(Enter { key: key.into(), content: content.into() })
}

struct Enter<'a, Message> {
    key: u64,
    content: Element<'a, Message>,
}

struct Entering {
    key: u64,
    since: Instant,
}

impl<Message> Widget<Message, Theme, Renderer> for Enter<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Entering>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Entering { key: self.key, since: Instant::now() })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        let state = tree.state.downcast_mut::<Entering>();
        if state.key != self.key {
            *state = Entering { key: self.key, since: Instant::now() };
        }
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
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let since = tree.state.downcast_ref::<Entering>().since;
        if matches!(event, Event::Window(window::Event::RedrawRequested(_)))
            && progress(since, SCREEN) < 1.0
        {
            shell.request_redraw();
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
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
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
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;

        let shown = progress(tree.state.downcast_ref::<Entering>().since, SCREEN);
        let content = self.content.as_widget();
        let child = &tree.children[0];
        if shown >= 1.0 {
            content.draw(child, renderer, theme, style, layout, cursor, viewport);
            return;
        }
        let bounds = layout.bounds();
        renderer.with_layer(bounds, |renderer| {
            renderer.with_translation(Vector::new(0.0, RISE * (1.0 - shown)), |renderer| {
                content.draw(child, renderer, theme, style, layout, cursor, viewport);
            });
        });
        // O fundo da janela por cima, sumindo.
        renderer.with_layer(bounds, |renderer| {
            let veil = theme::colors(theme).background.scale_alpha(1.0 - shown);
            renderer.fill_quad(renderer::Quad { bounds, ..renderer::Quad::default() }, veil);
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
        let child = &mut tree.children[0];
        self.content.as_widget_mut().overlay(child, layout, renderer, viewport, translation)
    }
}

/// Rolagem suave: cada volta da roda do mouse vira um deslizar curto, que desacelera no fim.
pub fn glide<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Glide { content: content.into(), is_smooth: is_on() })
}

/// O que cada passo da roda anda, como a lista faria sozinha.
const STEP: f32 = 60.0;
/// Voltas seguidas se somam até aqui, para a lista não disparar.
const FARTHEST: f32 = 1800.0;
/// Em quanto tempo o que falta cai a um terço. O deslizar acaba em uns 0,2 s.
const EASE: f32 = 0.045;

struct Glide<'a, Message> {
    content: Element<'a, Message>,
    /// Falso quando o sistema pede menos animação: a lista salta, como sempre.
    is_smooth: bool,
}

#[derive(Default)]
struct Gliding {
    /// Quanto falta andar.
    left: f32,
    since: Option<Instant>,
}

impl Gliding {
    fn push(&mut self, lines: f32) {
        // Mudar de lado responde na hora, sem terminar o que vinha.
        if self.left * lines < 0.0 {
            self.left = 0.0;
        }
        self.left = (self.left + lines * STEP).clamp(-FARTHEST, FARTHEST);
    }

    /// Quanto andar neste quadro.
    fn advance(&mut self, now: Instant) -> f32 {
        let since = self.since.replace(now);
        let passed =
            since.map_or(0.016, |since| now.saturating_duration_since(since).as_secs_f32());
        let step = self.left * (1.0 - (-passed.min(0.1) / EASE).exp());
        let step = if (self.left - step).abs() < 0.5 { self.left } else { step };
        self.left -= step;
        if self.left == 0.0 {
            self.since = None;
        }
        step
    }
}

impl<Message> Widget<Message, Theme, Renderer> for Glide<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Gliding>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Gliding::default())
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
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<Gliding>();
        let child = &mut tree.children[0];
        let content = self.content.as_widget_mut();
        match event {
            // Um touchpad já manda passos pequenos, e uma lista de dentro recebe os da de fora.
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Lines { y, .. },
            }) if *y != 0.0 && self.is_smooth && cursor.is_over(layout.bounds()) => {
                state.push(*y);
                shell.capture_event();
                shell.request_redraw();
                return;
            }
            Event::Window(window::Event::RedrawRequested(now)) if state.left != 0.0 => {
                if cursor.is_over(layout.bounds()) {
                    let delta = mouse::ScrollDelta::Pixels { x: 0.0, y: state.advance(*now) };
                    let step = Event::Mouse(mouse::Event::WheelScrolled { delta });
                    // À parte: o quadro ainda é de todos os outros.
                    let mut messages = Vec::new();
                    let mut inner = Shell::new(&mut messages);
                    content.update(
                        child, &step, layout, cursor, renderer, clipboard, &mut inner, viewport,
                    );
                    if inner.is_layout_invalid() {
                        shell.invalidate_layout();
                    }
                    if inner.are_widgets_invalid() {
                        shell.invalidate_widgets();
                    }
                    messages.into_iter().for_each(|message| shell.publish(message));
                } else {
                    *state = Gliding::default();
                }
                shell.request_redraw();
            }
            _ => {}
        }
        content.update(child, event, layout, cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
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
        cursor: mouse::Cursor,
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

/// Menu que se abre a partir de `from`, a altura de onde a pessoa clicou, com o conteúdo surgindo.
pub fn unfold<'a, Message: 'a>(
    from: f32,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(Unfold { way: Way::Fold(from), content: content.into() })
}

/// Painel que entra pela direita, e sai por ela.
pub fn slide<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Unfold { way: Way::Side, content: content.into() })
}

/// Imagem que se abre a partir do meio, e se fecha nele.
pub fn grow<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Unfold { way: Way::Middle, content: content.into() })
}

/// O escuro atrás de algo por cima da tela, que chega e vai embora aos poucos.
pub fn dim<'a, Message: 'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    Element::new(Unfold { way: Way::Dim, content: content.into() })
}

/// O mesmo, um instante depois de fechado: o que há dentro termina o movimento de saída, e nada mais
/// ali responde. Fica sempre no lugar em que ele estava, aberto ou não, para continuar o mesmo.
pub fn passing<'a, Message: 'a>(
    is_leaving: bool,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(Passing { is_leaving, content: content.into() })
}

/// Abertura de um menu, e o tempo que ele leva para sumir.
const OPEN: Duration = Duration::from_millis(160);
pub const LEAVE: Duration = Duration::from_millis(150);
/// Quanto a tela escurece atrás de uma imagem ampliada.
const DIM: f32 = 0.6;
/// Parte da altura com que ele já começa.
const START: f32 = 0.55;

#[derive(Clone, Copy)]
enum Way {
    /// De 0, em cima, a 1, embaixo.
    Fold(f32),
    Side,
    Middle,
    Dim,
}

struct Unfold<'a, Message> {
    way: Way,
    content: Element<'a, Message>,
}

struct Unfolding {
    since: Instant,
    /// Quando começou a sair.
    left: Option<Instant>,
}

impl Unfolding {
    fn is_moving(&self) -> bool {
        match self.left {
            Some(left) => progress(left, LEAVE) < 1.0,
            None => progress(self.since, OPEN) < 1.0,
        }
    }

    /// Quanto aparece, de 0 a 1.
    fn shown(&self) -> f32 {
        match self.left {
            Some(left) => 1.0 - progress(left, LEAVE),
            None => progress(self.since, OPEN),
        }
    }
}

impl<Message> Widget<Message, Theme, Renderer> for Unfold<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Unfolding>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Unfolding { since: Instant::now(), left: None })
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
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        if matches!(event, Event::Window(window::Event::RedrawRequested(_)))
            && tree.state.downcast_ref::<Unfolding>().is_moving()
        {
            shell.request_redraw();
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
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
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
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;

        let state = tree.state.downcast_ref::<Unfolding>();
        let (shown, is_leaving) = (state.shown(), state.left.is_some());
        let content = self.content.as_widget();
        let child = &tree.children[0];
        let (bounds, c) = (layout.bounds(), theme::colors(theme));
        if matches!(self.way, Way::Dim) {
            renderer.with_layer(bounds, |renderer| {
                let quad = renderer::Quad { bounds, ..renderer::Quad::default() };
                renderer.fill_quad(quad, Color::BLACK.scale_alpha(DIM * shown));
            });
        }
        if shown >= 1.0 || matches!(self.way, Way::Dim) {
            renderer.with_layer(bounds, |renderer| {
                content.draw(child, renderer, theme, style, layout, cursor, viewport);
            });
            return;
        }
        if shown <= 0.0 {
            return;
        }
        // Saindo, ele se recolhe por inteiro. Entrando, já começa com um bom tamanho.
        let part = if is_leaving { shown } else { START + (1.0 - START) * shown };
        let from = match self.way {
            Way::Side => {
                let away = Vector::new(bounds.width * (1.0 - shown), 0.0);
                renderer.with_layer(bounds, |renderer| {
                    renderer.with_translation(away, |renderer| {
                        content.draw(child, renderer, theme, style, layout, cursor, viewport);
                    });
                });
                return;
            }
            Way::Middle => {
                let size = Size::new(bounds.width * part, bounds.height * part);
                let at = bounds.center() - Vector::new(size.width / 2.0, size.height / 2.0);
                renderer.with_layer(Rectangle::new(at, size), |renderer| {
                    content.draw(child, renderer, theme, style, layout, cursor, viewport);
                });
                return;
            }
            Way::Fold(from) => from,
            Way::Dim => 0.0,
        };
        let open = opening(bounds, from, part);
        // O conteúdo acompanha a abertura, em vez de só ser descoberto.
        let slide = (open.center_y() - bounds.center_y()) * 0.35;
        renderer.with_layer(open, |renderer| {
            renderer.with_translation(Vector::new(0.0, slide), |renderer| {
                content.draw(child, renderer, theme, style, layout, cursor, viewport);
            });
        });
        // A mesma moldura do menu, no tamanho de agora, com o fundo cobrindo o conteúdo e sumindo.
        renderer.with_layer(open, |renderer| {
            let border = iced::border::rounded(theme::RADIUS).width(theme::EDGE).color(c.edge);
            let quad = renderer::Quad { bounds: open, border, ..renderer::Quad::default() };
            renderer.fill_quad(quad, c.surface.scale_alpha(1.0 - shown));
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
        let child = &mut tree.children[0];
        self.content.as_widget_mut().overlay(child, layout, renderer, viewport, translation)
    }
}

struct Passing<'a, Message> {
    is_leaving: bool,
    content: Element<'a, Message>,
}

impl<Message> Passing<'_, Message> {
    /// Avisa o que se move lá dentro, onde estiver.
    fn tell(&self, tree: &mut Tree) {
        if tree.tag == tree::Tag::of::<Unfolding>() {
            let state = tree.state.downcast_mut::<Unfolding>();
            match (self.is_leaving, state.left) {
                (true, None) => state.left = Some(Instant::now()),
                // Aberto de novo antes de sumir.
                (false, Some(_)) => *state = Unfolding { since: Instant::now(), left: None },
                _ => {}
            }
        }
        tree.children.iter_mut().for_each(|child| self.tell(child));
    }
}

impl<Message> Widget<Message, Theme, Renderer> for Passing<'_, Message> {
    fn children(&self) -> Vec<Tree> {
        let mut tree = Tree::new(&self.content);
        self.tell(&mut tree);
        vec![tree]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_ref(&self.content));
        tree.children.iter_mut().for_each(|child| self.tell(child));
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
        let child = &mut tree.children[0];
        let node = self.content.as_widget_mut().layout(child, renderer, limits);
        // Há conteúdo que só existe depois de se saber o tamanho da janela.
        self.tell(child);
        node
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if !self.is_leaving {
            let child = &mut tree.children[0];
            self.content.as_widget_mut().operate(child, layout, renderer, operation);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let is_redraw = matches!(event, Event::Window(window::Event::RedrawRequested(_)));
        if self.is_leaving && !is_redraw {
            return;
        }
        let cursor = if self.is_leaving { mouse::Cursor::Unavailable } else { cursor };
        let child = &mut tree.children[0];
        self.content
            .as_widget_mut()
            .update(child, event, layout, cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        if self.is_leaving {
            return mouse::Interaction::None;
        }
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
        cursor: mouse::Cursor,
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
        if self.is_leaving {
            return None;
        }
        let child = &mut tree.children[0];
        self.content.as_widget_mut().overlay(child, layout, renderer, viewport, translation)
    }
}

/// Uma parte da lista que se recolhe e se abre: a altura muda aos poucos, e o que vem embaixo
/// acompanha. Recolhida, continua ali sem ocupar lugar, e nada nela responde.
pub fn fold<'a, Message: 'a>(
    is_shut: bool,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    Element::new(Fold { is_shut, content: content.into() })
}

struct Fold<'a, Message> {
    is_shut: bool,
    content: Element<'a, Message>,
}

struct Folding {
    is_shut: bool,
    /// Quanto aparecia quando mudou, e quando foi. `None`: parada.
    from: f32,
    since: Option<Instant>,
}

impl Folding {
    /// Quanto aparece, de 0 a 1.
    fn shown(&self, now: Instant) -> f32 {
        let to = if self.is_shut { 0.0 } else { 1.0 };
        let part = self.since.map_or(1.0, |since| progress_at(since, now, SCREEN));
        self.from + (to - self.from) * part
    }
}

impl<Message> Widget<Message, Theme, Renderer> for Fold<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Folding>()
    }

    fn state(&self) -> tree::State {
        // O que já estava recolhido aparece recolhido.
        let from = if self.is_shut { 0.0 } else { 1.0 };
        tree::State::new(Folding { is_shut: self.is_shut, from, since: None })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        let state = tree.state.downcast_mut::<Folding>();
        if state.is_shut != self.is_shut {
            // No meio do caminho, volta de onde está.
            let now = Instant::now();
            let from = state.shown(now);
            *state = Folding { is_shut: self.is_shut, from, since: Some(now) };
        }
        tree.diff_children(std::slice::from_ref(&self.content));
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.content.as_widget().size().width, Length::Shrink)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let shown = tree.state.downcast_ref::<Folding>().shown(Instant::now());
        let limits = limits.loose();
        let child = self.content.as_widget_mut().layout(&mut tree.children[0], renderer, &limits);
        let Size { width, height } = child.size();
        layout::Node::with_children(Size::new(width, height * shown), vec![child])
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some(inside) = layout.children().next().filter(|_| !self.is_shut) {
            let child = &mut tree.children[0];
            self.content.as_widget_mut().operate(child, inside, renderer, operation);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<Folding>();
        let is_redraw = matches!(event, Event::Window(window::Event::RedrawRequested(_)));
        if let Some(since) = state.since.filter(|_| is_redraw) {
            // A última volta também arruma a lista, já no tamanho certo.
            shell.invalidate_layout();
            if progress(since, SCREEN) < 1.0 {
                shell.request_redraw();
            } else {
                state.from = if state.is_shut { 0.0 } else { 1.0 };
                state.since = None;
            }
        }
        let Some(inside) = layout.children().next() else { return };
        if self.is_shut && !is_redraw {
            return;
        }
        let is_over = !self.is_shut && cursor.is_over(layout.bounds());
        let cursor = if is_over { cursor } else { mouse::Cursor::Unavailable };
        let child = &mut tree.children[0];
        self.content
            .as_widget_mut()
            .update(child, event, inside, cursor, renderer, clipboard, shell, viewport);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let inside = layout.children().next();
        let Some(inside) = inside.filter(|_| !self.is_shut && cursor.is_over(layout.bounds()))
        else {
            return mouse::Interaction::None;
        };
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
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        use iced::advanced::Renderer as _;

        let bounds = layout.bounds();
        let Some(inside) = layout.children().next().filter(|_| bounds.height >= 1.0) else {
            return;
        };
        let (content, child) = (self.content.as_widget(), &tree.children[0]);
        let hidden = inside.bounds().height - bounds.height;
        if hidden < 0.5 {
            content.draw(child, renderer, theme, style, inside, cursor, viewport);
            return;
        }
        let Some(seen) = bounds.intersection(viewport) else { return };
        // Como uma gaveta: some por baixo do nome do canal.
        renderer.with_layer(seen, |renderer| {
            renderer.with_translation(Vector::new(0.0, -hidden), |renderer| {
                let cursor = mouse::Cursor::Unavailable;
                content.draw(child, renderer, theme, style, inside, cursor, &inside.bounds());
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
        let inside = layout.children().next().filter(|_| !self.is_shut)?;
        let child = &mut tree.children[0];
        self.content.as_widget_mut().overlay(child, inside, renderer, viewport, translation)
    }
}

/// A parte do menu à vista neste momento.
fn opening(bounds: Rectangle, from: f32, part: f32) -> Rectangle {
    let height = bounds.height * part;
    let y = bounds.y + (bounds.height - height) * from.clamp(0.0, 1.0);
    Rectangle { y, height, ..bounds }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A roda desliza até o mesmo lugar em que a lista pararia de um salto, e não passa das pontas.
    #[test]
    fn the_wheel_glides_to_where_it_would_have_jumped() {
        use iced::widget::{column, scrollable, space, text};
        use iced_test::Simulator;

        let lines = column![text("primeira"), space::vertical().height(3000)];
        let list = scrollable(lines).width(Length::Fill).height(Length::Fill);
        let content: Element<'_, ()> =
            Element::new(Glide { content: list.into(), is_smooth: true });
        // Uma lista dentro da outra: quem desliza é a de fora, uma vez só.
        let content = Element::new(Glide { content, is_smooth: true });
        let mut screen = Simulator::new(content);
        screen.point_at(iced::Point::new(200.0, 200.0));
        // Pela borda de baixo: a de cima fica cortada na da lista.
        let offset = |screen: &mut Simulator<'_, ()>| {
            let seen = screen.find("primeira").unwrap().visible_bounds().unwrap();
            seen.y + seen.height
        };
        let now = Instant::now();
        let turn = |y| {
            let delta = mouse::ScrollDelta::Lines { x: 0.0, y };
            Event::Mouse(mouse::Event::WheelScrolled { delta })
        };
        let frame = |at: u64| {
            let at = now + Duration::from_millis(11 * at);
            Event::Window(window::Event::RedrawRequested(at))
        };
        let mut moved = Vec::new();
        let start = offset(&mut screen);
        let _ = screen.simulate([turn(-0.1), turn(-0.1)]);
        assert!((offset(&mut screen) - start).abs() < 0.01, "saltou");
        for at in 0..40 {
            let _ = screen.simulate([frame(at)]);
            moved.push(start - offset(&mut screen));
        }
        assert!((moved[39] - 12.0).abs() < 0.01, "{moved:?}");
        assert!(moved.windows(2).all(|pair| pair[1] >= pair[0]), "{moved:?}");
        assert!(moved[0] < 5.0 && moved[18] > 11.0, "nem de um salto, nem devagar: {moved:?}");
        let _ = screen.simulate([turn(9.0)]);
        for at in 41..100 {
            let _ = screen.simulate([frame(at)]);
        }
        assert!((offset(&mut screen) - start).abs() < 0.01, "passou do começo");
    }

    #[test]
    fn menus_open_from_where_the_click_was() {
        let whole = Rectangle { x: 10.0, y: 100.0, width: 200.0, height: 300.0 };
        let (above, below) = (opening(whole, 0.0, 0.0), opening(whole, 1.0, 0.0));
        assert_eq!(above.y, whole.y);
        assert!(above.height < whole.height);
        assert!((below.y + below.height - 400.0).abs() < 0.01);
        assert_eq!(opening(whole, 0.4, 1.0), whole);
    }

    #[test]
    fn colors_fade_without_passing_through_black() {
        let pink = Color::from_rgb(1.0, 0.2, 0.6);
        let half = mix(Color::TRANSPARENT, pink, 0.5);
        assert_eq!((half.r, half.a), (pink.r, 0.5));
        assert_eq!(mix(pink, Color::TRANSPARENT, 0.5).g, pink.g);
        assert_eq!(mix(Color::BLACK, pink, 1.0), pink);
        // Nos testes não há espera.
        assert_eq!(progress(Instant::now(), HOVER), 1.0);
    }
}
