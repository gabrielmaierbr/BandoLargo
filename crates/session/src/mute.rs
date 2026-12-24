//! Microfone e áudio total.

/// Fonte única do que se envia e do que se ouve.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MuteState {
    mic_muted: bool,
    deafened: bool,
    /// Quem cuida do servidor calou esta pessoa.
    hushed: bool,
    /// No modo de apertar para falar, se a tecla está apertada.
    push: Option<bool>,
    /// Quanto o áudio total está reduzido, em porcentagem.
    cut: u8,
}

/// As reduções que se pode escolher.
pub const CUTS: [u8; 3] = [25, 50, 75];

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
        Self { mic_muted, deafened: false, hushed: false, push: None, cut: 0 }
    }

    /// `None` com o áudio total desligado, ou calada pela administração: o microfone fica bloqueado
    /// até isso acabar.
    pub fn toggle_mic(&mut self) -> Option<Change> {
        if self.deafened || self.hushed {
            return None;
        }
        self.mic_muted = !self.mic_muted;
        Some(if self.mic_muted { Change::MicOff } else { Change::MicOn })
    }

    /// Ao voltar, o microfone fica como estava antes.
    pub fn toggle_deafen(&mut self) -> Change {
        self.deafened = !self.deafened;
        // Ao voltar, falar exige apertar de novo.
        self.push = self.push.map(|_| false);
        if self.deafened { Change::DeafenOn } else { Change::DeafenOff }
    }

    pub const fn sends_voice(self) -> bool {
        !self.mic_muted && !self.deafened && !self.hushed && !matches!(self.push, Some(false))
    }

    /// Como os outros me veem. Esperar a tecla não é estar mudo.
    pub const fn is_mic_muted(self) -> bool {
        self.mic_muted || self.deafened || self.hushed
    }

    /// A pessoa mesma desligou o microfone.
    pub const fn chose_silence(self) -> bool {
        self.mic_muted
    }

    pub const fn is_hushed(self) -> bool {
        self.hushed
    }

    /// Quando acaba, o microfone volta a ser como a pessoa o deixou. Falso se nada mudou.
    pub fn set_hushed(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.hushed, on) != on
    }

    /// Liga ou desliga o modo de apertar para falar.
    pub fn set_push_to_talk(&mut self, on: bool) {
        if self.push.is_some() != on {
            self.push = on.then_some(false);
        }
    }

    /// A tecla de falar foi apertada ou solta. Com o áudio total desligado, não vale.
    pub fn hold_to_talk(&mut self, on: bool) {
        if let Some(held) = &mut self.push {
            *held = on && !self.deafened;
        }
    }

    /// `None` com o microfone sempre aberto. Dentro, se a tecla está apertada.
    pub const fn push_to_talk(self) -> Option<bool> {
        self.push
    }

    /// Reduz o que se ouve e o que se fala, sem silenciar. A mesma de novo, ou zero, volta ao normal.
    pub const fn reduce(&mut self, cut: u8) {
        self.cut = if self.cut == cut || cut > 99 { 0 } else { cut };
    }

    pub const fn cut(self) -> u8 {
        self.cut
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
    fn voice_goes_out_only_while_the_key_is_held() {
        let mut state = MuteState::default();
        state.set_push_to_talk(true);
        assert!(!state.sends_voice() && !state.is_mic_muted());
        state.hold_to_talk(true);
        assert!(state.sends_voice());
        // Silenciar tudo com a tecla apertada: ao voltar, é preciso apertar de novo.
        state.toggle_deafen();
        state.hold_to_talk(true);
        assert!(!state.sends_voice());
        state.toggle_deafen();
        assert!(!state.sends_voice());
        state.hold_to_talk(true);
        // Mudo vale mais que a tecla.
        state.toggle_mic();
        assert!(!state.sends_voice() && state.is_mic_muted());
        state.toggle_mic();
        state.set_push_to_talk(false);
        assert!(state.sends_voice());
        state.hold_to_talk(false);
        assert!(state.sends_voice());
    }

    #[test]
    fn only_who_hushed_someone_undoes_it() {
        let mut state = MuteState::default();
        assert!(state.set_hushed(true) && !state.set_hushed(true));
        assert!(!state.sends_voice() && state.is_mic_muted() && !state.chose_silence());
        assert_eq!(state.toggle_mic(), None);
        state.set_push_to_talk(true);
        state.hold_to_talk(true);
        assert!(!state.sends_voice(), "nem com a tecla");
        state.set_push_to_talk(false);
        assert!(state.set_hushed(false) && state.sends_voice());
    }

    #[test]
    fn reducing_is_not_muting() {
        let mut state = MuteState::default();
        state.reduce(50);
        assert!(state.cut() == 50 && state.sends_voice() && !state.is_mic_muted());
        // Silenciar tudo e voltar não esquece a redução.
        state.toggle_deafen();
        state.toggle_deafen();
        assert_eq!(state.cut(), 50);
        state.reduce(75);
        assert_eq!(state.cut(), 75);
        state.reduce(75);
        assert_eq!(state, MuteState::default());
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
