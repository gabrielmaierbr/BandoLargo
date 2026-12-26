//! Ícone na barra de menus.
#![allow(unsafe_code)] // Objetos da janela da Apple.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationDidBecomeActiveNotification, NSImage, NSMenu, NSMenuItem,
    NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
};
use objc2_foundation::{
    NSData, NSNotification, NSNotificationCenter, NSObject, NSObjectProtocol, NSSize, NSString,
};

use crate::{TrayEvent, TrayMenu};

const LOGO: &[u8] = include_bytes!("../../../assets/brand/icone-64.png");
const MARKED: &[u8] = include_bytes!("../../../assets/brand/icone-aviso-64.png");

struct Listener {
    events: RefCell<Vec<TrayEvent>>,
    send: Box<dyn Fn(TrayEvent)>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NekoyobuIcone"]
    #[ivars = Listener]
    struct Target;

    unsafe impl NSObjectProtocol for Target {}

    impl Target {
        #[unsafe(method(chosen:))]
        fn chosen(&self, item: &NSMenuItem) {
            let index = usize::try_from(item.tag()).unwrap_or(usize::MAX);
            let event = self.ivars().events.borrow().get(index).copied();
            if let Some(event) = event {
                (self.ivars().send)(event);
            }
        }

        /// Clicar no programa na Dock, com a janela fechada, a traz de volta.
        #[unsafe(method(active:))]
        fn active(&self, _: &NSNotification) {
            let app = NSApplication::sharedApplication(self.mtm());
            if !app.windows().iter().any(|window| window.isVisible() && window.canBecomeMainWindow()) {
                (self.ivars().send)(TrayEvent::Open);
            }
        }
    }
);

/// Descartar tira o ícone.
pub struct Tray {
    item: Retained<NSStatusItem>,
    target: Retained<Target>,
    mark: MainThreadMarker,
}

fn picture(png: &[u8]) -> Option<Retained<NSImage>> {
    let image = NSImage::initWithData(NSImage::alloc_any(), &NSData::with_bytes(png))?;
    image.setSize(NSSize::new(18.0, 18.0));
    Some(image)
}

/// `NSImage::alloc`, que pede um nome com menos letras.
trait AllocAny {
    fn alloc_any() -> objc2::rc::Allocated<NSImage>;
}

impl AllocAny for NSImage {
    fn alloc_any() -> objc2::rc::Allocated<NSImage> {
        <Self as objc2::AnyThread>::alloc()
    }
}

impl Tray {
    /// `None` fora da thread da janela.
    pub fn open(menu: TrayMenu, send: impl Fn(TrayEvent) + Send + 'static) -> Option<Self> {
        let mark = MainThreadMarker::new()?;
        crate::mac::follow_spotify();
        let listener = Listener { events: RefCell::default(), send: Box::new(send) };
        let target = Target::alloc(mark).set_ivars(listener);
        // SAFETY: o começo comum de um objeto.
        let target: Retained<Target> = unsafe { msg_send![super(target), init] };
        let item = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
        // SAFETY: quem ouve vive até `drop`, que o tira daqui.
        unsafe {
            NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                &target,
                sel!(active:),
                Some(NSApplicationDidBecomeActiveNotification),
                None,
            );
        }
        let tray = Self { item, target, mark };
        tray.set_news(false);
        tray.set_menu(menu);
        Some(tray)
    }

    pub fn set_menu(&self, menu: TrayMenu) {
        let list = NSMenu::new(self.mark);
        let empty = NSString::new();
        for (index, (label, _)) in menu.iter().enumerate() {
            // SAFETY: quem responde existe enquanto o ícone existir, e tem esta ação.
            let item = unsafe {
                let item = NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(self.mark),
                    &NSString::from_str(label),
                    Some(sel!(chosen:)),
                    &empty,
                );
                item.setTarget(Some(&self.target));
                item
            };
            item.setTag(isize::try_from(index).unwrap_or(-1));
            list.addItem(&item);
        }
        self.target.ivars().events.replace(menu.into_iter().map(|(_, event)| event).collect());
        self.item.setMenu(Some(&list));
    }

    /// Põe ou tira o ponto vermelho.
    pub fn set_news(&self, on: bool) {
        if let Some(button) = self.item.button(self.mark) {
            button.setImage(picture(if on { MARKED } else { LOGO }).as_deref());
        }
    }

    /// Avisos do sistema pedem uma permissão. O ícone já basta.
    pub const fn notify(&self, _: &str, _: &str) {}
}

impl Drop for Tray {
    fn drop(&mut self) {
        // SAFETY: tira o que `open` pôs.
        unsafe { NSNotificationCenter::defaultCenter().removeObserver(&self.target) };
        NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
    }
}
