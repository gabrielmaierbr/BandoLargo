//! O que a pessoa escolheu mostrar.
//!
//! No Linux quem mostra a lista de telas e janelas é o próprio sistema, pelo portal. O programa
//! só recebe o que foi escolhido.

use std::os::fd::OwnedFd;
use std::sync::{Mutex, MutexGuard, PoisonError};

use ashpd::desktop::screencast::{
    CursorMode, Screencast, SelectSourcesOptions, SourceType, StartCastOptions,
};
use ashpd::desktop::{PersistMode, Session};

use super::cast::Origin;
use crate::{Result, Source, SourceId};

/// Escolhas guardadas. A mais antiga dá lugar à nova.
const MOST: usize = 4;

struct Pick {
    source: Source,
    node: u32,
    /// Só falta nos testes, que mostram algo sem passar pelo portal.
    session: Option<Session<Screencast>>,
}

static PICKS: Mutex<Vec<Pick>> = Mutex::new(Vec::new());

fn picks() -> MutexGuard<'static, Vec<Pick>> {
    PICKS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// O que já foi escolhido, da mais nova à mais antiga.
pub fn list() -> Vec<Source> {
    picks().iter().rev().map(|pick| pick.source.clone()).collect()
}

/// Abre a janela do sistema para escolher uma tela, ou uma janela. `None` se a pessoa desistir.
///
/// Demora o quanto ela demorar: chame fora da thread da janela.
///
/// # Errors
/// Quando o sistema não oferece essa escolha.
pub fn pick(windows: bool) -> Result<Option<SourceId>> {
    let asked = zbus::block_on(ask(windows));
    match asked {
        Ok((node, size, session)) => Ok(Some(keep(windows, node, size, Some(session)))),
        Err(ashpd::Error::Response(_)) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

async fn ask(windows: bool) -> ashpd::Result<(u32, (u32, u32), Session<Screencast>)> {
    let portal = Screencast::new().await?;
    let session = portal.create_session(Default::default()).await?;
    let kind = if windows { SourceType::WINDOW } else { SourceType::MONITOR };
    let cursors = portal.available_cursor_modes().await.unwrap_or(CursorMode::HIDDEN);
    let cursor = if cursors.contains(CursorMode::EMBEDDED) {
        CursorMode::EMBEDDED
    } else {
        CursorMode::HIDDEN
    };
    let options = SelectSourcesOptions::default()
        .set_cursor_mode(cursor)
        .set_sources(kind)
        .set_multiple(false)
        .set_persist_mode(PersistMode::DoNot);
    portal.select_sources(&session, options).await?.response()?;
    let started = portal.start(&session, None, StartCastOptions::default()).await?.response()?;
    let stream = started.streams().first().ok_or(ashpd::Error::NoResponse)?;
    let size = stream.size().unwrap_or((0, 0));
    let size = (size.0.max(0).unsigned_abs(), size.1.max(0).unsigned_abs());
    Ok((stream.pipe_wire_node_id(), size, session))
}

/// Guarda uma escolha e devolve o identificador dela.
pub(super) fn keep(
    windows: bool,
    node: u32,
    size: (u32, u32),
    session: Option<Session<Screencast>>,
) -> SourceId {
    static NEXT: Mutex<isize> = Mutex::new(0);
    let number = {
        let mut next = NEXT.lock().unwrap_or_else(PoisonError::into_inner);
        *next += 1;
        *next
    };
    let id = if windows { SourceId::Window(number) } else { SourceId::Monitor(number) };
    let source =
        Source { id, name: String::new(), size, hertz: 0, process: None, is_primary: false };
    let mut picks = picks();
    picks.push(Pick { source, node, session });
    if picks.len() > MOST {
        let old = picks.remove(0);
        drop(picks);
        if let Some(session) = old.session {
            // O sistema para de avisar que aquilo está sendo mostrado.
            let _ = zbus::block_on(session.close());
        }
    }
    id
}

/// Por onde receber a imagem do que foi escolhido. Cada captura usa uma ligação nova.
pub fn origin(id: SourceId) -> Option<Origin> {
    let mut picks = picks();
    let pick = picks.iter_mut().find(|pick| pick.source.id == id)?;
    let remote = match &pick.session {
        Some(session) => Some(zbus::block_on(remote(session)).ok()?),
        None => None,
    };
    Some(Origin { remote, node: pick.node })
}

async fn remote(session: &Session<Screencast>) -> ashpd::Result<OwnedFd> {
    Screencast::new().await?.open_pipe_wire_remote(session, Default::default()).await
}

/// O tamanho visto na última imagem.
pub fn measure(id: SourceId) -> Option<(u32, u32)> {
    let size = picks().iter().find(|pick| pick.source.id == id)?.source.size;
    (size != (0, 0)).then_some(size)
}

pub(super) fn set_size(id: SourceId, size: (u32, u32)) {
    // Uma tela pode ser anunciada em outra escala. Vale o que chega.
    if let Some(pick) = picks().iter_mut().find(|pick| pick.source.id == id) {
        pick.source.size = size;
    }
}
