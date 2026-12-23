//! Ícone ao lado do relógio, para o programa continuar aberto com a janela fechada.
#![allow(unsafe_code)] // Janela invisível que recebe os cliques do ícone.

use std::cell::RefCell;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_NONE, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NIM_SETVERSION, NIN_SELECT, NOTIFY_ICON_MESSAGE, NOTIFYICON_VERSION_4,
    NOTIFYICONDATAW, NOTIFYICONDATAW_0, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyMenu, DestroyWindow, DispatchMessageW, GetMessageW, GetSystemMetrics, HICON, IMAGE_ICON,
    LR_DEFAULTCOLOR, LoadImageW, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SM_CXSMICON, SM_CYSMICON, SetForegroundWindow, SetMenuDefaultItem,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WINDOW_EX_STYLE, WM_APP,
    WM_CLOSE, WM_CONTEXTMENU, WM_DESTROY, WM_NULL, WM_USER, WNDCLASSW, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::{TrayEvent, TrayWords};

const CLICK: u32 = WM_APP + 1;
const NOTICE: u32 = WM_APP + 2;
const NEWS: u32 = WM_APP + 3;
const MARKED: &[u8] = include_bytes!("../../../assets/brand/icone-aviso-32.png");
/// O mesmo que escolher com o mouse, pelo teclado.
const NIN_KEYSELECT: u32 = WM_USER + 1;
const OPEN: usize = 1;
const QUIT: usize = 2;

#[derive(Default)]
struct Shared {
    words: TrayWords,
    notice: Option<(String, String)>,
    /// Há algo novo para ver: o ícone ganha um ponto vermelho.
    has_news: bool,
}

/// O que a thread do ícone precisa ao receber uma mensagem.
struct State {
    shared: Arc<Mutex<Shared>>,
    send: Box<dyn Fn(TrayEvent)>,
    /// O Explorer reiniciou, e o ícone precisa voltar.
    created: u32,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Descartar tira o ícone.
pub struct Tray {
    window: isize,
    shared: Arc<Mutex<Shared>>,
}

impl Tray {
    /// `None` quando o sistema não tem onde mostrar.
    pub fn open(words: TrayWords, send: impl Fn(TrayEvent) + Send + 'static) -> Option<Self> {
        let shared = Arc::new(Mutex::new(Shared { words, ..Shared::default() }));
        let (ready, window) = channel();
        let theirs = shared.clone();
        std::thread::spawn(move || run(theirs, Box::new(send), &ready));
        Some(Self { window: window.recv().ok()?, shared })
    }

    pub fn set_words(&self, words: TrayWords) {
        lock(&self.shared).words = words;
    }

    /// Aviso do sistema, ao lado do ícone.
    pub fn notify(&self, title: &str, text: &str) {
        lock(&self.shared).notice = Some((title.to_owned(), text.to_owned()));
        self.post(NOTICE);
    }

    /// Põe ou tira o ponto vermelho.
    pub fn set_news(&self, on: bool) {
        if std::mem::replace(&mut lock(&self.shared).has_news, on) != on {
            self.post(NEWS);
        }
    }

    fn post(&self, message: u32) {
        let window = HWND(self.window as *mut _);
        // SAFETY: só põe uma mensagem na fila da nossa janela. Sem ela, devolve erro.
        let _ = unsafe { PostMessageW(Some(window), message, WPARAM(0), LPARAM(0)) };
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.post(WM_CLOSE);
    }
}

fn run(shared: Arc<Mutex<Shared>>, send: Box<dyn Fn(TrayEvent)>, ready: &Sender<isize>) {
    // SAFETY: a classe e a janela são desta thread, que cuida das mensagens até a janela fechar.
    unsafe {
        let class = w!("BandoLargo.Bandeja");
        let kind =
            WNDCLASSW { lpfnWndProc: Some(handle), lpszClassName: class, ..WNDCLASSW::default() };
        // Já registrada, em outra vez que o ícone abriu, também serve.
        RegisterClassW(&raw const kind);
        let created = RegisterWindowMessageW(w!("TaskbarCreated"));
        STATE.set(Some(State { shared, send, created }));
        // Invisível, mas de primeiro nível: só essas recebem o aviso do Explorer.
        let none = WINDOW_EX_STYLE::default();
        let window =
            CreateWindowExW(none, class, class, WS_POPUP, 0, 0, 0, 0, None, None, None, None);
        let Ok(window) = window else { return };
        if !add(window) || ready.send(window.0 as isize).is_err() {
            let _ = DestroyWindow(window);
            return;
        }
        let mut message = MSG::default();
        while GetMessageW(&raw mut message, None, 0, 0).as_bool() {
            DispatchMessageW(&raw const message);
        }
    }
}

fn data(window: HWND) -> NOTIFYICONDATAW {
    let size = u32::try_from(size_of::<NOTIFYICONDATAW>()).unwrap_or_default();
    NOTIFYICONDATAW { cbSize: size, hWnd: window, uID: 1, ..NOTIFYICONDATAW::default() }
}

fn put(text: &str, target: &mut [u16]) {
    let room = target.len() - 1;
    for (to, from) in target[..room].iter_mut().zip(text.encode_utf16()) {
        *to = from;
    }
}

fn tell(what: NOTIFY_ICON_MESSAGE, data: &NOTIFYICONDATAW) -> bool {
    // SAFETY: a estrutura diz o próprio tamanho e vive durante a chamada.
    unsafe { Shell_NotifyIconW(what, data) }.as_bool()
}

fn add(window: HWND) -> bool {
    let mut icon = data(window);
    icon.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    icon.uCallbackMessage = CLICK;
    icon.hIcon = current_icon();
    put("BandoLargo", &mut icon.szTip);
    // Um ícone que ficou de antes sai primeiro.
    tell(NIM_DELETE, &icon);
    let added = tell(NIM_ADD, &icon);
    icon.Anonymous = NOTIFYICONDATAW_0 { uVersion: NOTIFYICON_VERSION_4 };
    added && tell(NIM_SETVERSION, &icon)
}

/// O do programa ou, quando há novidade, o mesmo com o ponto vermelho.
fn current_icon() -> HICON {
    let has_news = |state: &Option<State>| Some(lock(&state.as_ref()?.shared).has_news);
    if STATE.with_borrow(has_news) != Some(true) {
        return own_icon();
    }
    // SAFETY: a imagem faz parte do programa, e o Windows só a lê.
    unsafe {
        let (width, height) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        CreateIconFromResourceEx(MARKED, true, 0x0003_0000, width, height, LR_DEFAULTCOLOR)
            .unwrap_or_else(|_| own_icon())
    }
}

fn show_news(window: HWND) {
    let mut icon = data(window);
    icon.uFlags = NIF_ICON;
    icon.hIcon = current_icon();
    tell(NIM_MODIFY, &icon);
}

/// O do programa, no tamanho que a bandeja usa.
fn own_icon() -> HICON {
    // SAFETY: consulta aos recursos do próprio programa. O 1 é o número do ícone nele.
    unsafe {
        let program = GetModuleHandleW(None).ok().map(Into::into);
        let (width, height) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        let name = PCWSTR(std::ptr::without_provenance(1));
        LoadImageW(program, name, IMAGE_ICON, width, height, LR_DEFAULTCOLOR)
            .map(|icon| HICON(icon.0))
            .unwrap_or_default()
    }
}

fn show_notice(window: HWND) {
    let notice = STATE.with_borrow(|state| lock(&state.as_ref()?.shared).notice.take());
    let Some((title, text)) = notice else { return };
    let mut icon = data(window);
    icon.uFlags = NIF_INFO;
    icon.dwInfoFlags = NIIF_NONE;
    put(&title, &mut icon.szInfoTitle);
    put(&text, &mut icon.szInfo);
    tell(NIM_MODIFY, &icon);
}

fn choose(window: HWND, (x, y): (i32, i32)) -> Option<TrayEvent> {
    let words = STATE.with_borrow(|state| Some(lock(&state.as_ref()?.shared).words.clone()))?;
    // SAFETY: o menu é criado e apagado aqui. Sem a nossa janela na frente, ele não fecharia ao
    // clicar fora, e a mensagem vazia no fim é o que o Windows pede para isso.
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let _ = AppendMenuW(menu, MF_STRING, OPEN, &HSTRING::from(words.open));
        let _ = AppendMenuW(menu, MF_STRING, QUIT, &HSTRING::from(words.quit));
        let _ = SetMenuDefaultItem(menu, 0, 1);
        let _ = SetForegroundWindow(window);
        let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
        let chosen = TrackPopupMenu(menu, flags, x, y, None, window, None);
        let _ = PostMessageW(Some(window), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        match usize::try_from(chosen.0) {
            Ok(OPEN) => Some(TrayEvent::Open),
            Ok(QUIT) => Some(TrayEvent::Quit),
            _ => None,
        }
    }
}

fn send(event: TrayEvent) {
    STATE.with_borrow(|state| {
        if let Some(state) = state {
            (state.send)(event);
        }
    });
}

unsafe extern "system" fn handle(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let created =
        STATE.with_borrow(|state| state.as_ref().is_some_and(|state| state.created == message));
    match message {
        _ if created => {
            add(window);
        }
        CLICK => match (l.0 & 0xffff) as u32 {
            NIN_SELECT | NIN_KEYSELECT => send(TrayEvent::Open),
            WM_CONTEXTMENU => {
                // Onde o mouse está, com sinal: o monitor pode ficar à esquerda do principal.
                let (x, y) = (w.0 as u16 as i16, (w.0 >> 16) as u16 as i16);
                if let Some(event) = choose(window, (x.into(), y.into())) {
                    send(event);
                }
            }
            _ => {}
        },
        NOTICE => show_notice(window),
        NEWS => show_news(window),
        WM_CLOSE => {
            tell(NIM_DELETE, &data(window));
            // SAFETY: a janela é desta thread.
            let _ = unsafe { DestroyWindow(window) };
        }
        // SAFETY: encerra as mensagens desta thread.
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        // SAFETY: repassa o que o sistema mandou.
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marked_icon_is_ready_for_the_tray() {
        // SAFETY: a imagem faz parte do programa, e o Windows só a lê.
        let icon =
            unsafe { CreateIconFromResourceEx(MARKED, true, 0x0003_0000, 20, 20, LR_DEFAULTCOLOR) };
        assert!(!icon.unwrap().is_invalid());
    }
}
