//! Um jogo em tela cheia exclusiva entrega a própria janela toda preta. Aqui, uma janela preta
//! com outra branca por cima, que o mouse atravessa, faz o mesmo: só o monitor vê o branco.
#![cfg(windows)]
#![allow(unsafe_code)] // Cria as janelas do teste e lê a imagem de volta.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use bandolargo_video::{
    Broadcast, Codec, Device, Publisher, Quality, Screen, Source, SourceId, preferred_adapter,
};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, LUID, WPARAM};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory4};
use windows::Win32::Graphics::Gdi::{
    BLACK_BRUSH, GET_STOCK_OBJECT_FLAGS, GetStockObject, HBRUSH, WHITE_BRUSH,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

const AT: (i32, i32) = (60, 60);
const SIZE: (i32, i32) = (640, 360);

unsafe extern "system" fn usual(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: repassa o que o sistema mandou.
    unsafe { DefWindowProcW(window, message, w, l) }
}

fn rectangle(class: PCWSTR, brush: GET_STOCK_OBJECT_FLAGS, extra: WINDOW_EX_STYLE) -> HWND {
    let extra = extra | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    // SAFETY: a classe vive até o programa fechar, e a janela também.
    unsafe {
        let kind = WNDCLASSW {
            lpfnWndProc: Some(usual),
            hbrBackground: HBRUSH(GetStockObject(brush).0),
            lpszClassName: class,
            ..Default::default()
        };
        assert_ne!(RegisterClassW(&raw const kind), 0);
        let style = WS_POPUP | WS_VISIBLE;
        let (x, y, width, height) = (AT.0, AT.1, SIZE.0, SIZE.1);
        let name = w!("prova");
        CreateWindowExW(extra, class, name, style, x, y, width, height, None, None, None, None)
    }
    .unwrap()
}

/// Abre as duas em outra thread, que cuida das mensagens delas.
fn open() -> SourceId {
    let (sender, window) = channel();
    std::thread::spawn(move || {
        let black = rectangle(w!("Preta"), BLACK_BRUSH, WINDOW_EX_STYLE(0));
        let white = rectangle(w!("Branca"), WHITE_BRUSH, WS_EX_LAYERED | WS_EX_TRANSPARENT);
        // SAFETY: janelas e mensagens desta thread.
        unsafe {
            SetLayeredWindowAttributes(white, COLORREF(0), 255, LWA_ALPHA).unwrap();
            sender.send(black.0 as isize).unwrap();
            let mut message = MSG::default();
            while GetMessageW(&raw mut message, None, 0, 0).as_bool() {
                DispatchMessageW(&raw const message);
            }
        }
    });
    SourceId::Window(window.recv().unwrap())
}

thread_local! {
    /// Um só para todas as leituras.
    static DEVICE: (ID3D11Device, ID3D11DeviceContext) = {
        let card = preferred_adapter().unwrap();
        let luid = LUID { LowPart: card as u32, HighPart: (card >> 32) as i32 };
        // SAFETY: os objetos vivem durante as chamadas.
        unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory1().unwrap();
            let adapter: IDXGIAdapter = factory.EnumAdapterByLuid(luid).unwrap();
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                Default::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&raw mut device),
                None,
                Some(&raw mut context),
            )
            .unwrap();
            (device.unwrap(), context.unwrap())
        }
    };
}

/// Cor do meio da imagem, em azul, verde e vermelho.
fn middle(screen: &Screen) -> Option<[u8; 3]> {
    let frame = screen.latest()?;
    let (device, context) = DEVICE.with(Clone::clone);
    // SAFETY: os objetos vivem durante as chamadas, e só um ponto dentro da imagem é lido.
    unsafe {
        let shared = frame.texture.open_on(&device).unwrap();
        let mut description = D3D11_TEXTURE2D_DESC::default();
        shared.GetDesc(&raw mut description);
        description.Usage = D3D11_USAGE_STAGING;
        description.BindFlags = 0;
        description.MiscFlags = 0;
        description.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        let mut readable = None;
        device.CreateTexture2D(&raw const description, None, Some(&raw mut readable)).unwrap();
        let readable = readable.unwrap();
        context.CopyResource(&readable, &shared);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        context.Map(&readable, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped)).unwrap();
        let (x, y) = (frame.size.0 as usize / 2, frame.size.1 as usize / 2);
        let start = mapped.pData.cast::<u8>().add(y * mapped.RowPitch as usize + x * 4);
        Some([*start, *start.add(1), *start.add(2)])
    }
}

#[test]
#[ignore = "precisa de placa de vídeo e abre janelas pequenas no canto da tela"]
fn black_window_comes_from_the_monitor_unless_covered() {
    Screen::set_window_adapter(preferred_adapter().unwrap());
    let size = (SIZE.0 as u32, SIZE.1 as u32);
    let source = Source {
        id: open(),
        name: "prova".into(),
        size,
        hertz: 60,
        process: None,
        is_primary: false,
    };
    let mirror = Arc::new(Screen::default());
    let wanted = Broadcast {
        source,
        region: None,
        quality: Quality { height: None, fps: 60 },
        codecs: vec![Codec::H264],
        bitrate: 2_000_000,
        device: Device::Automatic,
        mirror: Some(mirror.clone()),
    };
    let count = Arc::new(AtomicU64::new(0));
    let counter = count.clone();
    let publisher = Publisher::start(wanted, move |_| {
        counter.fetch_add(1, Ordering::Relaxed);
    });
    let since = Instant::now();
    while middle(&mirror).is_none_or(|color| color[0] < 200) {
        assert!(since.elapsed() < Duration::from_secs(5), "{:?}", middle(&mirror));
        std::thread::sleep(Duration::from_millis(50));
    }
    println!("o monitor entrou no lugar em {:?}: {:?}", since.elapsed(), middle(&mirror));
    assert_eq!((publisher.ended(), mirror.latest().unwrap().size), (None, size));

    // Outro programa passa na frente. A imagem dele não pode sair.
    let form = "Add-Type -AssemblyName System.Windows.Forms; $f=New-Object Windows.Forms.Form; \
                $f.FormBorderStyle='None'; $f.TopMost=$true; $f.StartPosition='Manual'; \
                $f.SetBounds(200,160,300,160); $f.BackColor='Red'; \
                $t=New-Object Windows.Forms.Timer; $t.Interval=2500; $t.Add_Tick({$f.Close()}); \
                $t.Start(); [Windows.Forms.Application]::Run($f)";
    let mut cover = std::process::Command::new("powershell")
        .args(["-NoProfile", "-STA", "-Command", form])
        .spawn()
        .unwrap();
    while cover.try_wait().unwrap().is_none() {
        let color = middle(&mirror).unwrap();
        assert!(color.iter().all(|part| *part > 200), "vazou: {color:?}");
        std::thread::sleep(Duration::from_millis(15));
    }
    assert_eq!(publisher.ended(), None);
    println!("{} quadros, nenhum com o outro programa", count.load(Ordering::Relaxed));
}

/// A tela inteira, enquanto um jogo a toma só para si. Ocupa o monitor por alguns segundos.
///
/// Antes: `cargo build --release -p prototipo-chamada --example jogo_exclusivo`. Com
/// `BANDO_MODE=1920x1080`, ele também muda a resolução. Com `BANDO_WINDOW=1`, só a janela dele é
/// compartilhada.
#[test]
#[ignore = "toma a tela inteira por alguns segundos"]
fn whole_screen_shows_a_game_that_took_it() {
    Screen::set_window_adapter(preferred_adapter().unwrap());
    let game =
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/release/examples/jogo_exclusivo.exe");
    let mut game = std::process::Command::new(game);
    game.arg("7").env("__COMPAT_LAYER", "DISABLEDXMAXIMIZEDWINDOWEDMODE");
    if let Ok(mode) = std::env::var("BANDO_MODE") {
        game.args(mode.split('x'));
    }
    let is_window = std::env::var_os("BANDO_WINDOW").is_some();
    let mut running = None;
    if is_window {
        running = Some(game.spawn().unwrap());
        std::thread::sleep(Duration::from_millis(1500));
    }
    let mut sources = bandolargo_video::list().into_iter();
    let source = sources.find(|source| !is_window || source.name.contains("Jogo exclusivo"));
    let source = source.unwrap();
    println!("{source:?}");
    let mirror = Arc::new(Screen::default());
    let wanted = Broadcast {
        source,
        region: None,
        quality: Quality { height: Some(720), fps: 60 },
        codecs: vec![Codec::H264],
        bitrate: 5_000_000,
        device: Device::Automatic,
        mirror: Some(mirror.clone()),
    };
    let publisher = Publisher::start(wanted, |_| {});
    if running.is_none() {
        std::thread::sleep(Duration::from_millis(1500));
    }
    let mut game = running.unwrap_or_else(|| game.spawn().unwrap());
    let start = Instant::now();
    // As duas cores do jogo. O que se vê muda quatro vezes por segundo.
    let kind = |color: [u8; 3]| match color {
        [_, g, r] if r > 180 && g < 110 => Some('v'),
        [_, g, r] if g > 160 && r < 90 => Some('g'),
        _ => None,
    };
    let (mut seen, mut last, mut first) = (0, None, None);
    while game.try_wait().unwrap().is_none() {
        assert!(start.elapsed() < Duration::from_secs(20), "o jogo não fechou");
        let now = middle(&mirror).and_then(kind);
        if now.is_some() && now != last {
            seen += 1;
            last = now;
            first.get_or_insert(start.elapsed());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    println!("{seen} trocas de cor vistas, a primeira em {first:?}, {:?}", publisher.stats());
    // A janela do jogo acaba com ele. A tela inteira continua.
    assert!(is_window || publisher.ended().is_none());
    // Sete segundos dão umas 28 trocas.
    assert!(seen >= 14, "só {seen}");
    if is_window {
        return;
    }
    // Depois do jogo, a área de trabalho volta.
    let before = mirror.latest().unwrap().captured_at;
    std::thread::sleep(Duration::from_millis(2500));
    assert!(mirror.latest().unwrap().captured_at > before && publisher.ended().is_none());
    assert!(middle(&mirror).and_then(kind).is_none(), "ficou na última imagem do jogo");
}
