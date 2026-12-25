//! Versões novas do programa: procurar, avisar e trocar.

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use nekoyobu_updater::{Updater, launch};

use nekoyobu_window::HIDDEN;

use crate::tray;

/// Intervalo entre as procuras com o programa aberto.
pub const EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// Espera depois de uma falha, que costuma ser passageira.
pub const RETRY: Duration = Duration::from_secs(10 * 60);

/// Versão deste programa.
pub fn version() -> &'static str {
    option_env!("NEKO_TEST_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
}

pub fn updater() -> Option<Updater> {
    let updater = Updater::new(version())?;
    #[cfg(windows)]
    {
        use std::path::{Path, PathBuf};
        use std::sync::LazyLock;
        /// Instalado para todas as contas: o que se baixa espera na pasta desta.
        static OWN: LazyLock<Option<PathBuf>> = LazyLock::new(|| {
            let local = std::env::var_os("LOCALAPPDATA").filter(|_| nekoyobu_window::is_guarded());
            Some(Path::new(&local?).join("Nekoyobu-atualizacao"))
        });
        if let Some(folder) = &*OWN {
            return Some(updater.guarded(folder.clone()));
        }
    }
    Some(updater)
}

/// Aberto como administrador, só para trocar o programa de todas as contas pelo que esta pessoa
/// baixou. A opção seguinte diz onde.
#[cfg(windows)]
pub const SWAP: &str = "--trocar-para-todos";

/// Verdadeiro se trocou.
#[cfg(windows)]
pub fn swap_for_everyone(from: &str) -> bool {
    let Some(updater) = Updater::new(version()) else { return false };
    let Ok(version) = updater.adopt(std::path::Path::new(from)) else { return false };
    nekoyobu_window::forget_later(&updater.leftover());
    nekoyobu_window::note_version(&version);
    true
}

/// Ao abrir: troca pela versão já baixada, se houver. Verdadeiro quando ela assumiu, e este
/// programa deve fechar.
pub fn take_over() -> bool {
    let Some(updater) = updater() else { return false };
    // Aberta pelo sistema, escondida, a nova também abre assim.
    let hidden = std::env::args().skip(1).any(|word| word == HIDDEN);
    let words = if hidden { &[HIDDEN][..] } else { &[] };
    // Pedir a permissão do Windows, só quando a pessoa manda instalar.
    if !updater.is_guarded() && updater.ready().is_some() && install(&updater, words) {
        return true;
    }
    updater.clean_up();
    #[cfg(windows)]
    nekoyobu_window::note_version(version());
    false
}

/// Troca e abre a versão nova. Falso quando não deu, e tudo fica como estava.
pub fn install(updater: &Updater, words: &[&str]) -> bool {
    // A nova precisa encontrar o lugar livre.
    tray::release();
    #[cfg(windows)]
    let done = if updater.is_guarded() {
        let order = format!("{SWAP} \"{}\"", updater.waiting().display());
        let is_swapped = nekoyobu_window::run_as_administrator(&order);
        if is_swapped {
            updater.clear();
        }
        is_swapped && updater.start(words).is_ok()
    } else {
        updater.install(words).is_ok()
    };
    #[cfg(not(windows))]
    let done = updater.install(words).is_ok();
    if !done {
        tray::claim();
    }
    done
}

/// Aberto para usar a conta que está ao lado do programa.
pub const ADOPT: &str = "--usar-conta-ao-lado";

static AGAIN: Mutex<Option<&[&str]>> = Mutex::new(None);

/// Ao fechar, abre de novo com estas opções.
pub fn come_back(words: &'static [&str]) {
    *AGAIN.lock().unwrap_or_else(PoisonError::into_inner) = Some(words);
}

/// A última coisa que o programa faz.
pub fn follow_through() {
    let words = AGAIN.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(words) = words {
        tray::release();
        let _ = launch(words);
    }
}

/// O que se sabe sobre versões novas.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Unknown,
    /// Esta compilação não se atualiza.
    Unavailable,
    Checking,
    Latest,
    Failed,
    /// Há uma mais nova, que a pessoa pode baixar.
    Found(String),
    /// Vindo, em porcentagem.
    Downloading(String, u8),
    /// Baixada e conferida: falta reiniciar.
    Ready(String),
    NotInstalled,
}

/// Só procura.
pub fn look() -> Status {
    let Some(updater) = updater() else { return Status::Unavailable };
    match updater.check() {
        Ok(None) => Status::Latest,
        Ok(Some(version)) if updater.ready().as_ref() == Some(&version) => Status::Ready(version),
        Ok(Some(version)) => Status::Found(version),
        Err(_) => Status::Failed,
    }
}

/// Quanto já veio, em porcentagem.
static PROGRESS: AtomicU8 = AtomicU8::new(0);

pub fn progress() -> u8 {
    PROGRESS.load(Ordering::Relaxed)
}

/// Baixa a versão mais nova. Pode levar minutos.
pub fn download() -> Status {
    let Some(updater) = updater() else { return Status::Unavailable };
    PROGRESS.store(0, Ordering::Relaxed);
    let progress = |here: u64, all: u64| {
        let part = u8::try_from(here * 100 / all.max(1)).unwrap_or(100);
        PROGRESS.store(part, Ordering::Relaxed);
    };
    match updater.fetch(&progress) {
        Ok(None) => Status::Latest,
        Ok(Some(version)) => Status::Ready(version),
        Err(_) => Status::Failed,
    }
}
