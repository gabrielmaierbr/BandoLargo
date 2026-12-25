#![allow(unsafe_code)] // Consulta da área de trabalho ao Windows.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::{FILETIME, HWND, POINT, RECT, SYSTEMTIME};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
    MonitorFromPoint, MonitorFromRect,
};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI,
    SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Shell::{
    FOLDERID_Downloads, FOLDERID_Videos, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST, SW_SHOWNORMAL,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetWindowDisplayAffinity, SystemParametersInfoW,
    WDA_EXCLUDEFROMCAPTURE,
};
use windows::core::{BOOL, w};

use crate::{Moment, Size, WorkArea};

/// Daqui em diante, o Windows recusa bibliotecas vindas da rede ou de lugares em que qualquer programa
/// sem confiança pode escrever. Se uma falha deixasse alguém dar ordens ao programa, trazer mais
/// código de fora ficaria mais difícil.
pub fn harden() {
    use windows::Win32::System::SystemServices::PROCESS_MITIGATION_IMAGE_LOAD_POLICY;
    use windows::Win32::System::Threading::{
        PROCESS_MITIGATION_POLICY, SetProcessMitigationPolicy,
    };
    /// `NoRemoteImages` e `NoLowMandatoryLabelImages`.
    const FLAGS: u32 = 0b11;
    /// `ProcessImageLoadPolicy`.
    const POLICY: PROCESS_MITIGATION_POLICY = PROCESS_MITIGATION_POLICY(10);
    let mut policy = PROCESS_MITIGATION_IMAGE_LOAD_POLICY::default();
    policy.Anonymous.Flags = FLAGS;
    let size = std::mem::size_of_val(&policy);
    // SAFETY: a política vive até o fim da chamada, e o tamanho é o dela.
    let _ = unsafe { SetProcessMitigationPolicy(POLICY, (&raw const policy).cast(), size) };
}

/// Prepara a thread da janela, antes de tudo. Ao voltar para uma chamada, o som é aberto antes da
/// janela e deixaria a thread em um modo em que o Windows não a aceita: o programa fecharia.
pub fn claim_thread() {
    // SAFETY: sem parâmetros. Vale até o programa fechar, e a janela só soma mais um pedido igual.
    let _ = unsafe { windows::Win32::System::Ole::OleInitialize(None) };
}

/// Hora e minuto no relógio da pessoa.
pub fn local_time() -> Option<(u16, u16)> {
    // SAFETY: sem parâmetros. Devolve uma cópia.
    let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    Some((now.wHour, now.wMinute))
}

/// Este instante, em segundos desde 1970, no relógio da pessoa.
pub fn local_moment(seconds: u64) -> Option<Moment> {
    // O Windows conta em décimos de microssegundo, desde 1601.
    let ticks = seconds.checked_add(11_644_473_600)?.checked_mul(10_000_000)?;
    let then = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut universal, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: os três vivem durante as chamadas.
    unsafe {
        FileTimeToSystemTime(&raw const then, &raw mut universal).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &raw const universal, &raw mut local).ok()?;
    }
    Some(Moment {
        year: local.wYear.into(),
        month: local.wMonth.into(),
        day: local.wDay.into(),
        hour: local.wHour.into(),
        minute: local.wMinute.into(),
        second: local.wSecond.into(),
    })
}

/// Pasta de downloads da pessoa, mesmo que ela a tenha mudado de lugar.
pub fn downloads() -> Option<PathBuf> {
    folder(&FOLDERID_Downloads)
}

/// E a de vídeos.
pub fn videos() -> Option<PathBuf> {
    folder(&FOLDERID_Videos)
}

fn folder(id: &windows::core::GUID) -> Option<PathBuf> {
    // SAFETY: o texto devolvido é lido uma vez e liberado em seguida.
    unsafe {
        let path = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok()?;
        let copy = path.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(path.0.cast_const().cast()));
        copy
    }
}

/// Abre a pasta com o arquivo selecionado, sem abrir o arquivo.
pub fn reveal(path: &Path) {
    // O Explorer só entende as aspas em volta do caminho, e não do argumento inteiro. Um nome de
    // arquivo no Windows não pode ter aspas.
    let _ = std::process::Command::new("explorer.exe")
        .raw_arg(format!("/select,\"{}\"", path.display()))
        .spawn();
}

/// Abre um arquivo no programa que a pessoa usa para ele. Só para tipos que não executam nada.
pub fn open_file(path: &Path) {
    let path = windows::core::HSTRING::from(path);
    // SAFETY: os textos vivem durante a chamada.
    unsafe {
        ShellExecuteW(None, w!("open"), &path, None, None, SW_SHOWNORMAL);
    }
}

/// Abre um link do chat no navegador da pessoa. Devolve se era mesmo um endereço da web.
pub fn open_link(link: &str) -> bool {
    let is_web = crate::is_web(link);
    if is_web {
        let link = windows::core::HSTRING::from(link);
        // SAFETY: os textos vivem durante a chamada.
        unsafe {
            ShellExecuteW(None, w!("open"), &link, None, None, SW_SHOWNORMAL);
        }
    }
    is_web
}

/// Abre uma página no navegador da pessoa. Só para endereços escritos no programa.
pub fn open_page(address: &'static str) {
    let address = windows::core::HSTRING::from(address);
    // SAFETY: os textos vivem durante a chamada.
    unsafe {
        ShellExecuteW(None, w!("open"), &address, None, None, SW_SHOWNORMAL);
    }
}

/// Área livre da tela principal.
/// Chamar antes de criar qualquer janela.
pub fn primary() -> windows::core::Result<WorkArea> {
    let mut info =
        MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..MONITORINFO::default() };
    let (mut dpi, mut vertical) = (96, 96);

    // SAFETY: os ponteiros são de variáveis locais vivas durante cada chamada, e `cbSize` está
    // preenchido.
    unsafe {
        // Sem isto o Windows devolve medidas já divididas pela escala. Falha só quando o modo
        // já foi definido, e então não há o que mudar.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let monitor = MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY);
        GetMonitorInfoW(monitor, &mut info).ok()?;
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut vertical)?;
    }
    let logical = |pixels: i32| pixels as f32 * 96.0 / dpi as f32;
    let size = |rect: RECT| Size {
        width: logical(rect.right - rect.left),
        height: logical(rect.bottom - rect.top),
    };
    let work = info.rcWork;
    Ok(WorkArea { x: logical(work.left), y: logical(work.top), size: size(work) })
}

/// O canto da janela, na medida que uma janela nova espera, e o tamanho. `at` em pontos da tela.
/// Chamar antes de criar qualquer janela, depois de [`primary`].
pub fn reopen(at: (i32, i32), size: Size) -> Option<((f32, f32), Size)> {
    let mut info =
        MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..MONITORINFO::default() };
    let scale_of = |monitor| {
        let (mut dpi, mut vertical) = (96, 96);
        // SAFETY: consulta com ponteiros de variáveis locais.
        unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut vertical).ok()? };
        Some(dpi as f32 / 96.0)
    };
    let end = |start: i32, side: f32| start.saturating_add(side as i32);
    let rect = RECT {
        left: at.0,
        top: at.1,
        right: end(at.0, size.width),
        bottom: end(at.1, size.height),
    };
    // SAFETY: `rect` e `info` vivem durante as chamadas, e `info` diz o próprio tamanho.
    let (monitor, main) = unsafe {
        let monitor = MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut info).ok().ok()?;
        (monitor, MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY))
    };
    let area = info.rcWork;
    let monitor = crate::Monitor {
        left: area.left as f32,
        top: area.top as f32,
        right: area.right as f32,
        bottom: area.bottom as f32,
        scale: scale_of(monitor)?,
    };
    let ((x, y), size) = monitor.reopen((at.0 as f32, at.1 as f32), size);
    // Uma janela nova nasce no monitor principal, e o Windows mede a posição pela escala dele.
    let main = scale_of(main)?;
    Some(((x / main, y / main), size))
}

/// Onde abrir um menu de `width` por `height` para ele ficar ao lado do mouse, que está em `x` e
/// `y`, sem sair da área livre do monitor. As medidas são as que uma janela nova espera.
pub fn beside_mouse((x, y): (i32, i32), (width, height): (f32, f32)) -> Option<(f32, f32)> {
    let mut info =
        MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..MONITORINFO::default() };
    let scale_at = |point: POINT| {
        let (mut dpi, mut vertical) = (96, 96);
        // SAFETY: consulta com ponteiros de variáveis locais.
        unsafe {
            let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTOPRIMARY);
            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut vertical).ok()?;
        }
        Some(dpi as f32 / 96.0)
    };
    // SAFETY: `info` vive durante a chamada, e diz o próprio tamanho.
    unsafe {
        let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTOPRIMARY);
        GetMonitorInfoW(monitor, &mut info).ok().ok()?;
    }
    let scale = scale_at(POINT { x, y })?;
    let place = place_menu((x, y), info.rcWork, (width * scale, height * scale));
    // Uma janela nova nasce no monitor principal, e o Windows mede a posição pela escala dele.
    let main = scale_at(POINT::default())?;
    Some((place.0 / main, place.1 / main))
}

/// Em pontos da tela: para cima do mouse na metade de baixo, e para baixo na de cima.
fn place_menu((x, y): (i32, i32), area: RECT, (width, height): (f32, f32)) -> (f32, f32) {
    let edge = |low: i32, high: i32, size: f32| (low as f32, (high as f32 - size).max(low as f32));
    let (left, right) = edge(area.left, area.right, width);
    let (top, bottom) = edge(area.top, area.bottom, height);
    let is_low = y > area.top + (area.bottom - area.top) / 2;
    let at = if is_low { y as f32 - height } else { y as f32 };
    ((x as f32).clamp(left, right), at.clamp(top, bottom))
}

/// Falso quando a pessoa desligou os efeitos de animação do Windows.
pub fn wants_animations() -> bool {
    let mut on = BOOL(1);
    // SAFETY: este parâmetro escreve um `BOOL`, que vive durante a chamada.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut on).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default(),
        )
    };
    read.is_err() || on.as_bool()
}

/// Verdadeiro quando a pessoa ligou um tema de contraste no Windows.
pub fn wants_contrast() -> bool {
    let size = u32::try_from(size_of::<HIGHCONTRASTW>()).unwrap_or_default();
    let mut state = HIGHCONTRASTW { cbSize: size, ..HIGHCONTRASTW::default() };
    // SAFETY: este parâmetro escreve a estrutura, do tamanho informado, que vive durante a chamada.
    let read = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            size,
            Some((&raw mut state).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default(),
        )
    };
    read.is_ok() && state.dwFlags.contains(HCF_HIGHCONTRASTON)
}

/// Esta janela não aparece em nenhuma captura de tela, nem na nossa. Antes do Windows 10 de 2020
/// não existe, e nada muda.
pub fn hide_from_capture(window: u64) {
    let Ok(handle) = usize::try_from(window) else { return };
    // SAFETY: só muda uma propriedade. Com um identificador que não existe mais, devolve erro.
    let _ = unsafe { SetWindowDisplayAffinity(HWND(handle as *mut _), WDA_EXCLUDEFROMCAPTURE) };
}

/// Mostra esta janela por cima das outras, sem tirar a vez de quem está na frente: um jogo em tela
/// cheia seria minimizado.
pub fn show_quietly(window: u64) {
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetWindowPos,
    };
    let Ok(handle) = usize::try_from(window) else { return };
    let how = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW;
    // SAFETY: só mostra uma janela nossa. Se ela já não existir, devolve erro.
    let _ = unsafe { SetWindowPos(HWND(handle as *mut _), Some(HWND_TOPMOST), 0, 0, 0, 0, how) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menus_stay_beside_the_mouse_and_inside_the_screen() {
        let area = RECT { left: 0, top: 0, right: 2560, bottom: 1392 };
        let menu = (232.0, 180.0);
        // Perto do relógio, para cima e sem passar da borda.
        assert_eq!(place_menu((2500, 1420), area, menu), (2328.0, 1212.0));
        assert_eq!(place_menu((2100, 1390), area, menu), (2100.0, 1210.0));
        // Barra de tarefas no topo, ou em um monitor à esquerda do principal.
        assert_eq!(place_menu((300, 10), area, menu), (300.0, 10.0));
        let other = RECT { left: -1920, top: 100, right: 0, bottom: 1140 };
        assert_eq!(place_menu((-20, 1160), other, menu), (-232.0, 960.0));
    }
}
