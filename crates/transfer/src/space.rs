//! Espaço livre no disco.
#![allow(unsafe_code)] // Consulta ao Windows.

use std::path::Path;

/// Bytes livres na pasta. `None` quando não dá para saber.
#[cfg(windows)]
pub fn free(folder: &Path) -> Option<u64> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::HSTRING;

    let mut free = 0;
    // SAFETY: o texto e a variável vivem durante a chamada.
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(folder), Some(&raw mut free), None, None) }.ok()?;
    Some(free)
}

#[cfg(not(windows))]
pub fn free(_: &Path) -> Option<u64> {
    None
}
