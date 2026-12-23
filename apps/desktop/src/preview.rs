//! Prévia de um link: quem manda a busca e a envia pronta, e os outros só a mostram.

use std::sync::Arc;

use bandolargo_links::{Reader, find, host};
use bandolargo_network::{MOST_PREVIEW, Preview};
use iced::widget::image::Handle;

use crate::pictures;

/// Lado maior da imagem. Cobre o cartão em uma tela com escala.
const SIDE: u32 = 520;

/// Pronta para aparecer na conversa.
#[derive(Debug, Clone)]
pub struct LinkCard {
    pub link: String,
    pub title: String,
    /// O site de verdade, tirado do link, e não do que a prévia diz.
    pub site: String,
    pub picture: Option<(Handle, (u32, u32))>,
}

impl LinkCard {
    /// `None` se a prévia for de um link que não está na mensagem.
    pub fn new(preview: &Preview, text: &str) -> Option<Self> {
        let is_there = find(text).into_iter().any(|range| text[range] == *preview.link);
        let site = host(&preview.link).filter(|_| is_there)?;
        let picture = preview.picture.as_ref().and_then(|data| pictures::open_small(data, 1024));
        Some(Self { link: preview.link.clone(), title: preview.title.clone(), site, picture })
    }
}

/// O primeiro link do texto. É dele a prévia.
pub fn first(text: &str) -> Option<String> {
    find(text).into_iter().next().map(|range| text[range].to_owned())
}

/// Abre a página e guarda o que ela diz de si. Demora: chame fora da janela.
pub fn look(link: String) -> Option<Preview> {
    let page = Reader::default().look(&link)?;
    let picture = page.picture.and_then(|data| pictures::reduce(&data, SIDE, MOST_PREVIEW));
    Some(Preview { link, title: page.title, picture: picture.map(Arc::from) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_cannot_talk_about_another_link() {
        let preview = |link: &str| Preview {
            link: link.into(),
            title: "Um gol".into(),
            picture: Some(vec![0xFF, 0xD8, 0xFF, 1].into()),
        };
        let text = "olha https://youtu.be/abc, que gol";
        let card = LinkCard::new(&preview("https://youtu.be/abc"), text).unwrap();
        assert_eq!((card.site.as_str(), card.picture.is_none()), ("youtu.be", true));
        assert!(LinkCard::new(&preview("https://golpe.example/abc"), text).is_none());
        assert_eq!(first(text).as_deref(), Some("https://youtu.be/abc"));
    }
}
