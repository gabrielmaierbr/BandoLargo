//! Copia um arquivo, e a imagem que há nele, para colar em qualquer programa.
#![allow(unsafe_code)]

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL};
use windows::Win32::Graphics::Gdi::{BI_BITFIELDS, BITMAPV5HEADER};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::Shell::{DROPFILES, DragQueryFileW, HDROP};
use windows::core::{Result, w};

use crate::{Pasted, Pixels};

/// Outro programa pode estar com a área de transferência aberta por um instante.
const TRIES: u32 = 10;
const PAUSE: Duration = Duration::from_millis(20);
/// Uma imagem colada maior que isto não é aberta.
const MOST: usize = 512 * 1024 * 1024;
/// `LCS_sRGB`, com as letras na ordem em que o Windows as guarda.
const SRGB: u32 = 0x7352_4742;

/// Aberta. Descartar fecha.
struct Open;

impl Open {
    fn new() -> Result<Self> {
        let mut tries = 0;
        loop {
            // SAFETY: sem janela dona. Fechada ao descartar.
            match unsafe { OpenClipboard(None) } {
                Ok(()) => return Ok(Self),
                Err(error) if tries == TRIES => return Err(error),
                Err(_) => thread::sleep(PAUSE),
            }
            tries += 1;
        }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: só existe com ela aberta.
        let _ = unsafe { CloseClipboard() };
    }
}

/// O arquivo vai para quem cola arquivos. `picture` vai para quem cola imagens.
pub fn copy(path: &Path, picture: Option<&Pixels>) -> bool {
    let copy = || -> Result<()> {
        let _open = Open::new()?;
        // SAFETY: a área de transferência está aberta.
        unsafe { EmptyClipboard()? };
        put(CF_HDROP.0, &dropped(path))?;
        picture.map_or(Ok(()), |picture| put(CF_DIBV5.0, &bitmap(picture)))
    };
    copy().is_ok()
}

/// Os arquivos ou a imagem que a pessoa copiou. Com texto junto, `None`: quem cola espera o texto.
pub fn paste() -> Option<Pasted> {
    let _open = Open::new().ok()?;
    let has = |format: u32| {
        // SAFETY: só consulta.
        unsafe { IsClipboardFormatAvailable(format) }.is_ok()
    };
    if has(CF_HDROP.0.into()) {
        return files().filter(|files| !files.is_empty()).map(Pasted::Files);
    }
    if has(CF_UNICODETEXT.0.into()) {
        return None;
    }
    // SAFETY: o texto vive durante a chamada.
    let png = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    if png != 0
        && has(png)
        && let Some(data) = take(png)
    {
        return Some(Pasted::Png(data));
    }
    // Das duas versões, o Windows converte uma na outra. Esta traz a transparência.
    [CF_DIBV5, CF_DIB].into_iter().find_map(|format| {
        let format = format.0.into();
        has(format).then(|| take(format)).flatten().map(Pasted::Bitmap)
    })
}

/// Uma cópia do que há neste formato.
fn take(format: u32) -> Option<Vec<u8>> {
    // SAFETY: a área está aberta. A memória é do Windows, e só é lida entre `Lock` e `Unlock`,
    // dentro do tamanho que ele informa.
    unsafe {
        let memory = HGLOBAL(GetClipboardData(format).ok()?.0);
        let size = GlobalSize(memory);
        if size == 0 || size > MOST {
            return None;
        }
        let start = GlobalLock(memory).cast::<u8>();
        if start.is_null() {
            return None;
        }
        let data = std::slice::from_raw_parts(start, size).to_vec();
        let _ = GlobalUnlock(memory);
        Some(data)
    }
}

fn files() -> Option<Vec<PathBuf>> {
    // SAFETY: a área está aberta, e cada texto é lido com o tamanho pedido antes.
    unsafe {
        let list = HDROP(GetClipboardData(CF_HDROP.0.into()).ok()?.0);
        let count = DragQueryFileW(list, u32::MAX, None);
        let name = |index| {
            let mut name = vec![0; DragQueryFileW(list, index, None) as usize + 1];
            let len = DragQueryFileW(list, index, Some(&mut name)) as usize;
            PathBuf::from(OsString::from_wide(&name[..len]))
        };
        Some((0..count).map(name).collect())
    }
}

fn put(format: u16, data: &[u8]) -> Result<()> {
    // SAFETY: a memória tem o tamanho de `data` e só é escrita entre `Lock` e `Unlock`. Ela passa
    // a ser do Windows quando ele a aceita.
    unsafe {
        let memory: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, data.len())?;
        let target = GlobalLock(memory).cast::<u8>();
        if target.is_null() {
            let error = windows::core::Error::from_thread();
            let _ = GlobalFree(Some(memory));
            return Err(error);
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
        let _ = GlobalUnlock(memory);
        if let Err(error) = SetClipboardData(format.into(), Some(HANDLE(memory.0))) {
            let _ = GlobalFree(Some(memory));
            return Err(error);
        }
    }
    Ok(())
}

fn bytes_of<T>(value: &T) -> &[u8] {
    // SAFETY: estruturas do Windows, sem espaços vazios, lidas pelo tamanho exato.
    unsafe { std::slice::from_raw_parts((&raw const *value).cast(), size_of::<T>()) }
}

/// Lista de um arquivo só, com dois zeros no fim.
fn dropped(path: &Path) -> Vec<u8> {
    let head = DROPFILES {
        pFiles: u32::try_from(size_of::<DROPFILES>()).unwrap_or(0),
        fWide: true.into(),
        ..DROPFILES::default()
    };
    let name = path.as_os_str().encode_wide().chain([0, 0]).flat_map(u16::to_le_bytes);
    bytes_of(&head).iter().copied().chain(name).collect()
}

/// De baixo para cima, como o Windows guarda, com a transparência.
fn bitmap(picture: &Pixels) -> Vec<u8> {
    let (width, height) = picture.size;
    let len = u32::try_from(picture.rgba.len()).unwrap_or(0);
    let head = BITMAPV5HEADER {
        bV5Size: u32::try_from(size_of::<BITMAPV5HEADER>()).unwrap_or(0),
        bV5Width: width.cast_signed(),
        bV5Height: height.cast_signed(),
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_BITFIELDS,
        bV5SizeImage: len,
        bV5RedMask: 0x00FF_0000,
        bV5GreenMask: 0x0000_FF00,
        bV5BlueMask: 0x0000_00FF,
        bV5AlphaMask: 0xFF00_0000,
        bV5CSType: SRGB,
        ..BITMAPV5HEADER::default()
    };
    let mut data = Vec::with_capacity(size_of::<BITMAPV5HEADER>() + picture.rgba.len());
    data.extend_from_slice(bytes_of(&head));
    for line in picture.rgba.chunks_exact((width as usize * 4).max(1)).rev() {
        data.extend(line.as_chunks::<4>().0.iter().flat_map(|[r, g, b, a]| [*b, *g, *r, *a]));
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_is_laid_out_as_windows_expects() {
        let list = dropped(Path::new("C:/é.png"));
        assert_eq!((list.len(), list[0]), (20 + (8 + 2) * 2, 20));
        assert_eq!(&list[list.len() - 6..], [b'g', 0, 0, 0, 0, 0]);
        // Duas linhas de um ponto: a de baixo vem antes, em azul, verde e vermelho.
        let picture = Pixels { size: (1, 2), rgba: vec![1, 2, 3, 4, 5, 6, 7, 8] };
        assert_eq!(&bitmap(&picture)[124..], [7, 6, 5, 8, 3, 2, 1, 4]);
    }

    /// Em uma área de transferência que só este processo enxerga: a da pessoa não é tocada.
    #[test]
    #[ignore = "troca a estação de janelas do processo: rode sozinho"]
    fn what_is_copied_can_be_pasted() {
        use windows::Win32::Foundation::GENERIC_ALL;
        use windows::Win32::Graphics::Gdi::BITMAPINFOHEADER;
        use windows::Win32::System::StationsAndDesktops::{
            CreateWindowStationW, SetProcessWindowStation,
        };

        // SAFETY: a estação vive até o fim do processo, e os dados são lidos com ela aberta.
        unsafe {
            let station = CreateWindowStationW(None, 0, GENERIC_ALL.0, None).unwrap();
            SetProcessWindowStation(station).unwrap();
            let picture = Pixels { size: (2, 1), rgba: vec![255, 0, 0, 255, 0, 0, 255, 255] };
            let path = Path::new("C:\\Jogos\\ação 🐱.png");
            assert!(copy(path, Some(&picture)));
            let open = Open::new().unwrap();
            let files = HDROP(GetClipboardData(CF_HDROP.0.into()).unwrap().0);
            assert_eq!(DragQueryFileW(files, u32::MAX, None), 1);
            let mut name = [0; 260];
            let len = DragQueryFileW(files, 0, Some(&mut name)) as usize;
            assert_eq!(String::from_utf16_lossy(&name[..len]), path.to_string_lossy());
            // Quem só entende o formato antigo recebe a versão que o Windows converte.
            let old = GetClipboardData(CF_DIB.0.into()).unwrap();
            let head = GlobalLock(HGLOBAL(old.0)).cast::<BITMAPINFOHEADER>();
            assert_eq!(((*head).biWidth, (*head).biHeight), (2, 1));
            let _ = GlobalUnlock(HGLOBAL(old.0));
            drop(open);
            // Arquivos vêm antes da imagem que há neles.
            assert!(matches!(paste(), Some(Pasted::Files(files)) if files == [path]));
            let only = |format: u16, data: &[u8]| {
                let _open = Open::new().unwrap();
                EmptyClipboard().unwrap();
                put(format, data).unwrap();
            };
            only(CF_DIBV5.0, &bitmap(&picture));
            assert!(matches!(paste(), Some(Pasted::Bitmap(data)) if data[0] == 124));
            only(CF_UNICODETEXT.0, &[b'o', 0, b'i', 0, 0, 0]);
            assert!(paste().is_none(), "o texto é do campo de escrever");
        }
    }
}
