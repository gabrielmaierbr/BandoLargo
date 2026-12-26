//! Tamanho e posição da janela ao abrir. Ela cabe sempre na área livre da tela, sem ficar
//! atrás da barra de tarefas, em qualquer resolução e escala.
//!
//! Tudo em pixels lógicos: em 125%, uma tela de 1920 × 1080 mede 1536 × 864.

use std::path::PathBuf;

#[cfg(windows)]
mod awake;
#[cfg(windows)]
pub use awake::Keeper;
#[cfg(target_os = "linux")]
mod linux_awake;
#[cfg(target_os = "linux")]
pub use linux_awake::Keeper;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::{Keeper, wants_animations, wants_contrast};
#[cfg(windows)]
mod clipboard;
#[cfg(windows)]
pub use clipboard::{copy, paste};
#[cfg(windows)]
mod desktop;
#[cfg(windows)]
mod shared;
#[cfg(windows)]
pub use desktop::{
    beside_mouse, claim_thread, downloads, harden, hide_from_capture, local_moment, local_time,
    open_file, open_link, open_page, primary, reopen, reveal, show_quietly, videos,
    wants_animations, wants_contrast,
};
#[cfg(windows)]
pub use shared::{forget_later, is_guarded, note_version, run_as_administrator};

#[cfg(not(windows))]
mod linux;
#[cfg(not(windows))]
pub use linux::{
    copy, downloads, hide_from_capture, local_moment, local_time, open_file, open_link, open_page,
    paste, reveal, show_quietly, videos,
};
#[cfg(target_os = "linux")]
pub use linux::{wants_animations, wants_contrast};
mod crash;
pub use crash::{fail, frames, watch};
mod firewall;
pub use firewall::{Firewall, ask_firewall, firewall, open_firewall};
mod idle;
pub use idle::idle;
mod instance;
pub use instance::{Instance, only};
pub mod music;
mod overlay;
pub use overlay::{Corner, hover, in_front, vanish};
mod startup;
pub use startup::{HIDDEN, follow_folder, start_with_system, starts_with_system};
#[cfg(target_os = "linux")]
mod linux_tray;
#[cfg(target_os = "macos")]
mod mac_tray;
#[cfg(windows)]
mod tray;
#[cfg(target_os = "linux")]
pub use linux_tray::Tray;
#[cfg(target_os = "macos")]
pub use mac_tray::Tray;
#[cfg(windows)]
pub use tray::Tray;

/// Um instante no relógio da pessoa.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    pub year: i64,
    pub month: i64,
    pub day: i64,
    pub hour: i64,
    pub minute: i64,
    pub second: i64,
}

impl Moment {
    /// Diferença para a hora universal, em minutos. `seconds` são os de 1970 até este instante.
    pub fn offset(self, seconds: u64) -> i64 {
        let year = self.year - i64::from(self.month <= 2);
        let (era, year_of_era) = (year.div_euclid(400), year.rem_euclid(400));
        let shifted = (self.month + 9) % 12;
        let day_of_year = (153 * shifted + 2) / 5 + self.day - 1;
        let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
        let days = era * 146_097 + day_of_era - 719_468;
        let local = days * 86_400 + self.hour * 3600 + self.minute * 60 + self.second;
        (local - seconds.cast_signed()).div_euclid(60)
    }
}

/// O que não pode dormir enquanto um [`Keeper`] existir.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Awake {
    /// O computador, para a chamada não cair. A tela apaga como sempre.
    Computer,
    /// O computador e a tela.
    Screen,
}

/// Imagem para copiar: linhas de cima para baixo, em vermelho, verde, azul e transparência.
#[derive(Clone, Debug)]
pub struct Pixels {
    pub size: (u32, u32),
    pub rgba: Vec<u8>,
}

/// O que há para colar, além de texto.
#[derive(Debug)]
pub enum Pasted {
    Files(Vec<PathBuf>),
    /// Um arquivo PNG inteiro.
    Png(Vec<u8>),
    /// Um BMP sem o cabeçalho de arquivo, como o Windows guarda.
    Bitmap(Vec<u8>),
    Pixels(Pixels),
}

/// Só endereços da web, sem nada que o sistema possa entender como outra coisa.
fn is_web(link: &str) -> bool {
    let lower = link.to_ascii_lowercase();
    let is_known = lower.starts_with("https://") || lower.starts_with("http://");
    let is_odd = |letter: char| letter.is_whitespace() || letter.is_control() || letter == '"';
    is_known && !link.contains(is_odd)
}

/// O que a pessoa pediu no ícone ao lado do relógio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    Open,
    /// O menu, com o mouse neste ponto da tela. Só no Windows, onde quem o desenha é o programa.
    Menu(i32, i32),
    ToggleMic,
    ToggleAll,
    /// Sai da sala, e o programa continua.
    Leave,
    /// Fecha o perfil, e volta à escolha de quem está usando.
    LeaveProfile,
    Quit,
}

/// O menu do ícone onde quem o desenha é o sistema: cada opção, no idioma da pessoa.
pub type TrayMenu = Vec<(String, TrayEvent)>;

/// Nos testes, em qualquer sistema.
#[cfg(any(target_os = "linux", test))]
mod folders;

/// Onde fica o endereço do Wayland quando o programa prefere o X11.
pub const KEPT_WAYLAND: &str = "NEKO_KEPT_WAYLAND";

/// Tamanho da janela quando a tela permite.
pub const IDEAL: Size = Size { width: 1280.0, height: 800.0 };
/// Menor tamanho em que todas as telas do programa funcionam.
pub const MINIMUM: Size = Size { width: 840.0, height: 440.0 };
/// Sem este espaço, a janela abre maximizada, em vez de abrir apertada.
const COMFORTABLE: Size = Size { width: 1000.0, height: 600.0 };
/// Respiro entre a janela e as bordas da área livre.
const MARGIN: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

impl Size {
    fn at_most(self, limit: Self) -> Self {
        Self { width: self.width.min(limit.width), height: self.height.min(limit.height) }
    }
}

/// Área da tela sem a barra de tarefas.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorkArea {
    pub x: f32,
    pub y: f32,
    pub size: Size,
}

/// Janela inteira. A barra do topo é desenhada pelo programa.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub x: f32,
    pub y: f32,
    pub size: Size,
    pub minimum: Size,
    pub maximized: bool,
}

impl WorkArea {
    pub fn place(self) -> Placement {
        let free =
            Size { width: self.size.width - 2.0 * MARGIN, height: self.size.height - 2.0 * MARGIN };
        let size = IDEAL.at_most(free);
        Placement {
            x: self.x + (self.size.width - size.width) / 2.0,
            y: self.y + (self.size.height - size.height) / 2.0,
            size,
            minimum: MINIMUM.at_most(size),
            maximized: size.width < COMFORTABLE.width || size.height < COMFORTABLE.height,
        }
    }
}

/// Um monitor: a área livre, em pontos, e a escala.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub scale: f32,
}

impl Monitor {
    /// A janela como estava, com o canto em `x` e `y` pontos. Se o monitor mudou e ela não caberia
    /// ou não daria para alcançar o topo dela, volta para dentro.
    #[must_use]
    pub fn reopen(self, (x, y): (f32, f32), size: Size) -> ((f32, f32), Size) {
        /// Altura da barra do topo, e quanto dela precisa ficar à vista para se arrastar.
        const BAR: f32 = 40.0;
        const REACH: f32 = 160.0;
        let free = Size {
            width: (self.right - self.left) / self.scale,
            height: (self.bottom - self.top) / self.scale,
        };
        let wanted =
            Size { width: size.width.max(MINIMUM.width), height: size.height.max(MINIMUM.height) };
        let size = wanted.at_most(free);
        let shown = (x + size.width * self.scale).min(self.right) - x.max(self.left);
        let is_reachable = shown >= REACH * self.scale
            && y >= self.top - 1.0
            && y + BAR * self.scale <= self.bottom;
        if is_reachable {
            return ((x, y), size);
        }
        let inside =
            |at: f32, low: f32, high: f32, side: f32| at.min(high - side * self.scale).max(low);
        let x = inside(x, self.left, self.right, size.width);
        let y = inside(y, self.top, self.bottom, size.height);
        ((x, y), size)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_comes_back_where_it_was() {
        let screen = Monitor { left: 0.0, top: 0.0, right: 1920.0, bottom: 1032.0, scale: 1.0 };
        let size = |width, height| Size { width, height };
        let same = [
            ((300.0, 120.0), size(1000.0, 700.0)),
            // Um pouco para fora do lado, encostada como o Windows faz, ou na altura toda.
            ((-200.0, 50.0), size(1280.0, 800.0)),
            ((960.0, 0.0), size(960.0, 1032.0)),
        ];
        for (at, size) in same {
            assert_eq!(screen.reopen(at, size), (at, size));
        }
        // O monitor em que ela estava não existe mais, ou ficou menor.
        assert_eq!(
            screen.reopen((2500.0, 200.0), size(1000.0, 700.0)),
            ((920.0, 200.0), size(1000.0, 700.0))
        );
        let (at, small) = screen.reopen((-100.0, -900.0), size(3000.0, 2000.0));
        assert_eq!((at, small), ((0.0, 0.0), size(1920.0, 1032.0)));
        assert_eq!(screen.reopen((0.0, 0.0), size(10.0, 10.0)).1, MINIMUM);
        // Em 150%, à direita do principal.
        let other = Monitor { left: 1920.0, top: 0.0, right: 4480.0, bottom: 1400.0, scale: 1.5 };
        let place = ((2000.0, 60.0), size(1280.0, 800.0));
        assert_eq!(other.reopen(place.0, place.1), place);
    }

    #[test]
    fn local_clock_agrees_with_the_universal_one() {
        for seconds in [0, 951_782_400, 1_790_000_000, 1_798_761_599] {
            let moment = local_moment(seconds).unwrap();
            // Todo fuso do mundo fica entre -12 e +14 horas, em quartos de hora.
            let offset = moment.offset(seconds);
            assert!((-720..=840).contains(&offset) && offset % 15 == 0, "{moment:?} {offset}");
        }
        let noon = Moment { year: 2026, month: 9, day: 21, hour: 11, minute: 13, second: 20 };
        assert_eq!(noon.offset(1_790_000_000), -180);
    }

    /// Altura da barra de tarefas do Windows 11, em pixels lógicos.
    const TASKBAR: f32 = 48.0;
    const SCREENS: [(f32, f32); 9] = [
        (1280.0, 720.0),
        (1366.0, 768.0),
        (1600.0, 900.0),
        (1920.0, 1080.0),
        (1920.0, 1200.0),
        (2560.0, 1080.0),
        (2560.0, 1440.0),
        (3440.0, 1440.0),
        (3840.0, 2160.0),
    ];
    const SCALES: [f32; 7] = [1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];

    fn area(width: f32, height: f32, scale: f32) -> WorkArea {
        WorkArea {
            x: 0.0,
            y: 0.0,
            size: Size { width: width / scale, height: height / scale - TASKBAR },
        }
    }

    #[test]
    fn only_web_links_open() {
        assert!(is_web("https://a.com/ação?x=1&y=2") && is_web("HTTP://a.com"));
        for link in ["file:///C:/x.exe", "C:\\x.exe", "ms-settings:", "https://a.com \" /c", ""] {
            assert!(!is_web(link), "{link}");
        }
    }

    #[test]
    fn window_always_fits_in_the_free_area() {
        for (width, height) in SCREENS {
            for scale in SCALES {
                let area = area(width, height, scale);
                let window = area.place();
                let case = format!("{width}x{height} em {scale}: {window:?}");
                assert!(window.x >= area.x && window.y >= area.y, "{case}");
                assert!(window.x + window.size.width <= area.x + area.size.width, "{case}");
                assert!(window.y + window.size.height <= area.y + area.size.height, "{case}");
                assert!(window.minimum.width <= window.size.width, "{case}");
                assert!(window.minimum.height <= window.size.height, "{case}");
            }
        }
    }

    #[test]
    fn common_screens_open_as_documented() {
        let opened = |width, height, scale| {
            let window = area(width, height, scale).place();
            (window.size.width as u32, window.size.height as u32, window.maximized)
        };
        assert_eq!(opened(2560.0, 1440.0, 1.0), (1280, 800, false));
        assert_eq!(opened(1920.0, 1080.0, 1.0), (1280, 800, false));
        assert_eq!(opened(1920.0, 1080.0, 1.25), (1280, 768, false));
        assert_eq!(opened(1920.0, 1080.0, 1.5), (1232, 624, false));
        assert_eq!(opened(1366.0, 768.0, 1.0), (1280, 672, false));
        assert!(opened(1366.0, 768.0, 1.25).2);
        assert!(opened(1920.0, 1080.0, 2.0).2);
    }

    #[test]
    fn taskbar_on_the_left_or_top_pushes_the_window() {
        let area = WorkArea { x: 60.0, y: 48.0, size: Size { width: 1306.0, height: 720.0 } };
        let window = area.place();
        assert!(window.x >= 60.0 + MARGIN && window.y >= 48.0 + MARGIN, "{window:?}");
    }
}
