//! Pastas da pessoa no Linux, como o ambiente gráfico as descreve.

use std::path::{Path, PathBuf};

/// Lê `user-dirs.dirs`: `XDG_DOWNLOAD_DIR="$HOME/Transferências"`. `usual` é o nome em inglês, para
/// quando ele não diz nada.
pub fn find(list: &str, home: &Path, kind: &str, usual: &str) -> PathBuf {
    let start = format!("XDG_{kind}_DIR=");
    let line = list.lines().find_map(|line| line.trim().strip_prefix(&start));
    let value = line.map(|value| value.trim().trim_matches('"'));
    let folder = value.and_then(|value| match value.strip_prefix("$HOME") {
        // Só o `$HOME` quer dizer que a pessoa não tem uma pasta própria.
        Some(rest) => {
            let rest = rest.trim_matches('/');
            (!rest.is_empty()).then(|| home.join(rest))
        }
        None => value.starts_with('/').then(|| PathBuf::from(value)),
    });
    folder.unwrap_or_else(|| home.join(usual))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_folder_in_any_language() {
        let home = Path::new("/home/ana");
        let find = |list| find(list, home, "DOWNLOAD", "Downloads");
        let list =
            "# comentário\nXDG_DESKTOP_DIR=\"$HOME/Mesa\"\nXDG_DOWNLOAD_DIR=\"$HOME/Baixados\"";
        assert_eq!(find(list), home.join("Baixados"));
        assert_eq!(find("XDG_DOWNLOAD_DIR=\"/dados/baixados\""), Path::new("/dados/baixados"));
        for nothing in ["", "XDG_DOWNLOAD_DIR=\"$HOME/\"", "XDG_DOWNLOAD_DIR=\"relativa\""] {
            assert_eq!(find(nothing), home.join("Downloads"), "{nothing}");
        }
    }
}
