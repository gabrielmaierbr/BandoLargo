//! O programa instalado: a troca de versão com a permissão de um administrador, e o que o Windows
//! mostra em Aplicativos instalados.
#![allow(unsafe_code)] // Chamadas diretas ao Windows.

use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_SZ, RRF_RT_REG_SZ, RegGetValueW,
    RegSetKeyValueW,
};
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{HSTRING, PCWSTR, w};

/// Onde o instalador anota o programa. O número é o `AppId` dele, em `instalador/nekoyobu.iss`.
const NOTE: PCWSTR = w!(
    "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\{7E3C5B0A-52B1-4C8F-9B57-9D0B7C6E4A21}_is1"
);

/// A pasta deste programa só aceita um administrador.
pub fn is_guarded() -> bool {
    let Some(folder) = folder() else { return false };
    let probe = folder.join(format!("nekoyobu-{}.tmp", std::process::id()));
    let made = std::fs::OpenOptions::new().write(true).create_new(true).open(&probe);
    match made {
        Ok(file) => {
            drop(file);
            let _ = std::fs::remove_file(probe);
            false
        }
        Err(error) => error.kind() == std::io::ErrorKind::PermissionDenied,
    }
}

fn folder() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.to_owned())
}

/// Abre este programa como administrador, com estas opções, e espera ele acabar. O Windows pergunta
/// à pessoa. Verdadeiro se ela deixou e deu certo.
pub fn run_as_administrator(words: &str) -> bool {
    let Ok(program) = std::env::current_exe() else { return false };
    let (program, words) = (HSTRING::from(program.as_path()), HSTRING::from(words));
    let mut about = SHELLEXECUTEINFOW {
        cbSize: u32::try_from(size_of::<SHELLEXECUTEINFOW>()).unwrap_or_default(),
        fMask: SEE_MASK_NOCLOSEPROCESS,
        hwnd: HWND::default(),
        lpVerb: w!("runas"),
        lpFile: PCWSTR(program.as_ptr()),
        lpParameters: PCWSTR(words.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    let mut code = 1;
    // SAFETY: os textos vivem até o fim, e o processo aberto é solto uma vez.
    unsafe {
        if ShellExecuteExW(&raw mut about).is_err() || about.hProcess.is_invalid() {
            return false;
        }
        WaitForSingleObject(about.hProcess, INFINITE);
        let _ = GetExitCodeProcess(about.hProcess, &raw mut code);
        let _ = CloseHandle(about.hProcess);
    }
    code == 0
}

/// Apaga na próxima vez em que o computador ligar. Só um administrador consegue.
pub fn forget_later(file: &Path) {
    // SAFETY: o texto vive durante a chamada.
    let _ =
        unsafe { MoveFileExW(&HSTRING::from(file), PCWSTR::null(), MOVEFILE_DELAY_UNTIL_REBOOT) };
}

fn read(root: HKEY, name: PCWSTR) -> Option<String> {
    let mut text = vec![0_u16; 1024];
    let mut size = u32::try_from(size_of_val(&text[..])).ok()?;
    // SAFETY: `size` diz quantos bytes cabem em `text`, e volta com quantos foram escritos.
    let answer = unsafe {
        let to = Some(text.as_mut_ptr().cast());
        RegGetValueW(root, NOTE, name, RRF_RT_REG_SZ, None, to, Some(&raw mut size))
    };
    answer.ok().ok()?;
    let end = text.iter().position(|letter| *letter == 0)?;
    String::from_utf16(&text[..end]).ok()
}

/// O programa se atualizou sozinho: a versão em Aplicativos instalados acompanha. Sem instalador, não
/// há o que mudar.
pub fn note_version(version: &str) {
    let Some(folder) = folder() else { return };
    for root in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let is_ours = read(root, w!("InstallLocation"))
            .is_some_and(|place| Path::new(place.trim_end_matches('\\')) == folder);
        if !is_ours || read(root, w!("DisplayVersion")).as_deref() == Some(version) {
            continue;
        }
        let text: Vec<u16> = version.encode_utf16().chain([0]).collect();
        let size = u32::try_from(size_of_val(&text[..])).unwrap_or_default();
        // SAFETY: `size` são os bytes de `text`, que vive durante a chamada.
        let _ = unsafe {
            let data = Some(text.as_ptr().cast());
            RegSetKeyValueW(root, NOTE, w!("DisplayVersion"), REG_SZ.0, data, size)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_of_this_person_needs_no_permission() {
        assert!(!is_guarded());
        // Não instalado, nada muda.
        note_version("9.9.9");
        assert_ne!(read(HKEY_CURRENT_USER, w!("DisplayVersion")).as_deref(), Some("9.9.9"));
    }
}
