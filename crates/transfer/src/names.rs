//! Nomes que servem em qualquer sistema.

/// Letras do nome, com a extensão.
const MOST: usize = 120;
/// O Windows não aceita estes, com qualquer extensão.
const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];
/// O que o sistema executa com dois cliques.
const PROGRAMS: [&str; 25] = [
    "exe", "msi", "msix", "appx", "bat", "cmd", "com", "scr", "pif", "ps1", "vbs", "vbe", "js",
    "jse", "wsf", "wsh", "hta", "lnk", "url", "reg", "jar", "cpl", "dll", "sh", "appimage",
];

/// Só o nome, sem pasta nem caracteres que algum sistema recuse. Nunca vazio.
pub fn clean_file_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let forbidden = |letter: char| {
        letter.is_control()
            || matches!(letter, '<' | '>' | ':' | '"' | '|' | '?' | '*')
            // Invertem o texto e disfarçam a extensão.
            || matches!(letter, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    let safe: String = last.chars().map(|c| if forbidden(c) { '_' } else { c }).collect();
    let safe = safe.trim().trim_end_matches(['.', ' ']);
    let (stem, extension) = match safe.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && extension.chars().count() <= 16 => {
            (stem, Some(extension))
        }
        _ => (safe, None),
    };
    let room = MOST - extension.map_or(0, |extension| extension.chars().count() + 1);
    let stem: String = stem.chars().take(room).collect();
    let stem = if stem.trim().is_empty() { "arquivo" } else { stem.trim_end() };
    let first = stem.split('.').next().unwrap_or_default();
    let is_reserved = RESERVED.iter().any(|name| name.eq_ignore_ascii_case(first.trim_end()));
    let stem = if is_reserved { format!("_{stem}") } else { stem.to_owned() };
    extension.map_or_else(|| stem.clone(), |extension| format!("{stem}.{extension}"))
}

/// Se o sistema executaria este arquivo.
pub fn is_program(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, extension)| {
        PROGRAMS.iter().any(|program| program.eq_ignore_ascii_case(extension.trim()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_never_leave_the_folder_and_work_everywhere() {
        for (given, expected) in [
            ("mapa v3.zip", "mapa v3.zip"),
            ("..\\..\\Windows\\System32\\mau.dll", "mau.dll"),
            ("/etc/passwd", "passwd"),
            ("C:\\Users\\x\\..", "arquivo"),
            ("..", "arquivo"),
            ("", "arquivo"),
            ("a:b?.txt", "a_b_.txt"),
            ("arquivo.txt:Zone.Identifier", "arquivo.txt_Zone.Identifier"),
            ("CON", "_CON"),
            ("nul.tar.gz", "_nul.tar.gz"),
            ("fim. . ", "fim"),
            ("foto\u{202e}gpj.exe", "foto_gpj.exe"),
            (".env", ".env"),
            ("ação 🐱.png", "ação 🐱.png"),
        ] {
            assert_eq!(clean_file_name(given), expected, "{given}");
        }
        let long = clean_file_name(&format!("{}.tar", "é".repeat(500)));
        assert!(long.chars().count() == MOST && long.ends_with("é.tar"));
    }

    #[test]
    fn programs_are_recognized() {
        assert!(is_program("jogo.EXE") && is_program("foto.png.scr") && is_program("a.lnk"));
        assert!(!is_program("foto.png") && !is_program("exe") && !is_program("leia.txt"));
    }
}
