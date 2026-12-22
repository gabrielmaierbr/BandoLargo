//! Onde os dados ficam: ao lado do programa, para tudo caber em uma pasta que se leva embora.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

/// O que o sistema diz sobre o programa e a pessoa.
#[derive(Debug, Default)]
struct Surroundings {
    program: PathBuf,
    /// O arquivo do AppImage. O programa de dentro dele fica em uma pasta que não aceita escrita.
    appimage: Option<OsString>,
    data_home: Option<OsString>,
    home: Option<OsString>,
}

impl Surroundings {
    /// Se não der para escrever ao lado do programa, usa a pasta de dados da pessoa.
    fn choose(&self, is_writable: impl Fn(&Path) -> bool) -> Option<PathBuf> {
        let program = self.appimage.as_ref().map_or(&*self.program, Path::new);
        let folder = program.parent()?;
        if is_writable(folder) {
            return Some(folder.join("Data"));
        }
        let own = self.data_home.as_ref().map(PathBuf::from).filter(|path| path.is_absolute());
        let own = own.or_else(|| Some(Path::new(self.home.as_ref()?).join(".local/share")));
        // Sem outra opção, tenta ali mesmo, e a tela avisa se não gravar.
        Some(own.map_or_else(|| folder.join("Data"), |own| own.join("BandoLargo")))
    }
}

fn is_writable(folder: &Path) -> bool {
    let test = folder.join(format!(".bandolargo-{}", std::process::id()));
    let works = fs::write(&test, "").is_ok();
    let _ = fs::remove_file(test);
    works
}

pub fn data() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    if cfg!(windows) {
        return Some(program.parent()?.join("Data"));
    }
    let variable = |name| std::env::var_os(name).filter(|value| !value.is_empty());
    Surroundings {
        program,
        appimage: variable("APPIMAGE"),
        data_home: variable("XDG_DATA_HOME"),
        home: variable("HOME"),
    }
    .choose(is_writable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_stays_beside_the_program_when_it_can() {
        let root = std::env::temp_dir();
        let at = |name: &str| root.join(name);
        let inside = Surroundings {
            program: at("montado/usr/bin/BandoLargo"),
            appimage: Some(at("jogos/BandoLargo.AppImage").into()),
            data_home: None,
            home: Some(at("ana").into()),
        };
        assert_eq!(inside.choose(|_| true).unwrap(), at("jogos/Data"));
        assert_eq!(inside.choose(|_| false).unwrap(), at("ana/.local/share/BandoLargo"));
        let other = Surroundings { data_home: Some(at("dados").into()), ..inside };
        assert_eq!(other.choose(|_| false).unwrap(), at("dados/BandoLargo"));
        let plain = Surroundings { program: at("pasta/BandoLargo"), ..Surroundings::default() };
        assert_eq!(plain.choose(|_| true).unwrap(), at("pasta/Data"));
        assert_eq!(plain.choose(|_| false).unwrap(), at("pasta/Data"));
        assert!(is_writable(&root) && !is_writable(&at("não existe")));
    }
}
