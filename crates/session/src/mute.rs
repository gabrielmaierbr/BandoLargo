//! Microfone e áudio total.

/// Fonte única do que se envia e do que se ouve.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MuteState {
    mic_muted: bool,
    deafened: bool,
}

/// O que um comando mudou. Cada mudança toca um som só.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    MicOff,
    MicOn,
    DeafenOn,
    DeafenOff,
}

impl MuteState {
    pub const fn new(mic_muted: bool) -> Self {
        Self { mic_muted, deafened: false }
    }

    /// `None` com o áudio total desligado: o microfone fica bloqueado até ele voltar.
    pub fn toggle_mic(&mut self) -> Option<Change> {
        if self.deafened {
            return None;
        }
        self.mic_muted = !self.mic_muted;
        Some(if self.mic_muted { Change::MicOff } else { Change::MicOn })
    }

    /// Ao voltar, o microfone fica como estava antes.
    pub fn toggle_deafen(&mut self) -> Change {
        self.deafened = !self.deafened;
        if self.deafened { Change::DeafenOn } else { Change::DeafenOff }
    }

    pub const fn sends_voice(self) -> bool {
        !self.mic_muted && !self.deafened
    }

    pub const fn is_deafened(self) -> bool {
        self.deafened
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deafening_restores_the_microphone_as_it_was() {
        for muted in [false, true] {
            let mut state = MuteState::new(muted);
            assert_eq!(state.toggle_deafen(), Change::DeafenOn);
            assert!(!state.sends_voice() && state.is_deafened());
            assert_eq!(state.toggle_mic(), None);
            assert!(!state.sends_voice());
            assert_eq!(state.toggle_deafen(), Change::DeafenOff);
            assert_eq!(state, MuteState::new(muted));
        }
    }

    #[test]
    fn microphone_toggles_alone() {
        let mut state = MuteState::default();
        assert_eq!(state.toggle_mic(), Some(Change::MicOff));
        assert!(!state.sends_voice() && !state.is_deafened());
        assert_eq!(state.toggle_mic(), Some(Change::MicOn));
        assert!(state.sends_voice());
    }
}
