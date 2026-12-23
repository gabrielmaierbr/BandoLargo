//! Ícone ao lado do relógio, nos ambientes que têm esse lugar. O GNOME, sem uma extensão, não tem.

use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::StandardItem;
use ksni::{Icon, MenuItem, ToolTip};

use crate::{TrayEvent, TrayWords};

const LOGO: &[u8] = include_bytes!("../../../assets/brand/icone-64.png");

struct Item {
    words: TrayWords,
    icon: Vec<Icon>,
    send: Box<dyn Fn(TrayEvent) + Send>,
}

impl ksni::Tray for Item {
    fn id(&self) -> String {
        "BandoLargo".to_owned()
    }

    fn title(&self) -> String {
        "BandoLargo".to_owned()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        self.icon.clone()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip { title: "BandoLargo".to_owned(), ..ToolTip::default() }
    }

    fn activate(&mut self, _: i32, _: i32) {
        (self.send)(TrayEvent::Open);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let item = |label: &str, event: TrayEvent| {
            let activate = Box::new(move |item: &mut Self| (item.send)(event));
            StandardItem { label: label.to_owned(), activate, ..StandardItem::default() }.into()
        };
        vec![item(&self.words.open, TrayEvent::Open), item(&self.words.quit, TrayEvent::Quit)]
    }
}

/// Descartar tira o ícone.
pub struct Tray(Handle<Item>);

impl Tray {
    /// `None` quando o ambiente não tem onde mostrar.
    pub fn open(words: TrayWords, send: impl Fn(TrayEvent) + Send + 'static) -> Option<Self> {
        let item = Item { words, icon: logo().into_iter().collect(), send: Box::new(send) };
        item.spawn().ok().map(Self)
    }

    pub fn set_words(&self, words: TrayWords) {
        self.0.update(|item| item.words = words);
    }

    /// Cada ambiente mostra avisos do seu jeito. Aqui, o ícone já basta.
    pub const fn notify(&self, _: &str, _: &str) {}
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

/// O padrão pede a transparência antes das cores.
fn logo() -> Option<Icon> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(LOGO)).read_info().ok()?;
    let mut data = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut data).ok()?;
    for pixel in data.as_chunks_mut::<4>().0 {
        pixel.rotate_right(1);
    }
    let size = |side: u32| i32::try_from(side).ok();
    Some(Icon { width: size(info.width)?, height: size(info.height)?, data })
}

#[cfg(test)]
mod tests {
    #[test]
    fn logo_is_ready_for_the_tray() {
        let logo = super::logo().unwrap();
        assert_eq!(logo.data.len(), usize::try_from(logo.width * logo.height * 4).unwrap());
    }
}
