//! Negrito, itálico, código e spoiler, escritos com sinais no próprio texto. Um programa antigo mostra
//! os sinais, e nada se perde.

use std::ops::Range;

/// Como um pedaço do texto aparece.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Look {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    /// Qual spoiler da mensagem é este, a partir de zero.
    pub spoiler: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub range: Range<usize>,
    pub look: Look,
    /// Um bloco de código, em linhas só dele.
    pub block: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sign {
    Block,
    Code,
    Spoiler,
    Bold,
    Italic,
    /// O mesmo itálico, com o outro sinal.
    Under,
}

impl Sign {
    /// Os mais compridos antes: `**` não é dois `*`.
    const ALL: [Self; 6] =
        [Self::Block, Self::Code, Self::Spoiler, Self::Bold, Self::Italic, Self::Under];
    /// Os que a pessoa escolhe em um menu.
    pub const OFFERED: [Self; 4] = [Self::Bold, Self::Italic, Self::Code, Self::Spoiler];

    pub const fn text(self) -> &'static str {
        match self {
            Self::Block => "```",
            Self::Code => "`",
            Self::Spoiler => "||",
            Self::Bold => "**",
            Self::Italic => "*",
            Self::Under => "_",
        }
    }
}

struct Reader<'a> {
    text: &'a str,
    /// Links e marcações: um sinal dentro deles é parte deles.
    kept: &'a [Range<usize>],
    pieces: Vec<Piece>,
    spoilers: usize,
}

impl Reader<'_> {
    fn is_kept(&self, at: usize) -> bool {
        self.kept.iter().any(|range| range.contains(&at))
    }

    /// Onde fecha o que abriu. `from` é logo depois do sinal que abre.
    fn close(&self, sign: Sign, from: usize, end: usize) -> Option<usize> {
        let mark = sign.text();
        let mut at = from;
        while at < end {
            let mut next = self.text[at..end].find(mark)? + at;
            // Em `***assim***`, o último dos três é o do itálico, que está dentro.
            if sign == Sign::Bold && self.text[next + mark.len()..end].starts_with('*') {
                next += 1;
            }
            let after = next + mark.len();
            let inside = &self.text[from..next];
            let is_whole = match sign {
                Sign::Block => !inside.trim().is_empty(),
                Sign::Code => !inside.trim().is_empty() && !inside.contains('\n'),
                _ => {
                    let is_tight = inside.chars().next_back().is_some_and(|it| !it.is_whitespace());
                    // Em nome_de_arquivo, o sinal é uma letra como as outras.
                    let is_word = sign == Sign::Under
                        && self.text[after..end].chars().next().is_some_and(char::is_alphanumeric);
                    // O primeiro `*` de `**` fecha o negrito, e não o itálico.
                    let is_double = sign == Sign::Italic && self.text[after..end].starts_with('*');
                    if is_double {
                        at = after + 1;
                        continue;
                    }
                    is_tight && !is_word && !self.is_kept(next)
                }
            };
            if is_whole {
                return Some(next);
            }
            at = after;
        }
        None
    }

    fn opens(&self, at: usize, end: usize) -> Option<(Sign, usize)> {
        // Uma barra antes deixa o sinal como está.
        if self.is_kept(at) || self.text[..at].ends_with('\\') {
            return None;
        }
        Sign::ALL.into_iter().find_map(|sign| {
            let rest = self.text[at..end].strip_prefix(sign.text())?;
            let from = at + sign.text().len();
            if !matches!(sign, Sign::Block | Sign::Code) {
                let first = rest.chars().next();
                let is_loose = first.is_none_or(char::is_whitespace)
                    || (sign == Sign::Italic && first == Some('*'));
                let is_word = sign == Sign::Under
                    && self.text[..at].chars().next_back().is_some_and(char::is_alphanumeric);
                if is_loose || is_word {
                    return None;
                }
            }
            Some((sign, self.close(sign, from, end)?))
        })
    }

    fn put(&mut self, range: Range<usize>, look: Look, block: bool) {
        if !range.is_empty() {
            self.pieces.push(Piece { range, look, block });
        }
    }

    fn read(&mut self, range: Range<usize>, look: Look) {
        let (mut at, mut plain) = (range.start, range.start);
        while at < range.end {
            let Some((sign, close)) = self.opens(at, range.end) else {
                at += self.text[at..].chars().next().map_or(1, char::len_utf8);
                continue;
            };
            // Junto de um bloco, a quebra de linha já é o espaço entre os dois.
            let is_block = sign == Sign::Block;
            let before = &self.text[plain..at];
            let end = at - usize::from(is_block && before.ends_with('\n'));
            self.put(plain..end, look, false);
            let inside = at + sign.text().len()..close;
            match sign {
                Sign::Block => {
                    // As quebras de linha junto dos sinais não fazem parte do código.
                    let text = &self.text[inside.clone()];
                    let start = inside.start + usize::from(text.starts_with('\n'));
                    let end = inside.end - usize::from(text.ends_with('\n'));
                    self.put(start..end.max(start), Look { code: true, ..look }, true);
                }
                Sign::Code => self.put(inside, Look { code: true, ..look }, false),
                Sign::Bold => self.read(inside, Look { bold: true, ..look }),
                Sign::Italic | Sign::Under => self.read(inside, Look { italic: true, ..look }),
                Sign::Spoiler => {
                    let spoiler = look.spoiler.or(Some(self.spoilers));
                    self.spoilers += usize::from(look.spoiler.is_none());
                    self.read(inside, Look { spoiler, ..look });
                }
            }
            at = close + sign.text().len();
            at += usize::from(is_block && self.text[at..range.end].starts_with('\n'));
            plain = at;
        }
        self.put(plain..range.end, look, false);
    }
}

/// O texto em pedaços, sem os sinais. `kept` são os trechos em que um sinal não vale.
pub fn read(text: &str, kept: &[Range<usize>]) -> Vec<Piece> {
    let whole = 0..text.len();
    if !text.contains(['*', '_', '`', '|']) {
        return vec![Piece { range: whole, look: Look::default(), block: false }];
    }
    let mut reader = Reader { text, kept, pieces: Vec::new(), spoilers: 0 };
    reader.read(whole, Look::default());
    reader.pieces
}

/// O texto para um aviso ou uma citação: sem os sinais, e com os spoilers tapados.
pub fn plain(text: &str) -> String {
    let links = bandolargo_links::find(text);
    let mut hidden = None;
    read(text, &links).into_iter().fold(String::new(), |mut all, piece| {
        if piece.look.spoiler.is_none() {
            all.push_str(&text[piece.range]);
        } else if hidden != piece.look.spoiler {
            all.push_str("▒▒▒");
        }
        hidden = piece.look.spoiler;
        all
    })
}

/// Põe o sinal em volta do que está escrito. Sem nada escrito, os dois, para escrever no meio deles.
pub fn wrap(draft: &str, sign: Sign) -> String {
    let mark = sign.text();
    let words = draft.trim_end();
    let already = words.len() > 2 * mark.len() && words.starts_with(mark) && words.ends_with(mark);
    if already {
        return words[mark.len()..words.len() - mark.len()].to_owned();
    }
    format!("{mark}{words}{mark}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cada pedaço, com uma letra para cada coisa que ele é.
    fn shown(text: &str) -> Vec<String> {
        let links = bandolargo_links::find(text);
        let all = read(text, &links).into_iter().map(|piece| {
            let look = piece.look;
            let kinds = [
                (look.bold, "b"),
                (look.italic, "i"),
                (look.code, "c"),
                (piece.block, "B"),
                (look.spoiler.is_some(), "s"),
            ];
            let kinds: String = kinds.iter().filter(|(on, _)| *on).map(|(_, it)| *it).collect();
            format!("{kinds}:{}", &text[piece.range])
        });
        all.collect()
    }

    #[test]
    fn signs_become_looks() {
        for (text, expected) in [
            ("oi", vec![":oi"]),
            ("**forte** e *leve*", vec!["b:forte", ": e ", "i:leve"]),
            ("**um *dois* três**", vec!["b:um ", "bi:dois", "b: três"]),
            ("***tudo***", vec!["bi:tudo"]),
            ("`a * b` ok", vec!["c:a * b", ": ok"]),
            ("veja:\n```\nlet a = 1;\n```\nfim", vec![":veja:", "cB:let a = 1;", ":fim"]),
            ("o fim é ||**ela** sai||!", vec![":o fim é ", "bs:ela", "s: sai", ":!"]),
            ("_sim_", vec!["i:sim"]),
        ] {
            assert_eq!(shown(text), expected, "{text}");
        }
    }

    #[test]
    fn ordinary_words_stay_as_they_are() {
        for text in [
            "2 * 3 * 4",
            "nome_de_arquivo_longo",
            "**sem fim",
            "****",
            "||",
            "a || b || c",
            "`",
            "``",
            "* item\n* outro",
            "https://a.com/um_dois_tres*x*",
            "¯\\_(ツ)_/¯",
            "çé**",
        ] {
            assert_eq!(shown(text), [format!(":{text}")], "{text}");
        }
    }

    /// Nada do que se escreve derruba o programa, nem o faz esperar.
    #[test]
    fn anything_can_be_typed() {
        let signs = ["*", "_", "`", "|", "ç", " ", "\n", "a", "🐱"];
        let mut seed = 7_u32;
        for _ in 0..3000 {
            let mut text = String::new();
            for _ in 0..24 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                text.push_str(signs[(seed >> 16) as usize % signs.len()]);
            }
            let pieces = read(&text, &[]);
            assert!(pieces.windows(2).all(|it| it[0].range.end <= it[1].range.start), "{text:?}");
            pieces.iter().for_each(|it| assert!(!text[it.range.clone()].is_empty()));
            let _ = plain(&text);
        }
        let start = std::time::Instant::now();
        for long in ["*a ", "||a ", "**", "`a\n"] {
            let _ = read(&long.repeat(2000 / long.len()), &[]);
        }
        assert!(start.elapsed().as_millis() < 500, "{:?}", start.elapsed());
    }

    #[test]
    fn a_notice_hides_spoilers_and_signs() {
        assert_eq!(plain("**oi** ||o *vilão* é ele|| ok"), "oi ▒▒▒ ok");
        assert_eq!(wrap("oi ", Sign::Bold), "**oi**");
        assert_eq!(wrap("**oi**", Sign::Bold), "oi");
        assert_eq!(wrap("", Sign::Spoiler), "||||");
    }
}
