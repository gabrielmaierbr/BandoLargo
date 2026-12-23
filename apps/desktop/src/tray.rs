//! O ícone ao lado do relógio, e uma cópia só do programa aberta.

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use bandolargo_i18n::Texts;
use bandolargo_session::MuteState;
use bandolargo_window::{Instance, Tray, TrayEvent, TrayMenu};
use tokio::sync::Notify;

static EVENTS: Mutex<Vec<TrayEvent>> = Mutex::new(Vec::new());
static ARRIVED: Notify = Notify::const_new();
/// Enquanto existir, abrir de novo só traz esta janela.
static HELD: Mutex<Option<Instance>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn send(event: TrayEvent) {
    lock(&EVENTS).push(event);
    ARRIVED.notify_one();
}

/// O que a pessoa pediu fora da janela.
pub async fn next() -> TrayEvent {
    loop {
        let first = {
            let mut events = lock(&EVENTS);
            (!events.is_empty()).then(|| events.remove(0))
        };
        match first {
            Some(event) => return event,
            None => ARRIVED.notified().await,
        }
    }
}

pub fn open(t: &Texts) -> Option<Tray> {
    Tray::open(menu(t, None), send)
}

/// O que o ícone oferece. `mute` só existe em uma chamada.
pub fn menu(t: &Texts, mute: Option<MuteState>) -> TrayMenu {
    let t = &t.tray;
    let mut all = vec![(t.open, TrayEvent::Open)];
    if let Some(mute) = mute {
        let mic = if mute.is_mic_muted() { t.mic_on } else { t.mic_off };
        let sound = if mute.is_deafened() { t.all_on } else { t.all_off };
        all.push((mic, TrayEvent::ToggleMic));
        all.push((sound, TrayEvent::ToggleAll));
        all.push((t.leave, TrayEvent::Leave));
    }
    all.push((t.quit, TrayEvent::Quit));
    all.into_iter().map(|(label, event)| (label.to_owned(), event)).collect()
}

/// Falso quando o programa já está aberto. A janela de lá aparece, e este deve fechar.
pub fn claim() -> bool {
    // No AppImage, o arquivo que a pessoa abriu, e não a pasta temporária de onde ele roda.
    let program = std::env::var_os("APPIMAGE").map(PathBuf::from);
    let Some(program) = program.or_else(|| std::env::current_exe().ok()) else { return true };
    let instance = Instance::claim(&program, || send(TrayEvent::Open));
    let is_first = instance.is_some();
    *lock(&HELD) = instance;
    is_first
}

/// Deixa outro assumir, como a versão nova que está para abrir.
pub fn release() {
    *lock(&HELD) = None;
}
