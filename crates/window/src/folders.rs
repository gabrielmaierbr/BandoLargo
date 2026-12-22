//! Pastas da pessoa no Linux, como o ambiente gráfico as descreve.

use std::path::{Path, PathBuf};

/// Lê `user-dirs.dirs`: `XDG_DOWNLOAD_DIR="$HOME/Transferências"`.
pub fn downloads(list: &str, home: &Path) -> PathBuf {
    let line = list.lines().find_map(|line| line.trim().strip_prefix("XDG_DOWNLOAD_DIR="));
    let value = line.map(|value| value.trim().trim_matches('"'));
    let folder = value.and_then(|value| match value.strip_prefix("$HOME") {
        // Só o `$HOME` quer dizer que a pessoa não tem uma pasta própria.
        Some(rest) => {
            let rest = rest.trim_matches('/');
            (!rest.is_empty()).then(|| home.join(rest))
        }
        None => value.starts_with('/').then(|| PathBuf::from(value)),
    });
    folder.unwrap_or_else(|| home.join("Downloads"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_folder_in_any_language() {
        let home = Path::new("/home/ana");
        let find = |list| downloads(list, home);
        let list =
            "# comentário\nXDG_DESKTOP_DIR=\"$HOME/Mesa\"\nXDG_DOWNLOAD_DIR=\"$HOME/Baixados\"";
        assert_eq!(find(list), home.join("Baixados"));
        assert_eq!(find("XDG_DOWNLOAD_DIR=\"/dados/baixados\""), Path::new("/dados/baixados"));
        for nothing in ["", "XDG_DOWNLOAD_DIR=\"$HOME/\"", "XDG_DOWNLOAD_DIR=\"relativa\""] {
            assert_eq!(find(nothing), home.join("Downloads"), "{nothing}");
        }
    }
}
