//! O que está em primeiro plano, e como reabrir o programa com permissão de administrador.
#![allow(unsafe_code)]

use windows::Win32::Foundation::{CloseHandle, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, SW_SHOWNORMAL,
};
use windows::core::{HSTRING, PWSTR, w};

/// Processo que ocupa a tela inteira em primeiro plano.
pub fn fullscreen() -> Option<u32> {
    let mut monitor =
        MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..MONITORINFO::default() };
    let (mut window, mut process) = (RECT::default(), 0);
    // SAFETY: os ponteiros são de variáveis locais vivas durante cada chamada. Uma janela que
    // feche no meio do caminho só faz a consulta falhar.
    unsafe {
        let handle = GetForegroundWindow();
        GetWindowRect(handle, &raw mut window).ok()?;
        let screen = MonitorFromWindow(handle, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(screen, &raw mut monitor).ok().ok()?;
        GetWindowThreadProcessId(handle, Some(&raw mut process));
    }
    let screen = monitor.rcMonitor;
    let covers = window.left <= screen.left
        && window.top <= screen.top
        && window.right >= screen.right
        && window.bottom >= screen.bottom;
    (covers && process != 0 && process != std::process::id()).then_some(process)
}

/// Nome do arquivo do programa, sem a pasta.
pub fn name(process: u32) -> Option<String> {
    let mut path = [0_u16; 1024];
    let mut len = path.len() as u32;
    // SAFETY: `len` informa o espaço de `path`, e o processo aberto é fechado em seguida.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, process).ok()?;
        let result = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &raw mut len,
        );
        let _ = CloseHandle(handle);
        result.ok()?;
    }
    let path = String::from_utf16_lossy(path.get(..len as usize)?);
    path.rsplit('\\').next().map(str::to_owned)
}

/// Abre outra cópia do programa como administrador. O Windows pergunta à pessoa, e o resultado
/// é falso se ela recusar.
pub fn restart_as_administrator(arguments: &str) -> bool {
    let Ok(program) = std::env::current_exe() else { return false };
    let (program, arguments) = (HSTRING::from(program.as_path()), HSTRING::from(arguments));
    // SAFETY: os textos vivem durante a chamada.
    let result =
        unsafe { ShellExecuteW(None, w!("runas"), &program, &arguments, None, SW_SHOWNORMAL) };
    // Até 32 são códigos de erro.
    result.0 as usize > 32
}
