//! Título e imagem, tirados do começo de uma página.

/// O que interessa do cabeçalho.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Head {
    pub title: Option<String>,
    pub picture: Option<String>,
}

/// Os sites contam a sua prévia em etiquetas `<meta>`. Sem elas, vale o título da página.
pub fn read(html: &str) -> Head {
    let (mut title, mut picture) = (None, None);
    let lower = html.to_ascii_lowercase();
    for (start, _) in lower.match_indices("<meta") {
        let Some(tag) = tag(&html[start..]) else { continue };
        let name = attribute(tag, "property").or_else(|| attribute(tag, "name"));
        let (Some(name), Some(content)) = (name, attribute(tag, "content")) else { continue };
        let target = match name.to_ascii_lowercase().as_str() {
            "og:title" | "twitter:title" => &mut title,
            "og:image" | "og:image:url" | "og:image:secure_url" | "twitter:image" => &mut picture,
            _ => continue,
        };
        if !content.trim().is_empty() {
            target.get_or_insert(plain(&content));
        }
    }
    let title = title.or_else(|| {
        let start = lower.find("<title")?;
        let start = start + lower[start..].find('>')? + 1;
        let end = start + lower[start..].find("</title")?;
        Some(plain(&html[start..end])).filter(|title| !title.is_empty())
    });
    Head { title, picture }
}

/// Até o fim da etiqueta, sem se enganar com um `>` entre aspas.
fn tag(html: &str) -> Option<&str> {
    let mut quote = None;
    for (at, letter) in html.char_indices().take(8_000) {
        match (quote, letter) {
            (None, '>') => return Some(&html[..at]),
            (None, '"' | '\'') => quote = Some(letter),
            (Some(open), _) if open == letter => quote = None,
            _ => {}
        }
    }
    None
}

fn attribute(tag: &str, wanted: &str) -> Option<String> {
    let mut rest = tag.split_once(|letter: char| letter.is_whitespace())?.1;
    loop {
        let (name, after) = rest.split_once('=')?;
        let name = name.split_whitespace().next_back()?;
        let after = after.trim_start();
        let (value, next) = match after.chars().next()? {
            quote @ ('"' | '\'') => after[1..].split_once(quote)?,
            _ => after.split_once(|letter: char| letter.is_whitespace()).unwrap_or((after, "")),
        };
        if name.eq_ignore_ascii_case(wanted) {
            return Some(value.to_owned());
        }
        rest = next;
    }
}

/// Troca os códigos da página pelas letras, e junta os espaços.
fn plain(text: &str) -> String {
    let mut clean = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        clean.push_str(&rest[..at]);
        rest = &rest[at..];
        let code = rest[1..].find(';').filter(|end| *end <= 8).map(|end| &rest[1..=end]);
        match code.and_then(|code| Some((letter(code)?, code.len()))) {
            Some((letter, len)) => {
                clean.push(letter);
                rest = &rest[len + 2..];
            }
            None => {
                clean.push('&');
                rest = &rest[1..];
            }
        }
    }
    clean.push_str(rest);
    clean.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn letter(code: &str) -> Option<char> {
    Some(match code {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "ndash" => '–',
        "mdash" => '—',
        "hellip" => '…',
        _ => {
            let number = code.strip_prefix('#')?;
            let number = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(number)?
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn previews_come_from_the_tags_of_the_page() {
        let html = r#"<!doctype html><head><title>Outro</title>
            <META content='Gol &amp; &quot;festa&quot; &#x1F431; a > b' property="og:title">
            <meta name=viewport content=width><meta property="og:image" content="https://a.com/x.jpg?a=1&amp;b=2" />
            <meta property="og:title" content="segundo">"#;
        assert_eq!(
            read(html),
            Head {
                title: Some("Gol & \"festa\" 🐱 a > b".into()),
                picture: Some("https://a.com/x.jpg?a=1&b=2".into())
            }
        );
        let simple = read("<TITLE lang=pt>  Só  o\n título </TITLE>");
        assert_eq!((simple.title.as_deref(), simple.picture), (Some("Só o título"), None));
    }

    #[test]
    fn broken_pages_are_harmless() {
        for html in [
            "",
            "<meta",
            "<meta property=",
            "<meta property=\"og:title",
            "<title>x",
            "&;&#;&#xffffffff;",
        ] {
            assert_eq!(read(html), Head::default(), "{html}");
        }
        assert_eq!(plain("a & b &naoexiste; &#0;"), "a & b &naoexiste; \u{0}");
        read(&"<meta ã='".repeat(5_000));
    }
}
