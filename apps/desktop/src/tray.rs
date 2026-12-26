//! O ícone ao lado do relógio, e uma cópia só do programa aberta.

use std::sync::{Mutex, MutexGuard, PoisonError};

use nekoyobu_i18n::Texts;
use nekoyobu_session::MuteState;
use nekoyobu_storage::place;
use nekoyobu_window::{Instance, Tray, TrayEvent, TrayMenu, only};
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
    Tray::open(menu(t, None, false), send)
}

/// O que o ícone oferece. `mute` só existe em uma chamada, e `has_profile`, com um perfil aberto. Dele só
/// se sai fora de uma chamada, como em Preferências.
pub fn menu(t: &Texts, mute: Option<MuteState>, has_profile: bool) -> TrayMenu {
    let t = &t.tray;
    let mut all = vec![(t.open, TrayEvent::Open)];
    if let Some(mute) = mute {
        let mic = if mute.is_mic_muted() { t.mic_on } else { t.mic_off };
        let sound = if mute.is_deafened() { t.all_on } else { t.all_off };
        all.push((mic, TrayEvent::ToggleMic));
        all.push((sound, TrayEvent::ToggleAll));
        all.push((t.leave, TrayEvent::Leave));
    } else if has_profile {
        all.push((t.leave_profile, TrayEvent::LeaveProfile));
    }
    all.push((t.quit, TrayEvent::Quit));
    all.into_iter().map(|(label, event)| (label.to_owned(), event)).collect()
}

/// Falso quando o programa já está aberto neste computador, venha de que pasta vier. A janela de lá
/// aparece, e este deve fechar. `NEKO_OUTRO` separa as cópias de teste da que está em uso.
pub fn claim() -> bool {
    let Some(data) = place::data() else { return true };
    let only = only().map(|name| match std::env::var("NEKO_OUTRO") {
        Ok(other) => format!("{name}-{other}"),
        Err(_) => name,
    });
    let instance = Instance::claim(&only, &data, || send(TrayEvent::Open));
    let is_first = instance.is_some();
    *lock(&HELD) = instance;
    is_first
}

/// Deixa outro assumir, como a versão nova que está para abrir.
pub fn release() {
    *lock(&HELD) = None;
}
