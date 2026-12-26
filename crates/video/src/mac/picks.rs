//! Telas e janelas que dá para mostrar. No Mac, como no Windows, quem mostra a lista é o programa.

use std::sync::{Mutex, PoisonError};

use nekoyobu_mac::{Shown, Target, shown};

use super::cast::Origin;
use crate::{Result, Source, SourceId};

/// A última lista. Perguntar de novo demora.
static KNOWN: Mutex<Vec<Source>> = Mutex::new(Vec::new());

fn id_of(target: Target) -> SourceId {
    let number = |id: u32| isize::try_from(id).unwrap_or(0);
    match target {
        Target::Display(id) => SourceId::Monitor(number(id)),
        Target::Window(id) => SourceId::Window(number(id)),
    }
}

pub fn list() -> Vec<Source> {
    let source = |it: Shown| Source {
        id: id_of(it.target),
        name: it.name,
        size: it.size,
        hertz: it.hertz,
        process: it.process,
        is_primary: it.is_primary,
    };
    let all: Vec<_> = shown().into_iter().map(source).collect();
    KNOWN.lock().unwrap_or_else(PoisonError::into_inner).clone_from(&all);
    all
}

/// Quem escolhe na própria lista não precisa disto.
///
/// # Errors
/// Nunca.
pub const fn pick(_: bool) -> Result<Option<SourceId>> {
    Ok(None)
}

pub fn origin(id: SourceId) -> Option<Origin> {
    Some(match id {
        SourceId::Monitor(id) => Target::Display(u32::try_from(id).ok()?),
        SourceId::Window(id) => Target::Window(u32::try_from(id).ok()?),
    })
}

/// O tamanho visto por último.
pub fn measure(id: SourceId) -> Option<(u32, u32)> {
    let known = |all: &[Source]| all.iter().find(|it| it.id == id).map(|it| it.size);
    let size = known(&KNOWN.lock().unwrap_or_else(PoisonError::into_inner));
    size.or_else(|| known(&list())).filter(|size| *size != (0, 0))
}

pub(super) fn set_size(id: SourceId, size: (u32, u32)) {
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(source) = known.iter_mut().find(|it| it.id == id) {
        source.size = size;
    }
}
