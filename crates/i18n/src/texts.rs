/// Todos os textos do programa, agrupados por tela.
///
/// Textos com valores são funções, porque a ordem das palavras muda por idioma.
#[derive(Debug)]
pub struct Texts {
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
