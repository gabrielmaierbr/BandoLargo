//! Há quanto tempo ninguém mexe no computador.

#[cfg(not(target_os = "macos"))]
use std::time::Duration;

/// `None` onde o sistema não conta. Pode levar um instante: chamar fora da janela.
#[cfg(windows)]
#[allow(unsafe_code)] // Uma consulta ao sistema.
pub fn idle() -> Option<Duration> {
    use windows::Win32::System::SystemInformation::GetTickCount;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};

    let size = u32::try_from(size_of::<LASTINPUTINFO>()).ok()?;
    let mut last = LASTINPUTINFO { cbSize: size, dwTime: 0 };
    // SAFETY: a estrutura vive durante a chamada, com o tamanho dela.
    let now = unsafe {
        GetLastInputInfo(&raw mut last).ok().ok()?;
        GetTickCount()
    };
    // O contador dá a volta a cada 49 dias.
    Some(Duration::from_millis(now.wrapping_sub(last.dwTime).into()))
}

#[cfg(target_os = "macos")]
pub use crate::mac::idle;

/// O GNOME responde. Nos outros ambientes, a pessoa escolhe o status à mão.
#[cfg(target_os = "linux")]
pub fn idle() -> Option<Duration> {
    zbus::block_on(async {
        let connection = zbus::Connection::session().await.ok()?;
        let answer = connection
            .call_method(
                Some("org.gnome.Mutter.IdleMonitor"),
                "/org/gnome/Mutter/IdleMonitor/Core",
                Some("org.gnome.Mutter.IdleMonitor"),
                "GetIdletime",
                &(),
            )
            .await
            .ok()?;
        answer.body().deserialize::<u64>().ok().map(Duration::from_millis)
    })
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn the_system_tells_how_long_nobody_touched_it() {
        let idle = super::idle().unwrap();
        assert!(idle < std::time::Duration::from_secs(40 * 24 * 3600), "{idle:?}");
    }
}
