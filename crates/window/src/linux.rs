//! O que o programa pergunta ao ambiente gráfico do Linux, e o que o Mac responde do mesmo jeito.
#![allow(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(target_os = "linux")]
use crate::folders;
use crate::{Moment, Pasted, Pixels};

/// Hora e minuto no relógio da pessoa.
pub fn local_time() -> Option<(u16, u16)> {
    // SAFETY: `localtime_r` só escreve em `parts`, que começa zerado e vive durante a chamada.
    let parts = unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut parts = std::mem::zeroed();
        if libc::localtime_r(&raw const now, &raw mut parts).is_null() {
            return None;
        }
        parts
    };
    Some((parts.tm_hour.try_into().ok()?, parts.tm_min.try_into().ok()?))
}

/// Este instante, em segundos desde 1970, no relógio da pessoa.
pub fn local_moment(seconds: u64) -> Option<Moment> {
    let then = libc::time_t::try_from(seconds).ok()?;
    // SAFETY: `localtime_r` só escreve em `parts`, que começa zerado e vive durante a chamada.
    let parts = unsafe {
        let mut parts = std::mem::zeroed();
        if libc::localtime_r(&raw const then, &raw mut parts).is_null() {
            return None;
        }
        parts
    };
    Some(Moment {
        year: i64::from(parts.tm_year) + 1900,
        month: i64::from(parts.tm_mon) + 1,
        day: parts.tm_mday.into(),
        hour: parts.tm_hour.into(),
        minute: parts.tm_min.into(),
        second: parts.tm_sec.into(),
    })
}

/// Pasta de downloads da pessoa, no idioma dela.
pub fn downloads() -> Option<PathBuf> {
    folder("DOWNLOAD", "Downloads")
}

/// E a de vídeos.
pub fn videos() -> Option<PathBuf> {
    folder("VIDEOS", if cfg!(target_os = "macos") { "Movies" } else { "Videos" })
}

/// O Mac tem sempre os mesmos nomes, e mostra a pessoa os do idioma dela.
#[cfg(target_os = "macos")]
fn folder(_: &str, usual: &str) -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join(usual))
}

#[cfg(target_os = "linux")]
fn folder(kind: &str, usual: &str) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let config =
        std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home.join(".config"), Into::into);
    let list = std::fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    Some(folders::find(&list, &home, kind, usual))
}

/// Abre a pasta do arquivo. Não há um jeito comum a todos os ambientes de já selecioná-lo.
pub fn reveal(path: &Path) {
    #[cfg(target_os = "macos")]
    if Command::new("open").arg("-R").arg(path).status().is_ok_and(|it| it.success()) {
        return;
    }
    if let Some(folder) = path.parent() {
        open(folder.as_os_str());
    }
}

/// Abre um arquivo no programa que a pessoa usa para ele. Só para tipos que não executam nada.
pub fn open_file(path: &Path) {
    open(path.as_os_str());
}

/// Os arquivos ou a imagem que a pessoa copiou. Com texto junto, `None`: quem cola espera o texto.
pub fn paste() -> Option<Pasted> {
    let mut clipboard = arboard::Clipboard::new().ok()?;
    if let Ok(files) = clipboard.get().file_list()
        && !files.is_empty()
    {
        return Some(Pasted::Files(files));
    }
    if clipboard.get_text().is_ok_and(|text| !text.is_empty()) {
        return None;
    }
    let picture = clipboard.get_image().ok()?;
    let side = |side: usize| u32::try_from(side).ok();
    let size = (side(picture.width)?, side(picture.height)?);
    Some(Pasted::Pixels(Pixels { size, rgba: picture.bytes.into_owned() }))
}

/// O arquivo ou, quando há, a imagem dele: aqui só cabe um dos dois.
pub fn copy(path: &Path, picture: Option<&Pixels>) -> bool {
    use std::sync::{Mutex, PoisonError};

    use arboard::{Clipboard, ImageData};

    // No Linux, quem copiou entrega a cópia. Ela dura enquanto isto existir.
    static KEPT: Mutex<Option<Clipboard>> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.is_none() {
        *kept = Clipboard::new().ok();
    }
    let Some(clipboard) = kept.as_mut() else { return false };
    let done = match picture {
        Some(Pixels { size, rgba }) => clipboard.set_image(ImageData {
            width: size.0 as usize,
            height: size.1 as usize,
            bytes: rgba.into(),
        }),
        None => clipboard.set().file_list(&[path]),
    };
    done.is_ok()
}

/// Abre um link do chat no navegador da pessoa. Devolve se era mesmo um endereço da web.
pub fn open_link(link: &str) -> bool {
    let is_web = crate::is_web(link);
    if is_web {
        open(link.as_ref());
    }
    is_web
}

/// Abre uma página no navegador da pessoa. Só para endereços escritos no programa.
pub fn open_page(address: &'static str) {
    open(address.as_ref());
}

fn open(what: &std::ffi::OsStr) {
    let mut open = Command::new(if cfg!(target_os = "macos") { "open" } else { "xdg-open" });
    if let Some(display) = std::env::var_os(crate::KEPT_WAYLAND) {
        open.env("WAYLAND_DISPLAY", display);
    }
    if let Ok(mut opened) = open.arg(what).stdout(Stdio::null()).spawn() {
        // Sem esperar, o processo terminado ficaria na lista do sistema.
        std::thread::spawn(move || opened.wait());
    }
}

/// O Iced já segue o tema do sistema. Animação e contraste ainda não têm uma resposta comum.
#[cfg(target_os = "linux")]
pub const fn wants_animations() -> bool {
    true
}

#[cfg(target_os = "linux")]
pub const fn wants_contrast() -> bool {
    false
}

/// Aqui a janela já se abriu do jeito comum.
pub const fn show_quietly(_: u64) {}

/// No Linux é a pessoa que escolhe o que mostrar, em uma janela do sistema.
pub const fn hide_from_capture(_: u64) {}
