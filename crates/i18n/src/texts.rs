/// Todos os textos do programa, agrupados por tela.
///
/// Textos com valores são funções, porque a ordem das palavras muda por idioma.
#[derive(Debug)]
pub struct Texts {
    pub home: HomeTexts,
    pub lobby: LobbyTexts,
    pub room: RoomTexts,
    pub end: EndTexts,
    pub settings: SettingsTexts,
    pub actions: ActionTexts,
    pub cues: CueTexts,
    pub common: CommonTexts,
    pub capture: CaptureTexts,
    pub call: CallTexts,
}

#[derive(Debug)]
pub struct CommonTexts {
    pub language: &'static str,
}

#[derive(Debug)]
pub struct CaptureTexts {
    pub window_title: &'static str,
    pub start: &'static str,
    pub stop: &'static str,
    pub idle_hint: &'static str,
    pub waiting_frame: &'static str,
    pub resolution: &'static str,
    pub path: &'static str,
    pub path_gpu: &'static str,
    pub path_memory: &'static str,
    pub captured: &'static str,
    pub displayed: &'static str,
    pub copy_time: &'static str,
    pub upload_time: &'static str,
    pub total_time: &'static str,
    pub unsupported: &'static str,
    pub failed: fn(&str) -> String,
}

#[derive(Debug)]
pub struct CallTexts {
    pub window_title: &'static str,
    pub intro: &'static str,
    pub host: &'static str,
    pub join: &'static str,
    pub invite_hint: &'static str,
    pub invite_label: &'static str,
    pub copy: &'static str,
    pub copied: &'static str,
    pub waiting: &'static str,
    pub firewall: &'static str,
    pub connecting: &'static str,
    pub cancel: &'static str,
    pub invalid_invite: &'static str,
    pub leave: &'static str,
    pub mute: &'static str,
    pub unmute: &'static str,
    pub muted: &'static str,
    pub share: &'static str,
    pub stop_sharing: &'static str,
    pub sharing: &'static str,
    pub no_screen: &'static str,
    pub waiting_screen: &'static str,
    pub ended: &'static str,
    pub screen_delay: &'static str,
    pub voice_delay: &'static str,
    pub round_trip: &'static str,
    pub bandwidth: &'static str,
    pub codec: &'static str,
    pub voice_lost: &'static str,
    pub repairs: &'static str,
    pub measure: &'static str,
    pub measuring: &'static str,
    pub measured: &'static str,
    pub game: &'static str,
    pub game_waiting: &'static str,
    pub game_running: &'static str,
    pub game_paused: &'static str,
    pub game_denied: &'static str,
    pub call_failed: fn(&str) -> String,
    pub screen_failed: fn(&str) -> String,
}

/// Tela inicial.
#[derive(Debug)]
pub struct HomeTexts {
    pub settings: &'static str,
    pub create_title: &'static str,
    pub nickname: &'static str,
    pub nickname_hint: &'static str,
    pub create: &'static str,
    pub join_title: &'static str,
    pub invite: &'static str,
    pub invite_hint: &'static str,
    pub paste: &'static str,
    pub join: &'static str,
    pub bad_invite: &'static str,
    pub welcome: &'static str,
    pub welcome_text: &'static str,
}

/// Antes de entrar na chamada.
#[derive(Debug)]
pub struct LobbyTexts {
    pub title: &'static str,
    pub new_room: &'static str,
    pub their_room: &'static str,
    pub microphone: &'static str,
    pub level: &'static str,
    pub level_hint: &'static str,
    pub output: &'static str,
    pub system_default: &'static str,
    pub join_muted: &'static str,
    pub enter: &'static str,
    pub no_microphone: &'static str,
    pub internet: &'static str,
    pub internet_hint: &'static str,
}

/// Dentro da chamada.
#[derive(Debug)]
pub struct RoomTexts {
    pub name: fn(&str) -> String,
    pub entering: &'static str,
    pub waiting: &'static str,
    pub people_button: &'static str,
    pub returning: &'static str,
    pub reconnecting_title: &'static str,
    pub reconnecting_text: &'static str,
    pub new_host: fn(&str) -> String,
    pub you_host: &'static str,
    pub wants_in: fn(&str) -> String,
    pub accept: &'static str,
    pub refuse: &'static str,
    pub approval: &'static str,
    pub approval_hint: &'static str,
    pub make_host: &'static str,
    pub remove: &'static str,
    pub remove_title: fn(&str) -> String,
    pub remove_text: &'static str,
    pub path_local: &'static str,
    pub path_internet: &'static str,
    pub path_relayed: &'static str,
    pub quality: fn(&str, &str, &str) -> String,
    pub reach_checking: &'static str,
    pub reach_open: &'static str,
    pub reach_no_router: &'static str,
    pub reach_refused: &'static str,
    pub reach_shared: &'static str,
    pub only_you: &'static str,
    pub people: fn(&str) -> String,
    pub connected: &'static str,
    pub connecting: &'static str,
    pub you: &'static str,
    pub host: &'static str,
    pub invite: &'static str,
    pub copy: &'static str,
    pub copied: &'static str,
    pub renew: &'static str,
    pub empty_title: &'static str,
    pub empty_text: &'static str,
    pub local_only: &'static str,
    pub firewall: &'static str,
    pub mic: &'static str,
    pub mic_muted: &'static str,
    pub mic_locked: &'static str,
    pub mic_missing: &'static str,
    pub all: &'static str,
    pub all_muted: &'static str,
    pub settings: &'static str,
    pub leave: &'static str,
    pub end_title: &'static str,
    pub end_text: &'static str,
    pub end: &'static str,
    pub missing_title: &'static str,
    pub missing_text: &'static str,
    pub silent_title: &'static str,
    pub silent_text: &'static str,
    pub choose_other: &'static str,
    pub locked_hint: &'static str,
}

/// Por que a chamada acabou.
#[derive(Debug)]
pub struct EndTexts {
    pub closed: &'static str,
    pub lost: &'static str,
    pub removed: &'static str,
    pub denied: &'static str,
    pub wrong_invite: &'static str,
    pub full: &'static str,
    pub version: &'static str,
    pub unreachable: &'static str,
    pub no_path: &'static str,
    pub failed: fn(&str) -> String,
}

/// Preferências.
#[derive(Debug)]
pub struct SettingsTexts {
    pub title: &'static str,
    pub back: &'static str,
    pub voice: &'static str,
    pub sounds: &'static str,
    pub look: &'static str,
    pub connection: &'static str,
    pub internet: &'static str,
    pub internet_hint: &'static str,
    pub stun: &'static str,
    pub stun_hint: &'static str,
    pub turn: &'static str,
    pub turn_hint: &'static str,
    pub turn_user: &'static str,
    pub turn_password: &'static str,
    pub test: &'static str,
    pub testing: &'static str,
    pub test_ok: fn(&str) -> String,
    pub test_silent: &'static str,
    pub play_sounds: &'static str,
    pub play_sounds_hint: &'static str,
    pub volume: &'static str,
    pub listen: &'static str,
    pub theme: &'static str,
    pub dark: &'static str,
    pub light: &'static str,
    pub system: &'static str,
    pub language: &'static str,
    pub not_saved: &'static str,
}

/// Botões que se repetem.
#[derive(Debug)]
pub struct ActionTexts {
    pub cancel: &'static str,
    pub dismiss: &'static str,
}

/// Nome de cada som, em Preferências.
#[derive(Debug)]
pub struct CueTexts {
    pub mic_on: &'static str,
    pub mic_off: &'static str,
    pub deafen_on: &'static str,
    pub deafen_off: &'static str,
    pub join_self: &'static str,
    pub leave_self: &'static str,
    pub join_peer: &'static str,
    pub leave_peer: &'static str,
    pub ended: &'static str,
}
