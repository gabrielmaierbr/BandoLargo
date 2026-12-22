//! Atalhos que funcionam com qualquer programa na frente, inclusive um jogo.
//!
//! Só pergunta ao sistema se as teclas escolhidas estão apertadas, muitas vezes por segundo. Não
//! escuta o teclado: o que a pessoa digita nunca passa por aqui, e a tecla continua valendo no
//! programa da frente.

mod combo;
#[cfg(windows)]
mod keys;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

pub use combo::Combo;

/// Intervalo entre as consultas. Um toque rápido dura umas cinco vezes isto.
const POLL: Duration = Duration::from_millis(8);
/// Desistência de quem começou a escolher um atalho.
const RECORDING_LIMIT: Duration = Duration::from_secs(10);

#[cfg(not(windows))]
mod keys {
    //! Provisório até a etapa do Linux.
    pub fn is_down(_: u16) -> bool {
        false
    }

    pub fn name(_: u16) -> Option<String> {
        None
    }
}

/// Acompanha os atalhos. Descartar encerra.
pub struct Listener(Arc<AtomicBool>);

impl Listener {
    /// `on_change` recebe a posição do atalho em `combos` e se foi apertado ou solto. Roda em uma
    /// thread própria.
    pub fn start(combos: Vec<Combo>, on_change: impl FnMut(usize, bool) + Send + 'static) -> Self {
        let closed = Arc::new(AtomicBool::new(false));
        let mine = closed.clone();
        if !combos.is_empty() {
            thread::spawn(move || {
                let mut watch = Watch::new(combos, keys::is_down);
                let mut on_change = on_change;
                while !mine.load(Ordering::Relaxed) {
                    watch.poll(keys::is_down, &mut on_change);
                    thread::sleep(POLL);
                }
            });
        }
        Self(closed)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

struct Watch {
    combos: Vec<Combo>,
    down: Vec<bool>,
    /// A tecla principal já estava apertada: espera soltar antes de valer.
    stale: Vec<bool>,
}

impl Watch {
    fn new(combos: Vec<Combo>, is_down: impl Fn(u16) -> bool) -> Self {
        let stale = combos.iter().map(|combo| is_down(combo.key)).collect();
        Self { down: vec![false; combos.len()], stale, combos }
    }

    fn poll(&mut self, is_down: impl Fn(u16) -> bool, on_change: &mut impl FnMut(usize, bool)) {
        // Segurar Shift para correr não pode impedir de falar: teclas a mais não atrapalham.
        let held: Vec<_> = self.combos.iter().map(|combo| combo.is_held(&is_down)).collect();
        for (index, combo) in self.combos.iter().enumerate() {
            // Com Ctrl+M e M, Ctrl+M vale só para o primeiro.
            let is_covered = self.combos.iter().zip(&held).any(|(other, held)| {
                *held && other.key == combo.key && other.modifiers() > combo.modifiers()
            });
            self.stale[index] &= is_down(combo.key);
            // Já apertado, só solta com a tecla principal ou com a dela que faltar.
            let now = held[index] && !self.stale[index] && (self.down[index] || !is_covered);
            if now != self.down[index] {
                self.down[index] = now;
                on_change(index, now);
            }
            // Apertar Ctrl depois de M não é apertar Ctrl+M.
            if !now && is_down(combo.key) {
                self.stale[index] = true;
            }
        }
    }
}

/// Espera a pessoa apertar um atalho. `None` se ela desistir, com Esc, demora ou `cancelled`.
///
/// Só aqui todas as teclas são consultadas, e só enquanto a tela de escolha está aberta.
pub fn record(cancelled: &AtomicBool) -> Option<Combo> {
    let limit = Instant::now() + RECORDING_LIMIT;
    let mut recorder = Recorder::new(keys::is_down);
    while Instant::now() < limit && !cancelled.load(Ordering::Relaxed) {
        if let Some(done) = recorder.poll(keys::is_down) {
            // Só responde depois de soltar. Antes disso, quem chamou acharia que a mesma tecla
            // foi apertada de novo, agora para outra coisa.
            let is_held = |done: &Option<Combo>| {
                done.map_or_else(|| keys::is_down(combo::ESCAPE), |it| keys::is_down(it.key))
            };
            while is_held(&done) && Instant::now() < limit {
                thread::sleep(POLL);
            }
            return done;
        }
        thread::sleep(POLL);
    }
    None
}

struct Recorder {
    /// O que já estava apertado, como o clique que abriu a escolha.
    before: Vec<u16>,
    /// Um modificador sozinho só vale ao ser solto.
    alone: Option<u16>,
}

impl Recorder {
    fn new(is_down: impl Fn(u16) -> bool) -> Self {
        Self { before: combo::choosable().filter(|key| is_down(*key)).collect(), alone: None }
    }

    /// `Some(None)` quando a pessoa desistiu.
    #[allow(clippy::option_option)]
    fn poll(&mut self, is_down: impl Fn(u16) -> bool) -> Option<Option<Combo>> {
        self.before.retain(|key| is_down(*key));
        if is_down(combo::ESCAPE) {
            return Some(None);
        }
        let mut pressed =
            combo::choosable().filter(|key| is_down(*key) && !self.before.contains(key));
        if let Some(key) = pressed.find(|key| !combo::is_modifier(*key)) {
            return Some(Some(Combo::pressed_with(key, &is_down)));
        }
        if let Some(key) = combo::choosable()
            .find(|key| combo::is_modifier(*key) && is_down(*key) && !self.before.contains(key))
        {
            self.alone.get_or_insert(key);
            return None;
        }
        self.alone.map(|key| Some(Combo::alone(key)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const M: u16 = 0x4D;
    const V: u16 = 0x56;
    const CTRL: u16 = 0xA2;
    const SHIFT: u16 = 0xA0;

    fn combo(text: &str) -> Combo {
        text.parse().unwrap()
    }

    /// O que acontece ao passar por estas teclas apertadas, uma leva por vez.
    fn play(combos: &[&str], steps: &[&[u16]]) -> Vec<(usize, bool)> {
        let combos = combos.iter().map(|text| combo(text)).collect();
        let mut watch = Watch::new(combos, |_| false);
        let mut seen = Vec::new();
        for step in steps {
            watch.poll(|key| step.contains(&key), &mut |index, on| seen.push((index, on)));
        }
        seen
    }

    #[test]
    fn talking_starts_and_stops_with_the_key_even_while_running() {
        assert_eq!(play(&["56"], &[&[V], &[V], &[]]), [(0, true), (0, false)]);
        // Correndo com Shift, e soltando o Shift no meio.
        assert_eq!(play(&["56"], &[&[SHIFT], &[SHIFT, V], &[V], &[]]), [(0, true), (0, false)]);
        assert_eq!(play(&["56"], &[&[M], &[]]), []);
    }

    #[test]
    fn the_most_specific_shortcut_wins() {
        let both = ["4D", "ctrl+4D"];
        assert_eq!(play(&both, &[&[CTRL], &[CTRL, M], &[CTRL], &[]]), [(1, true), (1, false)]);
        assert_eq!(play(&both, &[&[M], &[]]), [(0, true), (0, false)]);
        // Soltar o Ctrl antes não dispara o outro.
        assert_eq!(play(&both, &[&[CTRL, M], &[M], &[]]), [(1, true), (1, false)]);
        // Ctrl depois da letra não é Ctrl+M.
        assert_eq!(play(&["ctrl+4D"], &[&[M], &[M, CTRL], &[]]), []);
    }

    #[test]
    fn key_already_down_waits_for_release() {
        let mut watch = Watch::new(vec![combo("56")], |key| key == V);
        let mut seen = 0;
        watch.poll(|key| key == V, &mut |_, _| seen += 1);
        assert_eq!(seen, 0);
        let mut watch_after =
            |down: bool| watch.poll(|key| down && key == V, &mut |_, _| seen += 1);
        watch_after(false);
        watch_after(true);
        assert_eq!(seen, 1);
    }

    #[test]
    fn recording_takes_combinations_single_keys_and_lone_modifiers() {
        let record = |steps: &[&[u16]]| {
            let mut recorder = Recorder::new(|key| key == 0x01);
            steps.iter().find_map(|step| recorder.poll(|key| step.contains(&key)))
        };
        assert_eq!(record(&[&[0x01], &[], &[V]]), Some(Some(combo("56"))));
        assert_eq!(
            record(&[&[CTRL], &[CTRL, SHIFT], &[CTRL, SHIFT, M]]),
            Some(Some(combo("ctrl+shift+4D")))
        );
        assert_eq!(record(&[&[CTRL], &[]]), Some(Some(combo("A2"))));
        assert_eq!(record(&[&[0x1B]]), Some(None));
        assert_eq!(record(&[&[0x05]]), Some(Some(combo("05"))));
        assert_eq!(record(&[&[], &[]]), None);
    }
}
