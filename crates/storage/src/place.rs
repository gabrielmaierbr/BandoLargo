//! Onde os dados ficam: na pasta da pessoa, para qualquer cópia do programa abrir a mesma conta.
//!
//! Até a 0.12.3 eles ficavam em `Data`, ao lado do programa. Na primeira vez, os de lá vêm para cá.
//! Com um arquivo `portatil.txt` ao lado do programa, continuam ao lado dele.
//!
//! A pasta tem o nome do programa. Se ele mudar, a de quem já a tem continua sendo a mesma: nada é
//! levado de lugar, e os caminhos salvos nas preferências continuam certos.

use std::ffi::OsString;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;
use std::{fs, thread};

const PORTABLE: &str = "portatil.txt";
/// Dentro da pasta de uma conta que a pessoa não quis usar.
const IGNORED: &str = "ignorada.txt";
/// Versões baixadas pelos programas antigos. Não são dados da pessoa.
const UPDATE: &str = "Update";

/// O que o sistema diz sobre o programa e a pessoa.
#[derive(Debug, Default)]
struct Surroundings {
    program: PathBuf,
    /// O arquivo do AppImage. O programa de dentro dele fica em uma pasta que não aceita escrita.
    appimage: Option<OsString>,
    /// `%APPDATA%` no Windows, e `XDG_DATA_HOME` no Linux.
    data_home: Option<OsString>,
    home: Option<OsString>,
    is_windows: bool,
    is_mac: bool,
}

/// Os lugares possíveis. Sem um da pessoa, vale o que está ao lado do programa.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Places {
    beside: PathBuf,
    own: Option<PathBuf>,
}

impl Surroundings {
    fn read() -> Option<Self> {
        let variable = |name| std::env::var_os(name).filter(|value| !value.is_empty());
        Some(Self {
            program: std::env::current_exe().ok()?,
            appimage: variable("APPIMAGE"),
            data_home: variable(if cfg!(windows) { "APPDATA" } else { "XDG_DATA_HOME" }),
            home: variable("HOME"),
            is_windows: cfg!(windows),
            is_mac: cfg!(target_os = "macos"),
        })
    }

    fn places(&self, is_portable: impl Fn(&Path) -> bool) -> Option<Places> {
        let program = self.appimage.as_ref().map_or(&*self.program, Path::new);
        // No Mac o programa que a pessoa vê é a pasta `.app`, e ele fica dentro dela.
        let bundle = program.ancestors().find(|it| it.extension().is_some_and(|it| it == "app"));
        let program = bundle.filter(|_| self.is_mac).unwrap_or(program);
        let folder = program.parent()?;
        let beside = folder.join("Data");
        if is_portable(folder) {
            return Some(Places { beside, own: None });
        }
        let own = self.data_home.as_ref().map(PathBuf::from).filter(|path| path.is_absolute());
        let own = if self.is_windows {
            own.map(|own| brand::find(|brand| own.join(brand.name).join("Data")))
        } else if self.is_mac {
            let home =
                self.home.as_ref().map(|it| Path::new(it).join("Library/Application Support"));
            home.map(|home| home.join(brand::NOW.name))
        } else {
            let own = own.or_else(|| Some(Path::new(self.home.as_ref()?).join(".local/share")));
            own.map(|own| brand::find(|brand| own.join(brand.name)))
        };
        Some(Places { beside, own })
    }
}

/// Ao desenvolver, tudo fica ao lado do executável de teste: nunca na conta de verdade.
fn places() -> Option<Places> {
    let is_portable = |folder: &Path| cfg!(debug_assertions) || folder.join(PORTABLE).exists();
    Surroundings::read()?.places(is_portable)
}

impl Places {
    fn data(&self) -> &Path {
        self.own.as_deref().unwrap_or(&self.beside)
    }

    /// Prepara a pasta. Com `adopts`, a conta ao lado do programa toma o lugar da que está em uso,
    /// que fica guardada com outro nome.
    fn settle(&self, adopts: bool) -> io::Result<()> {
        let Some(own) = &self.own else { return Ok(()) };
        if !has_settings(&self.beside) || (has_settings(own) && !adopts) {
            return Ok(());
        }
        // Copiada inteira antes de valer: uma queda no meio não deixa uma conta pela metade.
        let draft = sibling(own, "novo");
        let _ = fs::remove_dir_all(&draft);
        copy(&self.beside, &draft)?;
        let _ = fs::remove_file(draft.join(IGNORED));
        let mut aside = None;
        if own.exists() {
            let old = (1..).map(|number| sibling(own, &format!("anterior {number}")));
            let old =
                old.into_iter().find(|path| !path.exists()).ok_or(ErrorKind::AlreadyExists)?;
            rename(own, &old)?;
            aside = Some(old);
        }
        if let Err(error) = rename(&draft, own) {
            // Tudo como estava.
            if let Some(old) = aside {
                rename(&old, own)?;
            }
            return Err(error);
        }
        remove_copied(&self.beside, own);
        Ok(())
    }

    fn other(&self) -> Option<&Path> {
        let is_other = self.own.is_some()
            && self.beside.join("Settings").join("identity.toml").exists()
            && !self.beside.join(IGNORED).exists();
        is_other.then_some(&self.beside)
    }
}

/// `Data` vira `Data novo`, na mesma pasta.
fn sibling(path: &Path, word: &str) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{name} {word}"))
}

fn has_settings(data: &Path) -> bool {
    let settings = data.join("Settings");
    ["interface.toml", "identity.toml"].iter().any(|name| settings.join(name).exists())
}

/// Um antivírus, ou o programa que está fechando, pode segurar a pasta por um instante.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let mut result = fs::rename(from, to);
    for _ in 0..20 {
        if result.is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(100));
        result = fs::rename(from, to);
    }
    result
}

fn entries(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let all = fs::read_dir(folder)?.map(|entry| entry.map(|entry| entry.path()));
    let mut all: Vec<_> = all.collect::<io::Result<_>>()?;
    all.retain(|path| path.file_name().is_some_and(|name| name != UPDATE));
    Ok(all)
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for path in entries(from)? {
        let target = to.join(path.file_name().unwrap_or_default());
        if path.is_dir() {
            copy(&path, &target)?;
        } else {
            fs::copy(&path, &target)?;
            fs::OpenOptions::new().write(true).open(&target)?.sync_all()?;
        }
    }
    Ok(())
}

/// Apaga daqui só o que chegou igual lá.
fn remove_copied(from: &Path, to: &Path) {
    for path in entries(from).unwrap_or_default() {
        let target = to.join(path.file_name().unwrap_or_default());
        if path.is_dir() {
            remove_copied(&path, &target);
        } else if matches!((fs::read(&path), fs::read(target)), (Ok(old), Ok(new)) if old == new) {
            let _ = fs::remove_file(path);
        }
    }
    // Só some se estiver vazia.
    let _ = fs::remove_dir(from);
}

/// A mudança não deu certo: por ora, os dados continuam ao lado do programa.
static STAYED: AtomicBool = AtomicBool::new(false);

/// A do perfil aberto, quando não é o primeiro.
static CHOSEN: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Passa a usar a pasta deste perfil. Ver [`crate::profiles`].
pub fn choose(id: &str) {
    let folder = root().map(|root| crate::profiles::folder(&root, id));
    *CHOSEN.lock().unwrap_or_else(PoisonError::into_inner) = folder;
}

/// A pasta dos dados do perfil em uso. Não mexe em nada.
pub fn data() -> Option<PathBuf> {
    CHOSEN.lock().unwrap_or_else(PoisonError::into_inner).clone().or_else(root)
}

/// Para testes: outra pasta no lugar da verdadeira.
static PRETENDED: Mutex<Option<PathBuf>> = Mutex::new(None);

#[doc(hidden)]
pub fn pretend(root: PathBuf) {
    *PRETENDED.lock().unwrap_or_else(PoisonError::into_inner) = Some(root);
}

/// A do primeiro perfil, onde estão também os outros.
pub fn root() -> Option<PathBuf> {
    let pretended = PRETENDED.lock().unwrap_or_else(PoisonError::into_inner).clone();
    if pretended.is_some() {
        return pretended;
    }
    let places = places()?;
    let stayed = STAYED.load(Ordering::Relaxed);
    Some(if stayed { places.beside } else { places.data().to_owned() })
}

/// Traz os dados que ainda estão ao lado do programa. Chamar uma vez, antes de ler qualquer coisa, e
/// só com uma cópia aberta. Se não der, tudo continua onde estava.
///
/// # Errors
/// Quando a pasta da pessoa não aceita escrita, ou outro programa segura uma delas.
pub fn settle(adopts: bool) -> io::Result<()> {
    let Some(places) = places() else { return Ok(()) };
    let result = places.settle(adopts);
    let is_lost = result.is_err() && !has_settings(places.data());
    STAYED.store(is_lost, Ordering::Relaxed);
    result
}

/// Outra conta, ao lado deste programa, que não é a que está em uso.
pub fn other() -> Option<PathBuf> {
    let is_here = STAYED.load(Ordering::Relaxed);
    places()?.other().filter(|_| !is_here).map(Path::to_owned)
}

/// Não fala mais dela.
pub fn ignore_other() {
    if let Some(other) = other() {
        let _ = fs::write(other.join(IGNORED), "");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("turma-lugar-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        root
    }

    fn write(path: PathBuf, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn data_lives_with_the_person_and_not_with_the_program() {
        let root = root("nomes");
        let at = |name: &str| root.join(name);
        let own = |around: &Surroundings| around.places(|_| false).unwrap().own;
        let linux = Surroundings {
            program: at("montado/usr/bin/Nekoyobu"),
            appimage: Some(at("jogos/Nekoyobu.AppImage").into()),
            home: Some(at("ana").into()),
            ..Surroundings::default()
        };
        assert_eq!(own(&linux), Some(at("ana/.local/share").join(brand::NOW.name)));
        assert_eq!(linux.places(|_| false).unwrap().beside, at("jogos/Data"));
        let linux = Surroundings { data_home: Some(at("dados").into()), ..linux };
        assert_eq!(own(&linux), Some(at("dados").join(brand::NOW.name)));
        let windows = Surroundings { is_windows: true, ..linux };
        assert_eq!(own(&windows), Some(at("dados").join(brand::NOW.name).join("Data")));
        // Quem já tinha a do outro nome continua nela.
        let old = at("dados").join(brand::OTHER.name).join("Data");
        fs::create_dir_all(&old).unwrap();
        assert_eq!(own(&windows), Some(old));
        fs::remove_dir_all(&root).unwrap();
        let mac = Surroundings {
            program: at("Aplicativos/Nekoyobu.app/Contents/MacOS/Nekoyobu"),
            home: Some(at("ana").into()),
            is_mac: true,
            ..Surroundings::default()
        };
        assert_eq!(own(&mac), Some(at("ana/Library/Application Support").join(brand::NOW.name)));
        assert_eq!(mac.places(|_| false).unwrap().beside, at("Aplicativos/Data"));
        // Ao lado do programa, quando a pessoa pede ou não há outro lugar.
        let portable = windows.places(|folder| folder == at("jogos")).unwrap();
        assert_eq!(portable.data(), at("jogos/Data"));
        let lost = Surroundings { data_home: None, ..windows };
        assert_eq!(lost.places(|_| false).unwrap().data(), at("jogos/Data"));
    }

    #[test]
    fn the_account_beside_the_program_moves_in_whole() {
        let root = root("muda");
        let places =
            Places { beside: root.join("programa/Data"), own: Some(root.join("turma/Data")) };
        // Sem nada para trazer, nada é criado.
        places.settle(false).unwrap();
        assert!(!root.exists());
        for (name, text) in [
            ("Settings/interface.toml", "nickname = \"Ana\""),
            ("Settings/identity.toml", "a"),
            ("Record/2026-12-23.log", "registro"),
            ("Update/previous", "programa velho"),
        ] {
            write(places.beside.join(name), text);
        }
        // Sobras de uma tentativa que não terminou.
        write(root.join("turma/Data novo/Settings/interface.toml"), "metade");
        places.settle(false).unwrap();
        let read = |name: &str| fs::read_to_string(places.data().join(name)).unwrap();
        assert_eq!(read("Settings/interface.toml"), "nickname = \"Ana\"");
        assert_eq!(read("Record/2026-12-23.log"), "registro");
        assert!(!places.data().join("Update").exists() && !root.join("turma/Data novo").exists());
        // Do lado do programa só sobra o que é do atualizador antigo.
        assert!(!has_settings(&places.beside) && places.beside.join("Update/previous").exists());
        assert!(places.other().is_none());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_second_account_only_takes_over_when_asked() {
        let root = root("outra");
        let own = root.join("turma/Data");
        let places = Places { beside: root.join("programa/Data"), own: Some(own.clone()) };
        write(own.join("Settings/identity.toml"), "ana");
        write(places.beside.join("Settings/identity.toml"), "leo");
        places.settle(false).unwrap();
        let who = |data: &Path| fs::read_to_string(data.join("Settings/identity.toml")).unwrap();
        assert_eq!((who(&own), who(&places.beside)), ("ana".into(), "leo".into()));
        assert_eq!(places.other(), Some(&*places.beside));
        fs::write(places.beside.join(IGNORED), "").unwrap();
        assert!(places.other().is_none());
        // Pedida, ela entra, e a que estava em uso continua guardada.
        places.settle(true).unwrap();
        assert_eq!(who(&own), "leo");
        assert_eq!(who(&root.join("turma/Data anterior 1")), "ana");
        assert!(!own.join(IGNORED).exists() && !has_settings(&places.beside));
        write(places.beside.join("Settings/identity.toml"), "bia");
        places.settle(true).unwrap();
        assert_eq!(
            (who(&own), who(&root.join("turma/Data anterior 2"))),
            ("bia".into(), "leo".into())
        );
        fs::remove_dir_all(root).unwrap();
    }
}
