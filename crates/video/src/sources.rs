//! Monitores e janelas que podem ser compartilhados, com miniatura.
#![allow(unsafe_code)] // Consultas ao gerenciador de janelas e cópia pela GDI.

use std::ffi::c_void;

use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, GetMonitorInfoW, HALFTONE, HBITMAP,
    HDC, HGDIOBJ, HMONITOR, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromWindow, ReleaseDC,
    SRCCOPY, SelectObject, SetStretchBltMode, StretchBlt,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, GetClassNameW, GetForegroundWindow, GetWindowDisplayAffinity,
    GetWindowThreadProcessId, IsHungAppWindow, IsIconic, IsWindow, WDA_EXCLUDEFROMCAPTURE,
    WindowFromPoint,
};
use windows::core::BOOL;
use windows_capture::monitor::Monitor;
use windows_capture::window::Window;

use crate::gpu::Area;
use crate::{Preview, Source, SourceId};

/// Menor que isto é aviso ou janela auxiliar.
const MIN_WINDOW: u32 = 120;
/// Inclui o que é desenhado pela placa de vídeo. O nome existe só a partir do Windows 8.1.
const PW_RENDERFULLCONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);

/// Monitores primeiro, o principal à frente, e depois as janelas, da mais recente à mais antiga.
pub fn list() -> Vec<Source> {
    let mut sources = monitors();
    sources.extend(windows());
    sources
}

/// No Windows a lista é nossa: não há o que perguntar ao sistema.
#[allow(clippy::unnecessary_wraps)]
pub const fn pick(_: bool) -> crate::Result<Option<SourceId>> {
    Ok(None)
}

fn monitors() -> Vec<Source> {
    let primary = Monitor::primary().map(|monitor| monitor.as_raw_hmonitor() as isize).ok();
    let mut monitors: Vec<_> = Monitor::enumerate()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|monitor| {
            let id = monitor.as_raw_hmonitor() as isize;
            Some(Source {
                id: SourceId::Monitor(id),
                name: monitor.name().unwrap_or_default(),
                size: (monitor.width().ok()?, monitor.height().ok()?),
                hertz: monitor.refresh_rate().unwrap_or(0),
                process: None,
                is_primary: Some(id) == primary,
            })
        })
        .collect();
    monitors.sort_by_key(|monitor| !monitor.is_primary);
    monitors
}

/// O tamanho de cada monitor, em pontos.
pub fn monitor_sizes() -> Vec<(u32, u32)> {
    let all = Monitor::enumerate().unwrap_or_default().into_iter();
    all.filter_map(|monitor| Some((monitor.width().ok()?, monitor.height().ok()?))).collect()
}

pub fn windows() -> Vec<Source> {
    let ours = std::process::id();
    Window::enumerate()
        .unwrap_or_default()
        .into_iter()
        .filter(Window::is_valid)
        .filter_map(|window| {
            let raw = HWND(window.as_raw_hwnd());
            let name = window.title().ok().filter(|title| !title.trim().is_empty())?;
            let process = window.process_id().ok().filter(|process| *process != ours)?;
            // SAFETY: consulta sobre uma janela que pode até já ter fechado.
            if unsafe { IsIconic(raw) }.as_bool() || is_cloaked(raw) {
                return None;
            }
            let area = frame(raw)?;
            let size = size(area).filter(|size| size.0 >= MIN_WINDOW && size.1 >= MIN_WINDOW)?;
            Some(Source {
                id: SourceId::Window(raw.0 as isize),
                name,
                size,
                hertz: window
                    .monitor()
                    .and_then(|monitor| monitor.refresh_rate().ok())
                    .unwrap_or(0),
                process: Some(owner(raw, process)),
                is_primary: false,
            })
        })
        .collect()
}

/// Tamanho atual da fonte. `None` se ela não existe mais ou está minimizada.
pub fn measure(id: SourceId) -> Option<(u32, u32)> {
    match id {
        SourceId::Monitor(id) => {
            let monitor = Monitor::from_raw_hmonitor(id as *mut c_void);
            Some((monitor.width().ok()?, monitor.height().ok()?))
        }
        SourceId::Window(id) => {
            let window = HWND(id as *mut c_void);
            // SAFETY: consulta sobre uma janela que pode até já ter fechado.
            if unsafe { IsIconic(window) }.as_bool() {
                return None;
            }
            size(frame(window)?)
        }
    }
}

/// Monitor em que a janela está. `None` se ela não existe mais ou está minimizada.
pub fn monitor_of(window: isize) -> Option<isize> {
    let window = HWND(window as *mut c_void);
    // SAFETY: consultas sobre uma janela que pode até já ter fechado.
    unsafe {
        if IsIconic(window).as_bool() {
            return None;
        }
        let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONULL);
        (!monitor.is_invalid()).then_some(monitor.0 as isize)
    }
}

/// Se a janela ainda existe.
pub fn exists(window: isize) -> bool {
    // SAFETY: consulta sobre uma janela que pode até já ter fechado.
    unsafe { IsWindow(Some(HWND(window as *mut c_void))) }.as_bool()
}

/// Se a janela tomou o monitor só para si, sem passar pelo Windows.
pub fn is_exclusive(window: isize) -> bool {
    // SAFETY: consultas sem parâmetros além da janela, que só é comparada.
    unsafe {
        GetForegroundWindow().0 as isize == window
            && SHQueryUserNotificationState() == Ok(QUNS_RUNNING_D3D_FULL_SCREEN)
    }
}

/// Onde a janela está no monitor dela, em pontos, se nada a cobre.
///
/// Serve para recortá-la da imagem do monitor sem mostrar outra coisa.
pub fn clear_area(window: isize) -> Option<Area> {
    let monitor = HMONITOR(monitor_of(window)? as *mut c_void);
    let window = HWND(window as *mut c_void);
    let area = frame(window)?;
    let mut info =
        MONITORINFO { cbSize: u32::try_from(size_of::<MONITORINFO>()).ok()?, ..Default::default() };
    // SAFETY: a estrutura informa o próprio tamanho.
    unsafe { GetMonitorInfoW(monitor, &raw mut info) }.ok().ok()?;
    let whole = info.rcMonitor;
    let visible = RECT {
        left: area.left.max(whole.left),
        top: area.top.max(whole.top),
        right: area.right.min(whole.right),
        bottom: area.bottom.min(whole.bottom),
    };
    let (width, height) = size(visible).filter(|size| size.0 > 1 && size.1 > 1)?;
    if !is_uncovered(window, visible) {
        return None;
    }
    let x = u32::try_from(visible.left - whole.left).ok()?;
    let y = u32::try_from(visible.top - whole.top).ok()?;
    Some(Area { x, y, width, height })
}

/// Confere pontos espalhados pela área. O que o mouse atravessa, como o contador de quadros de um
/// programa, não conta como cobrir.
fn is_uncovered(window: HWND, area: RECT) -> bool {
    const COLUMNS: i32 = 24;
    const ROWS: i32 = 14;
    let process = |window| {
        let mut process = 0;
        // SAFETY: o destino vive durante a chamada.
        unsafe { GetWindowThreadProcessId(window, Some(&raw mut process)) };
        process
    };
    let owner = process(window);
    let mut last = window;
    (0..ROWS * COLUMNS).all(|index| {
        let (column, row) = (index % COLUMNS, index / COLUMNS);
        let at = POINT {
            x: area.left + (area.right - area.left) * (column * 2 + 1) / (COLUMNS * 2),
            y: area.top + (area.bottom - area.top) * (row * 2 + 1) / (ROWS * 2),
        };
        // SAFETY: consulta. A janela devolvida só é comparada.
        let found = unsafe { WindowFromPoint(at) };
        // Quase sempre é a mesma do ponto anterior.
        let is_fine = found == last || process(found) == owner || is_left_out(found);
        last = if is_fine { found } else { last };
        is_fine
    })
}

/// Janelas nossas que nenhuma captura mostra, como a flutuante.
fn is_left_out(window: HWND) -> bool {
    let mut affinity = 0;
    // SAFETY: o destino vive durante a chamada.
    unsafe { GetWindowDisplayAffinity(window, &raw mut affinity) }.is_ok()
        && affinity == WDA_EXCLUDEFROMCAPTURE.0
}

/// Programa de verdade por trás da janela. Os da loja do Windows aparecem dentro de uma moldura
/// de outro processo, e o som sai do de dentro.
fn owner(window: HWND, process: u32) -> u32 {
    unsafe extern "system" fn visit(child: HWND, found: LPARAM) -> BOOL {
        let found = found.0 as *mut (u32, u32);
        let mut process = 0;
        // SAFETY: `found` é o par da função de fora, que espera a lista acabar.
        unsafe {
            GetWindowThreadProcessId(child, Some(&raw mut process));
            if process != 0 && process != (*found).0 {
                (*found).1 = process;
            }
            ((*found).1 == 0).into()
        }
    }
    let mut class = [0_u16; 64];
    // SAFETY: os destinos vivem durante as chamadas.
    unsafe {
        let len = GetClassNameW(window, &mut class);
        let name = String::from_utf16_lossy(&class[..usize::try_from(len).unwrap_or(0)]);
        if name != "ApplicationFrameWindow" {
            return process;
        }
        let mut found = (process, 0);
        let _ = EnumChildWindows(Some(window), Some(visit), LPARAM((&raw mut found) as isize));
        if found.1 == 0 { process } else { found.1 }
    }
}

fn size(area: RECT) -> Option<(u32, u32)> {
    let width = u32::try_from(area.right - area.left).ok()?;
    let height = u32::try_from(area.bottom - area.top).ok()?;
    Some((width, height))
}

/// Janelas suspensas ou em outra área de trabalho existem, mas não aparecem.
fn is_cloaked(window: HWND) -> bool {
    let mut cloaked = 0_u32;
    // SAFETY: o tamanho informado é o da variável.
    let result = unsafe {
        DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast::<c_void>(), 4)
    };
    result.is_ok() && cloaked != 0
}

/// Área visível, sem a sombra em volta.
fn frame(window: HWND) -> Option<RECT> {
    let mut area = RECT::default();
    let len = u32::try_from(size_of::<RECT>()).ok()?;
    // SAFETY: o tamanho informado é o da variável.
    unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut area).cast::<c_void>(),
            len,
        )
    }
    .ok()?;
    Some(area)
}

/// Imagem reduzida, que cabe em `limit`. `None` se a janela não responde ou não se mostra.
///
/// Pode levar dezenas de milissegundos: chame fora da thread da janela.
pub fn preview(source: &Source, limit: (u32, u32)) -> Option<Preview> {
    match source.id {
        SourceId::Monitor(id) => {
            let mut info = MONITORINFO {
                cbSize: u32::try_from(size_of::<MONITORINFO>()).ok()?,
                ..Default::default()
            };
            // SAFETY: a estrutura informa o próprio tamanho.
            unsafe { GetMonitorInfoW(HMONITOR(id as *mut c_void), &raw mut info) }.ok().ok()?;
            let area = info.rcMonitor;
            let screen = Screen::open()?;
            shrink(screen.0, (area.left, area.top), size(area)?, limit)
        }
        SourceId::Window(id) => {
            let window = HWND(id as *mut c_void);
            // SAFETY: consulta. Uma janela travada prenderia a cópia.
            if unsafe { IsHungAppWindow(window) }.as_bool() {
                return None;
            }
            let handle = Window::from_raw_hwnd(window.0);
            let outer = handle.rect().ok()?;
            let outer =
                RECT { left: outer.left, top: outer.top, right: outer.right, bottom: outer.bottom };
            let visible = frame(window)?;
            let screen = Screen::open()?;
            let canvas = Canvas::new(screen.0, size(outer)?)?;
            // SAFETY: a tela de destino vive durante a chamada.
            unsafe { PrintWindow(window, canvas.context, PW_RENDERFULLCONTENT) }.ok().ok()?;
            let start = (visible.left - outer.left, visible.top - outer.top);
            shrink(canvas.context, start, size(visible)?, limit)
        }
    }
}

/// Contexto de desenho da tela inteira.
struct Screen(HDC);

impl Screen {
    fn open() -> Option<Self> {
        // SAFETY: devolvido em `drop`.
        let context = unsafe { GetDC(None) };
        (!context.is_invalid()).then_some(Self(context))
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        // SAFETY: aberto em `open`.
        unsafe { ReleaseDC(None, self.0) };
    }
}

/// Imagem na memória em que a GDI desenha.
struct Canvas {
    context: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
}

impl Canvas {
    fn new(like: HDC, (width, height): (u32, u32)) -> Option<Self> {
        let (width, height) = (i32::try_from(width).ok()?, i32::try_from(height).ok()?);
        // SAFETY: o que for criado é liberado aqui, em caso de falha, ou em `drop`.
        unsafe {
            let context = CreateCompatibleDC(Some(like));
            if context.is_invalid() {
                return None;
            }
            let bitmap = CreateCompatibleBitmap(like, width, height);
            if bitmap.is_invalid() {
                let _ = DeleteDC(context);
                return None;
            }
            let previous = SelectObject(context, bitmap.into());
            Some(Self { context, bitmap, previous })
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: criados em `new`. A imagem sai do contexto antes de ser apagada.
        unsafe {
            SelectObject(self.context, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.context);
        }
    }
}

fn shrink(source: HDC, start: (i32, i32), size: (u32, u32), limit: (u32, u32)) -> Option<Preview> {
    let small = fit(size, limit)?;
    let canvas = Canvas::new(source, small)?;
    let signed = |(width, height): (u32, u32)| {
        Some((i32::try_from(width).ok()?, i32::try_from(height).ok()?))
    };
    let ((width, height), (to_width, to_height)) = (signed(size)?, signed(small)?);
    let mut header = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: u32::try_from(size_of::<BITMAPINFOHEADER>()).ok()?,
            biWidth: to_width,
            // Negativo: de cima para baixo.
            biHeight: -to_height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = vec![0_u8; small.0 as usize * small.1 as usize * 4];
    // SAFETY: `pixels` tem quatro bytes por ponto e `small.1` linhas, como diz o cabeçalho. A
    // imagem sai do contexto antes da leitura, como `GetDIBits` exige.
    let lines = unsafe {
        SetStretchBltMode(canvas.context, HALFTONE);
        StretchBlt(
            canvas.context,
            0,
            0,
            to_width,
            to_height,
            Some(source),
            start.0,
            start.1,
            width,
            height,
            SRCCOPY,
        )
        .ok()
        .ok()?;
        SelectObject(canvas.context, canvas.previous);
        GetDIBits(
            canvas.context,
            canvas.bitmap,
            0,
            small.1,
            Some(pixels.as_mut_ptr().cast()),
            &raw mut header,
            DIB_RGB_COLORS,
        )
    };
    if lines != to_height {
        return None;
    }
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    // Janela que não se deixa copiar vem toda preta: melhor mostrar só o ícone.
    let is_blank = pixels.as_chunks::<4>().0.iter().all(|pixel| pixel[..3] == [0, 0, 0]);
    (!is_blank).then_some(Preview { size: small, pixels })
}

/// Maior tamanho com a mesma proporção que cabe no limite, sem aumentar.
fn fit((width, height): (u32, u32), limit: (u32, u32)) -> Option<(u32, u32)> {
    if width == 0 || height == 0 {
        return None;
    }
    let scale = |value: u32, over: u32, under: u32| {
        u32::try_from(u64::from(value) * u64::from(over) / u64::from(under)).unwrap_or(1).max(1)
    };
    if width <= limit.0 && height <= limit.1 {
        Some((width, height))
    } else if u64::from(width) * u64::from(limit.1) > u64::from(height) * u64::from(limit.0) {
        Some((limit.0, scale(height, limit.0, width)))
    } else {
        Some((scale(width, limit.1, height), limit.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_keeps_the_shape() {
        assert_eq!(fit((2560, 1440), (320, 180)), Some((320, 180)));
        assert_eq!(fit((1000, 2000), (320, 180)), Some((90, 180)));
        assert_eq!(fit((100, 50), (320, 180)), Some((100, 50)));
        assert_eq!(fit((9000, 1), (320, 180)), Some((320, 1)));
        assert_eq!(fit((0, 10), (320, 180)), None);
    }

    #[test]
    #[ignore = "precisa de uma área de trabalho"]
    fn main_monitor_is_listed_first_with_preview() {
        let sources = list();
        assert!(sources[0].is_primary, "{sources:?}");
        let preview = preview(&sources[0], (320, 180)).unwrap();
        assert!(preview.size.0 <= 320 && preview.size.1 <= 180);
        assert_eq!(preview.pixels.len(), (preview.size.0 * preview.size.1 * 4) as usize);
        let windows = sources.iter().filter(|source| source.process.is_some()).count();
        println!("{} monitores e {windows} janelas", sources.len() - windows);
    }
}
