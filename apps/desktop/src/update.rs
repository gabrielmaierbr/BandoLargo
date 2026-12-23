//! Versões novas do programa: procurar, avisar e trocar.

use std::time::Duration;

use bandolargo_updater::Updater;

use crate::tray;

/// Intervalo entre as procuras com o programa aberto.
pub const EVERY: Duration = Duration::from_secs(6 * 60 * 60);
/// Espera depois de uma falha, que costuma ser passageira.
pub const RETRY: Duration = Duration::from_secs(10 * 60);

/// Versão deste programa.
pub fn version() -> &'static str {
    option_env!("BANDO_TEST_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"))
}

pub fn updater() -> Option<Updater> {
    Updater::new(version())
}

/// Ao abrir: troca pela versão já baixada, se houver. Verdadeiro quando ela assumiu, e este
/// programa deve fechar.
pub fn take_over() -> bool {
    let Some(updater) = updater() else { return false };
    if updater.ready().is_some() && install(&updater) {
        return true;
    }
    updater.clean_up();
    false
}

/// Troca e abre a versão nova. Falso quando não deu, e tudo fica como estava.
pub fn install(updater: &Updater) -> bool {
    // A nova precisa encontrar o lugar livre.
    tray::release();
    let done = updater.install().is_ok();
    if !done {
        tray::claim();
    }
    done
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
    Ready(String),
    NotInstalled,
}

/// Procura e baixa. Pode levar minutos.
pub fn look() -> Status {
    match updater().map(|updater| updater.fetch()) {
        None => Status::Unavailable,
        Some(Ok(None)) => Status::Latest,
        Some(Ok(Some(version))) => Status::Ready(version),
        Some(Err(_)) => Status::Failed,
    }
}
