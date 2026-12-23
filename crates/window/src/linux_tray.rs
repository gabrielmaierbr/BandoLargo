//! Ícone ao lado do relógio, nos ambientes que têm esse lugar. O GNOME, sem uma extensão, não tem.

use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::StandardItem;
use ksni::{Icon, MenuItem, ToolTip};

use crate::{TrayEvent, TrayWords};

const LOGO: &[u8] = include_bytes!("../../../assets/brand/icone-64.png");
const MARKED: &[u8] = include_bytes!("../../../assets/brand/icone-aviso-64.png");

struct Item {
    words: TrayWords,
    icon: Vec<Icon>,
    marked: Vec<Icon>,
    /// Há algo novo para ver: o ícone ganha um ponto vermelho.
    has_news: bool,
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
        if self.has_news { self.marked.clone() } else { self.icon.clone() }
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
        let (icon, marked) = (logo(LOGO), logo(MARKED));
        let item = Item {
            words,
            icon: icon.into_iter().collect(),
            marked: marked.into_iter().collect(),
            has_news: false,
            send: Box::new(send),
        };
        item.spawn().ok().map(Self)
    }

    pub fn set_words(&self, words: TrayWords) {
        self.0.update(|item| item.words = words);
    }

    /// Põe ou tira o ponto vermelho.
    pub fn set_news(&self, on: bool) {
        self.0.update(|item| item.has_news = on);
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
fn logo(png: &[u8]) -> Option<Icon> {
    let mut reader = png::Decoder::new(std::io::Cursor::new(png)).read_info().ok()?;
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
        for png in [super::LOGO, super::MARKED] {
            let logo = super::logo(png).unwrap();
            assert_eq!(logo.data.len(), usize::try_from(logo.width * logo.height * 4).unwrap());
        }
    }
}
