//! As telas usadas só com o teclado.

use iced::Renderer;
use iced::advanced::widget::operation::{Outcome, focusable};
use iced::advanced::widget::{Operation, operation::black_box};
use iced::advanced::{clipboard, renderer};
use iced::keyboard::{Key, key::Named};
use iced::mouse::Cursor;
use iced_test::core::renderer::Headless;
use iced_test::futures::futures::executor::block_on;
use iced_test::runtime::{UserInterface, user_interface::Cache};
use iced_test::selector::{self, Selector};
use iced_test::simulator::press_key;

use super::*;
use crate::ui::reach::walk;

struct Keyboard<'a> {
    screen: UserInterface<'a, Message, iced::Theme, Renderer>,
    renderer: Renderer,
    size: Size,
}

impl<'a> Keyboard<'a> {
    fn new(element: Element<'a, Message>, size: Size) -> Self {
        // Carrega as fontes.
        drop(simulate(iced::widget::space().into(), size));
        let mut renderer = block_on(Renderer::new(fonts::REGULAR, 14.0.into(), None)).unwrap();
        let screen = UserInterface::build(element, size, Cache::default(), &mut renderer);
        Self { screen, renderer, size }
    }

    /// A mesma janela, com outra tela desenhada por cima do que já havia.
    fn change(self, element: Element<'a, Message>) -> Self {
        let Self { screen, mut renderer, size } = self;
        let screen = UserInterface::build(element, size, screen.into_cache(), &mut renderer);
        Self { screen, renderer, size }
    }

    fn run(&mut self, operation: impl Operation<()> + 'static) {
        let mut next: Option<Box<dyn Operation<()>>> = Some(Box::new(operation));
        while let Some(mut operation) = next.take() {
            self.screen.operate(&self.renderer, operation.as_mut());
            if let Outcome::Chain(more) = operation.finish() {
                next = Some(more);
            }
        }
    }

    /// Quantos controles o Tab alcança.
    fn stops(&mut self) -> usize {
        let mut count = focusable::count();
        self.screen.operate(&self.renderer, &mut black_box(&mut count));
        match count.finish() {
            Outcome::Some(count) => count.total,
            _ => 0,
        }
    }

    /// Vai ao próximo controle, que precisa aparecer inteiro.
    fn tab(&mut self) {
        self.run(walk(false));
        let mut find = selector::is_focused().find();
        self.screen.operate(&self.renderer, &mut black_box(&mut find));
        let Outcome::Some(Some(target)) = find.finish() else { panic!("nada em foco") };
        let (whole, shown) = (target.bounds(), target.visible_bounds());
        let is_whole = shown.is_some_and(|shown| {
            shown.width >= whole.width - 1.0 && shown.height >= whole.height - 1.0
        });
        assert!(is_whole, "{whole:?} aparece como {shown:?} em {:?}", self.size);
    }

    fn press(&mut self, key: Named) -> Vec<Message> {
        let mut sent = Vec::new();
        let _ = self.screen.update(
            &[
                // Como na janela, que se redesenha a cada Tab.
                iced::Event::Window(
                    iced::window::Event::RedrawRequested(std::time::Instant::now()),
                ),
                press_key(Key::Named(key), None),
            ],
            Cursor::Unavailable,
            &mut self.renderer,
            &mut clipboard::Null,
            &mut sent,
        );
        sent
    }

    /// O que Enter faz em cada controle da tela, na ordem do Tab.
    fn walk(mut self) -> Vec<Vec<Message>> {
        (0..self.stops())
            .map(|_| {
                self.tab();
                self.press(Named::Enter)
            })
            .collect()
    }

    /// Foto depois de `tabs` vezes Tab.
    pub fn photo(mut self, name: &str, tone: Tone, tabs: usize) {
        for _ in 0..tabs {
            self.tab();
        }
        // Os botões descobrem o próprio estado quando a janela pede um quadro.
        let redraw = iced::window::Event::RedrawRequested(std::time::Instant::now());
        let _ = self.screen.update(
            &[iced::Event::Window(redraw)],
            Cursor::Unavailable,
            &mut self.renderer,
            &mut clipboard::Null,
            &mut Vec::new(),
        );
        let theme = theme::new(tone);
        let c = theme::colors(&theme);
        let style = renderer::Style { text_color: c.text };
        self.screen.draw(&mut self.renderer, &theme, &style, Cursor::Unavailable);
        let size = Size::new(self.size.width as u32 * 2, self.size.height as u32 * 2);
        let pixels = self.renderer.screenshot(size, 2.0, c.background);
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/telas");
        std::fs::create_dir_all(&folder).unwrap();
        let file = std::fs::File::create(folder.join(format!("{name}.png"))).unwrap();
        let mut image = png::Encoder::new(file, size.width, size.height);
        image.set_color(png::ColorType::Rgba);
        image.write_header().unwrap().write_image_data(&pixels).unwrap();
    }
}

/// Enter em algum controle da tela pede isto.
macro_rules! reaches {
    ($sent:expr, $($wanted:pat),+ $(,)?) => {
        let sent = $sent;
        $(assert!(
            sent.iter().any(|sent| matches!(sent[..], [$wanted, ..])),
            "falta {} em {sent:?}", stringify!($wanted)
        );)+
    };
}

#[test]
fn every_screen_works_without_a_mouse() {
    let t = Language::Spanish.texts();
    let devices = choices();
    let (saved, some, one) = (saved_rooms(), room(4), room(1));
    for size in [SMALLEST, USUAL] {
        let walk = |element| Keyboard::new(element, size).walk();
        reaches!(walk(Home { invite: "", ..home(t) }.view()), Message::PrepareRoom, Message::Paste);
        reaches!(
            walk(Home { rooms: &saved, ..home(t) }.view()),
            Message::PrepareJoin,
            Message::OpenSettings,
            Message::Menu(Some(crate::ui::menu::Menu { target: crate::ui::menu::Target::Me, .. })),
            Message::Friends(FriendsMessage::CopyId)
        );
        reaches!(
            walk(lobby(t, &devices).view()),
            Message::Enter,
            Message::JoinMuted(_),
            Message::Back
        );
        let playing = CallView { side: Some(Side::People), ..call(t, &one, &[]) };
        reaches!(
            walk(playing.view()),
            Message::ToggleMic,
            Message::ToggleDeafen,
            Message::Leave,
            Message::LeaveMenu,
            Message::Menu(Some(_)),
            Message::Ask(Question::Remove(_))
        );
        // Atrás de uma pergunta, nada é alcançado.
        let asking = CallView { question: Some(Question::EndRoom), ..call(t, &some, &[]) };
        let sent = walk(asking.view());
        assert!(
            matches!(&sent[..], [no, yes]
                if matches!(no[..], [Message::Never]) && matches!(yes[..], [Message::Confirm])),
            "{sent:?}"
        );
        let page = share_page(Kinds::Windows, Some(SourceId::Window(4)));
        reaches!(
            walk(share(t, &page).view()),
            Message::Share(ShareMessage::Start),
            Message::Share(ShareMessage::Pick(_)),
            Message::Share(ShareMessage::Sound(_))
        );
        let sounds = Sounds::default();
        for tab in Tab::ALL {
            reaches!(
                walk(preferences(t, tab, &sounds, &devices).view()),
                Message::CloseSettings,
                Message::Tab(Tab::About)
            );
        }
    }
}

/// O que abre por cima ou ao lado não pode refazer o palco, senão a transmissão pisca. O controle
/// em foco mostra se ele continua o mesmo.
#[test]
fn opening_a_menu_keeps_the_stage() {
    let t = Language::PortugueseBrazil.texts();
    let (snapshot, tiles) = (room(4), tiles());
    for size in [SMALLEST, USUAL] {
        let view = |leave_menu, side, focus| {
            let sharing = Some(Some(false));
            let base = call(t, &snapshot, &[]);
            CallView { tiles: &tiles, leave_menu, side, focus, sharing, ..base }.view()
        };
        let mut keyboard = Keyboard::new(view(false, None, None), size);
        let is_stage = |sent: &[Message]| {
            matches!(sent, [Message::Stage(StageMessage::Focus(Some(Owner::Peer(PeerId(0)))))])
        };
        while !is_stage(&keyboard.press(Named::Enter)) {
            keyboard.tab();
        }
        for (menu, side) in [
            (true, None),
            (false, None),
            (false, Some(Side::People)),
            (true, Some(Side::Chat)),
            (false, Some(Side::Friends)),
            (false, None),
        ] {
            keyboard = keyboard.change(view(menu, side, None));
            let sent = keyboard.press(Named::Enter);
            assert!(is_stage(&sent), "{menu} {side:?} em {size:?}: {sent:?}");
        }
    }
}

#[test]
fn arrows_adjust_and_choose() {
    let t = Language::Spanish.texts();
    let devices = choices();
    let sounds = Sounds { volume: 50, ..Sounds::default() };
    let arrows = |tab| {
        let view = preferences(t, tab, &sounds, &devices).view();
        let mut keyboard = Keyboard::new(view, USUAL);
        let mut sent = Vec::new();
        for _ in 0..keyboard.stops() {
            keyboard.tab();
            sent.push(keyboard.press(Named::ArrowRight));
            sent.push(keyboard.press(Named::ArrowDown));
        }
        sent
    };
    let sent = arrows(Tab::Sounds);
    for volume in [55, 45] {
        assert!(
            sent.iter()
                .any(|sent| matches!(sent[..], [Message::SoundsVolume(it), Message::Persist]
                if it == volume)),
            "{sent:?}"
        );
    }
    reaches!(arrows(Tab::Look), Message::Language(_));
}

#[test]
fn a_click_hides_the_ring_and_holding_does_not_repeat() {
    let mut keyboard = Keyboard::new(home(Language::English.texts()).view(), USUAL);
    // Voltar do início vai ao fim, e o seguinte recomeça.
    keyboard.run(walk(true));
    assert!(matches!(keyboard.press(Named::Enter)[..], [Message::Profile(_)]));
    keyboard.tab();
    assert!(matches!(
        keyboard.press(Named::Enter)[..],
        [Message::Menu(Some(Menu { target: Target::Servers, at: None }))]
    ));
    let mut held = press_key(Key::Named(Named::Enter), None);
    if let iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { repeat, .. }) = &mut held {
        *repeat = true;
    }
    let click = iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left));
    let enter = press_key(Key::Named(Named::Enter), None);
    let mut sent = Vec::new();
    for event in [held, click, enter] {
        let _ = keyboard.screen.update(
            &[event],
            Cursor::Unavailable,
            &mut keyboard.renderer,
            &mut clipboard::Null,
            &mut sent,
        );
    }
    assert!(sent.is_empty(), "{sent:?}");
}

/// `cargo test -p bandolargo keyboard_photos -- --ignored`
#[test]
#[ignore = "grava imagens para conferir a olho"]
fn keyboard_photos() {
    let t = Language::PortugueseBrazil.texts();
    let (sounds, devices, some) = (Sounds::default(), choices(), room(4));
    let saved = saved_rooms();
    let first = Home { rooms: &saved, ..home(t) }.view();
    Keyboard::new(first, USUAL).photo("teclado-inicio", Tone::Contrast, 5);
    let sharing = call(t, &some, &[PeerId(0)]);
    Keyboard::new(sharing.view(), USUAL).photo("teclado-chamada", Tone::Contrast, 9);
    let look = preferences(t, Tab::Look, &sounds, &devices);
    Keyboard::new(look.view(), SMALLEST).photo("teclado-aparencia", Tone::Contrast, 11);
    let voice = preferences(t, Tab::Voice, &sounds, &devices);
    Keyboard::new(voice.view(), SMALLEST).photo("teclado-voz", Tone::Dark, 11);
    let page = share_page(Kinds::Windows, Some(SourceId::Window(4)));
    Keyboard::new(share(t, &page).view(), USUAL).photo("teclado-tela", Tone::Light, 6);
}

/// Tudo o que Enter pede, em cada controle da tela.
pub fn sent_by(view: Element<'_, Message>, size: Size) -> Vec<Message> {
    Keyboard::new(view, size).walk().into_iter().flatten().collect()
}
