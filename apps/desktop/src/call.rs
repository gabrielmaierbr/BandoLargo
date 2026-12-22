//! Liga a sala ao microfone e ao fone.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bandolargo_audio::{Engine, Level, Speaker, Speakers};
use bandolargo_network::{Event, Invite, Network, PeerId, Room, Sinks, Snapshot, VoiceSink};
use bandolargo_session::{Change, MuteState};

type Levels = Arc<Mutex<HashMap<PeerId, Level>>>;

/// Chamada em andamento. Descartar sai da sala e fecha o microfone.
pub struct Call {
    room: Room,
    engine: Engine,
    mute: MuteState,
    levels: Levels,
    pub snapshot: Snapshot,
}

struct Voice(Speaker);

impl VoiceSink for Voice {
    fn play(&mut self, sequence: u64, packet: &[u8], captured_at: u64) -> u32 {
        self.0.play(sequence, packet, captured_at)
    }
}

/// Pessoa cuja voz não pôde ser aberta.
struct Silence;

impl VoiceSink for Silence {
    fn play(&mut self, _: u64, _: &[u8], _: u64) -> u32 {
        0
    }
}

fn lock(levels: &Levels) -> MutexGuard<'_, HashMap<PeerId, Level>> {
    levels.lock().unwrap_or_else(PoisonError::into_inner)
}

fn sinks(speakers: Speakers, levels: Levels) -> Sinks {
    Box::new(move |id| {
        let level = Level::default();
        lock(&levels).insert(id, level.clone());
        match speakers.add(level) {
            Ok(speaker) => Box::new(Voice(speaker)),
            Err(_) => Box::new(Silence),
        }
    })
}

impl Call {
    /// # Errors
    /// Quando o sistema não libera uma porta de rede.
    pub fn host(
        engine: Engine,
        name: &str,
        room: &str,
        muted: bool,
        network: Network,
    ) -> Result<Self, String> {
        let levels = Levels::default();
        let sinks = sinks(engine.speakers(), levels.clone());
        let room =
            Room::host(name, room, (muted, false), network, sinks).map_err(|e| e.to_string())?;
        Ok(Self::new(room, engine, muted, levels))
    }

    pub fn join(engine: Engine, invite: Invite, name: &str, muted: bool, network: Network) -> Self {
        let levels = Levels::default();
        let sinks = sinks(engine.speakers(), levels.clone());
        let room = Room::join(invite, name, (muted, false), network, sinks);
        Self::new(room, engine, muted, levels)
    }

    fn new(room: Room, engine: Engine, muted: bool, levels: Levels) -> Self {
        let voice = room.voice();
        engine.send_to(move |at, packet| voice.send(at, packet));
        let snapshot = room.snapshot();
        let call = Self { room, engine, mute: MuteState::new(muted), levels, snapshot };
        call.apply();
        call
    }

    /// Atualiza o retrato e devolve o que aconteceu desde a última vez.
    pub fn refresh(&mut self) -> Vec<Event> {
        self.snapshot = self.room.snapshot();
        std::iter::from_fn(|| self.room.poll()).collect()
    }

    /// `None` quando o áudio total bloqueia o microfone.
    pub fn toggle_mic(&mut self) -> Option<Change> {
        let change = self.mute.toggle_mic();
        self.apply();
        change
    }

    pub fn toggle_deafen(&mut self) -> Change {
        let change = self.mute.toggle_deafen();
        self.apply();
        change
    }

    fn apply(&self) {
        let (sending, deafened) = (self.mute.sends_voice(), self.mute.is_deafened());
        self.engine.set_sending(sending);
        self.engine.set_hearing(!deafened);
        self.room.set_muted(!sending, deafened);
    }

    pub const fn mute(&self) -> MuteState {
        self.mute
    }

    pub const fn engine(&self) -> &Engine {
        &self.engine
    }

    pub fn is_speaking(&self, id: PeerId) -> bool {
        lock(&self.levels).get(&id).is_some_and(Level::is_speaking)
    }

    pub fn am_speaking(&self) -> bool {
        self.mute.sends_voice() && self.engine.mic_level().is_speaking()
    }

    pub const fn room(&self) -> &Room {
        &self.room
    }

    /// Sai e espera a despedida, por no máximo alguns segundos. A sala fica com os outros.
    pub fn leave(self) {
        self.room.leave();
    }

    /// Encerra para todos.
    pub fn close(self) {
        self.room.close();
    }
}
