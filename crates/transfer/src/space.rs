//! Espaço livre no disco.
#![allow(unsafe_code)] // Consulta ao sistema.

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
pub fn free(folder: &Path) -> Option<u64> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let folder = CString::new(folder.as_os_str().as_bytes()).ok()?;
    // SAFETY: o texto termina em zero, e a estrutura vive durante a chamada.
    let about = unsafe {
        let mut about = std::mem::zeroed::<libc::statvfs>();
        (libc::statvfs(folder.as_ptr(), &raw mut about) == 0).then_some(about)
    }?;
    // No Mac o primeiro número é menor.
    #[allow(clippy::unnecessary_cast)]
    Some(about.f_bavail as u64 * about.f_frsize as u64)
}
