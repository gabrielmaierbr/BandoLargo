//! Uma janela nossa por cima de um jogo. Ela não toca no jogo: é só mais uma janela do Windows, que
//! deixa passar os cliques e nunca tira a vez de quem está na frente. Em tela cheia exclusiva o
//! Windows não mostra nenhuma outra, e ela nem tenta.

/// Em que canto do jogo.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Corner {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    pub const ALL: [Self; 4] = [Self::TopLeft, Self::TopRight, Self::BottomLeft, Self::BottomRight];

    /// O nome nos arquivos.
    pub const fn code(self) -> &'static str {
        match self {
            Self::TopLeft => "cima-esquerda",
            Self::TopRight => "cima-direita",
            Self::BottomLeft => "baixo-esquerda",
            Self::BottomRight => "baixo-direita",
        }
    }

    pub fn from_code(code: &str) -> Self {
        Self::ALL.into_iter().find(|corner| corner.code() == code).unwrap_or_default()
    }

    /// Onde fica algo deste tamanho em uma área: esquerda, alto, direita e baixo.
    #[cfg(any(windows, test))]
    const fn place(self, area: [i32; 4], size: (i32, i32), margin: i32) -> (i32, i32) {
        let [left, top, right, bottom] = area;
        let x = match self {
            Self::TopLeft | Self::BottomLeft => left + margin,
            Self::TopRight | Self::BottomRight => right - size.0 - margin,
        };
        let y = match self {
            Self::TopLeft | Self::TopRight => top + margin,
            Self::BottomLeft | Self::BottomRight => bottom - size.1 - margin,
        };
        (x, y)
    }
}

#[cfg(not(windows))]
mod system {
    use super::Corner;

    pub const fn in_front(_: isize) -> Option<isize> {
        None
    }

    pub const fn hover(_: u64, _: isize, _: Corner, _: u8) {}

    pub const fn vanish(_: u64) {}
}

#[cfg(windows)]
mod system {
    #![allow(unsafe_code)] // Lugar, transparência e ordem das janelas.

    use windows::Win32::Foundation::{COLORREF, HWND, POINT, RECT};
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::HiDpi::GetDpiForWindow;
    use windows::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetClientRect, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
        GetWindowThreadProcessId, HWND_TOPMOST, IsIconic, IsWindowVisible, LWA_ALPHA, SW_HIDE,
        SWP_NOACTIVATE, SWP_NOSIZE, SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetWindowLongPtrW,
        SetWindowPos, ShowWindow, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_EX_TRANSPARENT,
    };

    use super::Corner;

    /// Distância das bordas do jogo, em 96 pontos por polegada.
    const MARGIN: i32 = 16;

    const fn handle(window: isize) -> HWND {
        HWND(window as *mut _)
    }

    /// A janela que está na frente, se for a do jogo ou outra do mesmo programa. `None` também em
    /// tela cheia exclusiva.
    pub fn in_front(game: isize) -> Option<isize> {
        // SAFETY: consultas sobre janelas que podem até já ter fechado.
        unsafe {
            let front = GetForegroundWindow();
            let (mut mine, mut theirs) = (0, 0);
            GetWindowThreadProcessId(front, Some(&raw mut mine));
            GetWindowThreadProcessId(handle(game), Some(&raw mut theirs));
            let is_game = mine != 0 && mine == theirs && !IsIconic(front).as_bool();
            let is_exclusive =
                SHQueryUserNotificationState().is_ok_and(|it| it == QUNS_RUNNING_D3D_FULL_SCREEN);
            (is_game && !is_exclusive).then_some(front.0 as isize)
        }
    }

    /// Mostra `window` neste canto da área de `over`, ou a acerta se ela já estiver lá. `opacity` em
    /// porcentagem.
    pub fn hover(window: u64, over: isize, corner: Corner, opacity: u8) {
        let Ok(window) = isize::try_from(window) else { return };
        let (window, over) = (handle(window), handle(over));
        let styles = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        let alpha = u8::try_from(u16::from(opacity.min(100)) * 255 / 100).unwrap_or(u8::MAX);
        let (mut inside, mut now, mut start) = (RECT::default(), RECT::default(), POINT::default());
        // SAFETY: só mexe em uma janela nossa e lê o lugar de outra. Se uma já fechou, vem um erro.
        unsafe {
            let before = GetWindowLongPtrW(window, GWL_EXSTYLE);
            let wanted = before | styles.0 as isize;
            if before != wanted {
                SetWindowLongPtrW(window, GWL_EXSTYLE, wanted);
            }
            let _ = SetLayeredWindowAttributes(window, COLORREF(0), alpha, LWA_ALPHA);
            if GetClientRect(over, &raw mut inside).is_err()
                || GetWindowRect(window, &raw mut now).is_err()
                || !ClientToScreen(over, &raw mut start).as_bool()
            {
                return;
            }
            let dpi = i32::try_from(GetDpiForWindow(over)).unwrap_or(96).max(96);
            let area = [start.x, start.y, start.x + inside.right, start.y + inside.bottom];
            let size = (now.right - now.left, now.bottom - now.top);
            let (x, y) = corner.place(area, size, MARGIN * dpi / 96);
            // Mexer sem precisar faria o Windows recompor a tela à toa.
            if (now.left, now.top) != (x, y) || !IsWindowVisible(window).as_bool() {
                let how = SWP_NOACTIVATE | SWP_NOSIZE | SWP_SHOWWINDOW;
                let _ = SetWindowPos(window, Some(HWND_TOPMOST), x, y, 0, 0, how);
            }
        }
    }

    pub fn vanish(window: u64) {
        let Ok(window) = isize::try_from(window) else { return };
        // SAFETY: só esconde uma janela nossa.
        let _ = unsafe { ShowWindow(handle(window), SW_HIDE) };
    }
}

pub use system::{hover, in_front, vanish};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_corner_stays_inside_the_game() {
        let area = [1920, 0, 4480, 1440];
        let at = |corner: Corner| corner.place(area, (180, 60), 16);
        assert_eq!(at(Corner::TopLeft), (1936, 16));
        assert_eq!(at(Corner::TopRight), (4284, 16));
        assert_eq!(at(Corner::BottomLeft), (1936, 1364));
        assert_eq!(at(Corner::BottomRight), (4284, 1364));
        for corner in Corner::ALL {
            assert_eq!(Corner::from_code(corner.code()), corner);
        }
        assert_eq!(Corner::from_code("no meio"), Corner::TopLeft);
    }

    /// Qualquer janela na frente conta como a do programa dela, e nenhuma outra.
    #[cfg(windows)]
    #[test]
    #[allow(unsafe_code)]
    fn only_the_program_in_front_counts() {
        // SAFETY: sem parâmetros.
        let front = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
        assert_eq!(in_front(0), None);
        // Uma máquina de testes pode não ter nenhuma.
        if let Some(found) = in_front(front.0 as isize) {
            assert_eq!(found, front.0 as isize);
        }
        // Uma janela que não existe não derruba nada.
        hover(7, 7, Corner::TopLeft, 200);
        vanish(7);
    }
}
