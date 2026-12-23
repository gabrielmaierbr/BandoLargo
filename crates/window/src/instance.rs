//! Uma cópia aberta por vez de cada programa. Com a janela na bandeja, abrir de novo a traz de
//! volta, em vez de abrir outra.

use std::path::Path;

/// Nome curto para um caminho, igual em qualquer versão do programa (FNV-1a).
fn name(program: &Path) -> String {
    let path = program.to_string_lossy();
    // O Windows não diferencia maiúsculas nos caminhos.
    let path = if cfg!(windows) { path.to_lowercase() } else { path.into_owned() };
    let hash = path.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("BandoLargo-{hash:016x}")
}

/// Este é o programa aberto. Descartar deixa outro assumir.
pub struct Instance(#[allow(dead_code)] system::Held);

impl Instance {
    /// `None` quando ele já está aberto, e então a janela de lá aparece. `on_call` roda, em outra
    /// thread, quando alguém tenta abrir de novo.
    ///
    /// Se o sistema não deixar conferir, vale abrir.
    pub fn claim(program: &Path, on_call: impl Fn() + Send + 'static) -> Option<Self> {
        system::claim(&name(program), on_call).map(Self)
    }
}

#[cfg(windows)]
mod system {
    #![allow(unsafe_code)] // Objetos do sistema com nome, vistos pelos dois programas.

    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

    use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, WAIT_OBJECT_0};
    use windows::Win32::System::Threading::{
        CreateEventW, CreateMutexW, INFINITE, SetEvent, WaitForSingleObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
    use windows::core::HSTRING;

    pub type Held = Option<OwnedHandle>;

    pub fn claim(name: &str, on_call: impl Fn() + Send + 'static) -> Option<Held> {
        // SAFETY: os nomes vivem durante as chamadas, e cada identificador tem um dono só.
        unsafe {
            let event = CreateEventW(None, false, false, &HSTRING::from(format!("{name}-abrir")));
            let Ok(event) = event.map(|event| OwnedHandle::from_raw_handle(event.0)) else {
                return Some(None);
            };
            let mark = CreateMutexW(None, false, &HSTRING::from(name));
            let is_open = GetLastError() == ERROR_ALREADY_EXISTS;
            let Ok(mark) = mark.map(|mark| OwnedHandle::from_raw_handle(mark.0)) else {
                return Some(None);
            };
            if is_open {
                // Quem está sendo aberto agora é que pode passar a vez à janela de lá.
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let _ = SetEvent(HANDLE(event.as_raw_handle()));
                return None;
            }
            std::thread::spawn(move || {
                while WaitForSingleObject(HANDLE(event.as_raw_handle()), INFINITE) == WAIT_OBJECT_0
                {
                    on_call();
                }
            });
            Some(Some(mark))
        }
    }
}

#[cfg(not(windows))]
mod system {
    use std::fs;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::PathBuf;

    /// O endereço some junto, para outro poder usá-lo.
    pub struct Held(Option<PathBuf>);

    impl Drop for Held {
        fn drop(&mut self) {
            if let Some(place) = &self.0 {
                let _ = fs::remove_file(place);
            }
        }
    }

    pub fn claim(name: &str, on_call: impl Fn() + Send + 'static) -> Option<Held> {
        // Só desta pessoa, e limpa ao sair da sessão.
        let Some(folder) = std::env::var_os("XDG_RUNTIME_DIR") else { return Some(Held(None)) };
        let place = PathBuf::from(folder).join(format!("{name}.sock"));
        if UnixStream::connect(&place).is_ok() {
            return None;
        }
        // Ninguém atende: sobrou de um programa que não fechou direito.
        let _ = fs::remove_file(&place);
        let Ok(listener) = UnixListener::bind(&place) else { return Some(Held(None)) };
        std::thread::spawn(move || {
            while listener.accept().is_ok() {
                on_call();
            }
        });
        Some(Held(Some(place)))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use super::*;

    #[test]
    fn second_copy_calls_the_first() {
        let path = std::env::temp_dir().join(format!("bando-{}.exe", std::process::id()));
        let (sender, calls) = channel();
        let first = Instance::claim(&path, move || sender.send(()).unwrap()).unwrap();
        assert!(calls.try_recv().is_err());
        assert!(Instance::claim(&path, || {}).is_none());
        calls.recv_timeout(Duration::from_secs(2)).expect("a primeira não foi chamada");
        // Outra pasta é outro programa.
        assert!(Instance::claim(&path.with_extension("outro"), || {}).is_some());
        drop(first);
        assert!(Instance::claim(&path, || {}).is_some());
    }
}
