//! Atalhos escolhidos pela pessoa, que valem com qualquer programa na frente.

use bandolargo_hotkeys::{Combo, Listener};
use bandolargo_i18n::Texts;
use bandolargo_storage::Shortcuts;
use iced::futures::{Stream, StreamExt, channel::mpsc};

use crate::app::Message;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Action {
    Talk,
    ToggleMic,
    ToggleDeafen,
}

impl Action {
    pub const ALL: [Self; 3] = [Self::Talk, Self::ToggleMic, Self::ToggleDeafen];

    fn slot(self, shortcuts: &mut Shortcuts) -> &mut Option<String> {
        match self {
            Self::Talk => &mut shortcuts.talk,
            Self::ToggleMic => &mut shortcuts.toggle_mic,
            Self::ToggleDeafen => &mut shortcuts.toggle_deafen,
        }
    }

    pub fn combo(self, shortcuts: &Shortcuts) -> Option<Combo> {
        let text = match self {
            Self::Talk => &shortcuts.talk,
            Self::ToggleMic => &shortcuts.toggle_mic,
            Self::ToggleDeafen => &shortcuts.toggle_deafen,
        };
        text.as_ref()?.parse().ok()
    }
}

/// Guarda o atalho. Se outra ação o usava, ela fica sem nenhum, e é devolvida.
pub fn assign(shortcuts: &mut Shortcuts, action: Action, combo: Option<Combo>) -> Option<Action> {
    let mut others = Action::ALL.into_iter().filter(|other| *other != action);
    let taken = others.find(|other| combo.is_some() && other.combo(shortcuts) == combo);
    if let Some(taken) = taken {
        *taken.slot(shortcuts) = None;
    }
    *action.slot(shortcuts) = combo.map(|combo| combo.to_string());
    taken
}

pub fn name(combo: &Combo, t: &Texts) -> String {
    combo.name(|button| (t.keys.mouse)(&button.to_string()))
}

/// Os que valem agora. A tecla de falar só existe no modo de apertar para falar.
pub fn active(shortcuts: &Shortcuts) -> Vec<(Action, Combo)> {
    let is_used = |action: &Action| *action != Action::Talk || shortcuts.push_to_talk;
    let all = Action::ALL.into_iter().filter(is_used);
    all.filter_map(|action| Some((action, action.combo(shortcuts)?))).collect()
}

/// Avisa a cada tecla apertada ou solta. Descartar para de consultar.
#[allow(clippy::ptr_arg)] // O Iced passa exatamente o que recebeu.
pub fn listen(active: &Vec<(Action, Combo)>) -> impl Stream<Item = Message> + use<> {
    let (sender, received) = mpsc::unbounded();
    let (actions, combos): (Vec<_>, Vec<_>) = active.iter().copied().unzip();
    let listener = Listener::start(combos, move |index, on| {
        let _ = sender.unbounded_send(Message::Shortcut(actions[index], on));
    });
    received.map(move |message| {
        // Vive enquanto alguém escuta.
        let _ = &listener;
        message
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_belongs_to_one_action() {
        let mut shortcuts = Shortcuts::default();
        let combo: Combo = "ctrl+4D".parse().unwrap();
        assert_eq!(assign(&mut shortcuts, Action::ToggleMic, Some(combo)), None);
        assert_eq!(assign(&mut shortcuts, Action::ToggleMic, Some(combo)), None);
        let taken = assign(&mut shortcuts, Action::Talk, Some(combo));
        assert_eq!((taken, Action::ToggleMic.combo(&shortcuts)), (Some(Action::ToggleMic), None));
        // Sem o modo ligado, a tecla de falar não é consultada.
        assert!(active(&shortcuts).is_empty());
        shortcuts.push_to_talk = true;
        assert_eq!(active(&shortcuts), [(Action::Talk, combo)]);
        assert_eq!(assign(&mut shortcuts, Action::Talk, None), None);
        assert!(active(&shortcuts).is_empty());
    }
}
