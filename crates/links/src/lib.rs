//! Links em uma mensagem, e o título e a imagem da página a que eles levam.
//!
//! Só quem manda o link abre a página, e envia a prévia pronta. Quem recebe não se conecta ao site,
//! que assim não fica sabendo quem está na conversa.

mod page;
mod reader;

pub use reader::Reader;

use std::ops::Range;

/// O que a página diz de si.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    pub title: String,
    /// O arquivo da imagem, como o site o entregou.
    pub picture: Option<Vec<u8>>,
}

const SCHEMES: [&str; 2] = ["https://", "http://"];

/// Onde estão os links deste texto.
pub fn find(text: &str) -> Vec<Range<usize>> {
    let mut found: Vec<Range<usize>> = Vec::new();
    let mut from = 0;
    while let Some(start) = next(text, from) {
        let rest = &text[start..];
        let end = rest.find(|letter: char| {
            letter.is_whitespace() || letter.is_control() || matches!(letter, '<' | '>' | '"')
        });
        let link = trimmed(&rest[..end.unwrap_or(rest.len())]);
        if host(link).is_some() {
            found.push(start..start + link.len());
        }
        from = start + link.len().max(1);
        while !text.is_char_boundary(from) {
            from += 1;
        }
    }
    found
}

fn next(text: &str, from: usize) -> Option<usize> {
    // Só letras sem acento mudam de tamanho aqui, então as posições continuam valendo.
    let lower = text[from..].to_ascii_lowercase();
    SCHEMES.iter().filter_map(|scheme| lower.find(scheme)).min().map(|at| from + at)
}

/// Sem a pontuação da frase em que ele está.
fn trimmed(link: &str) -> &str {
    let mut link = link;
    while let Some(last) = link.chars().next_back() {
        let is_extra = match last {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '”' | '’' | '*' => true,
            // Fecha o que abriu antes do link, como em “(veja https://…)”.
            ')' => link.matches(')').count() > link.matches('(').count(),
            ']' => link.matches(']').count() > link.matches('[').count(),
            _ => false,
        };
        if !is_extra {
            break;
        }
        link = &link[..link.len() - last.len_utf8()];
    }
    link
}

/// Para que site o link leva de verdade. `None` se não for um endereço da web.
///
/// Em `https://youtube.com@outro.site`, é `outro.site`.
pub fn host(link: &str) -> Option<String> {
    let lower = link.to_ascii_lowercase();
    let rest = SCHEMES.iter().find_map(|scheme| lower.strip_prefix(scheme))?;
    let place = rest.split(['/', '?', '#', '\\']).next()?;
    let place = place.rsplit('@').next()?;
    let host = place.split(':').next()?;
    let is_name = host.contains('.')
        && !host.starts_with('.')
        && host.chars().all(|it| it.is_alphanumeric() || matches!(it, '.' | '-' | '_'));
    is_name.then(|| host.trim_start_matches("www.").to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_found_without_the_sentence_around_them() {
        let links = |text: &'static str| -> Vec<&str> {
            find(text).into_iter().map(|range| &text[range]).collect()
        };
        assert_eq!(links("vê isso: https://youtu.be/abc?t=10."), ["https://youtu.be/abc?t=10"]);
        assert_eq!(
            links("(https://pt.wikipedia.org/wiki/Gato_(animal)) e HTTP://a.com/ação!"),
            ["https://pt.wikipedia.org/wiki/Gato_(animal)", "HTTP://a.com/ação"]
        );
        assert_eq!(links("ação 🐱https://a.com🐱 https://b.com"), ["https://b.com"]);
        assert!(links("http:// https://localhost ftp://a.com javascript:alert(1)").is_empty());
    }

    #[test]
    fn the_real_site_is_shown() {
        let is = |link: &str, site: &str| assert_eq!(host(link).as_deref(), Some(site), "{link}");
        is("https://www.YouTube.com/watch?v=1", "youtube.com");
        is("https://youtube.com@golpe.example/x", "golpe.example");
        is("https://golpe.example\\youtube.com", "golpe.example");
        is("http://a.com:8080?b", "a.com");
        assert_eq!(host("file:///C:/x.exe"), None);
        assert_eq!(host("https://a b.com"), None);
    }
}
