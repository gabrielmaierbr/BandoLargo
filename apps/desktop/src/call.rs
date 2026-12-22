//! Liga a sala ao microfone e ao fone.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bandolargo_audio::{Engine, Level, Speaker, Speakers, Volume};
use bandolargo_network::{
    Event, Invite, Key, Network, PeerId, Picture, Room, Sink, Sinks, Snapshot,
};
use bandolargo_session::{Change, MuteState};
use bandolargo_video::{Screen, playable};

use crate::sharing::{Choice, Sharing, Trouble};
use crate::watching::Screens;

/// Quanto cada pessoa fala, e o volume escolhido para ela.
type Voices = Arc<Mutex<HashMap<PeerId, (Level, Volume)>>>;

/// Chamada em andamento. Descartar sai da sala e fecha o microfone.
pub struct Call {
    room: Room,
    engine: Engine,
    mute: MuteState,
    voices: Voices,
    screens: Screens,
    sharing: Option<Sharing>,
    pub snapshot: Snapshot,
}

/// O que chega de uma pessoa. Sem alto-falante quando o som não pôde ser aberto.
struct Incoming {
    id: PeerId,
    speakers: Speakers,
    voice: Option<Speaker>,
    /// Aberto só quando a tela dela traz som.
    sound: Option<Speaker>,
    screens: Screens,
}

impl Sink for Incoming {
    fn voice(&mut self, sequence: u64, packet: &[u8], captured_at: u64) -> u32 {
        self.voice.as_mut().map_or(0, |voice| voice.play(sequence, packet, captured_at))
    }

    fn sound(&mut self, sequence: u64, packet: &[u8], captured_at: u64) {
        if self.sound.is_none() {
            self.sound = self.speakers.add_screen(self.screens.volume(self.id)).ok();
        }
        if let Some(sound) = &mut self.sound {
            sound.play(sequence, packet, captured_at);
        }
    }

    fn picture(&mut self, picture: Picture) {
        self.screens.show(self.id, picture);
    }
}

fn lock(voices: &Voices) -> MutexGuard<'_, HashMap<PeerId, (Level, Volume)>> {
    voices.lock().unwrap_or_else(PoisonError::into_inner)
}

fn sinks(speakers: Speakers, voices: Voices, screens: Screens) -> Sinks {
    Box::new(move |id| {
        let level = Level::default();
        let volume = {
            // Quem volta depois de uma queda continua no volume em que estava.
            let mut voices = lock(&voices);
            let voice = voices.entry(id).or_default();
            voice.0 = level.clone();
            voice.1.clone()
        };
        Box::new(Incoming {
            id,
            voice: speakers.add(level, volume).ok(),
            speakers: speakers.clone(),
            sound: None,
            screens: screens.clone(),
        })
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
        let (voices, screens) = (Voices::default(), Screens::default());
        let sinks = sinks(engine.speakers(), voices.clone(), screens.clone());
        let room =
            Room::host(name, room, (muted, false), network, sinks).map_err(|e| e.to_string())?;
        Ok(Self::new(room, engine, muted, voices, screens))
    }

    pub fn join(engine: Engine, invite: Invite, name: &str, muted: bool, network: Network) -> Self {
        let (voices, screens) = (Voices::default(), Screens::default());
        let sinks = sinks(engine.speakers(), voices.clone(), screens.clone());
        let room = Room::join(invite, name, (muted, false), network, sinks);
        Self::new(room, engine, muted, voices, screens)
    }

    /// Volta a uma sala guardada, aberta ou não.
    pub fn reopen(
        engine: Engine,
        (key, room): (Key, &str),
        name: &str,
        muted: bool,
        network: Network,
    ) -> Self {
        let (voices, screens) = (Voices::default(), Screens::default());
        let sinks = sinks(engine.speakers(), voices.clone(), screens.clone());
        let room = Room::reopen(key, room, name, (muted, false), network, sinks);
        Self::new(room, engine, muted, voices, screens)
    }

    fn new(room: Room, engine: Engine, muted: bool, voices: Voices, screens: Screens) -> Self {
        let voice = room.media();
        engine.send_to(move |at, packet| voice.voice(at, packet));
        screens.connect(room.media());
        room.set_plays(playable());
        let snapshot = room.snapshot();
        let mute = MuteState::new(muted);
        let call = Self { room, engine, mute, voices, screens, sharing: None, snapshot };
        call.apply();
        call
    }

    /// Atualiza o retrato e devolve o que aconteceu desde a última vez.
    pub fn refresh(&mut self) -> Vec<Event> {
        self.snapshot = self.room.snapshot();
        let events: Vec<_> = std::iter::from_fn(|| self.room.poll()).collect();
        for event in &events {
            match event {
                // Quem começa a compartilhar aparece para todos. Dá para parar de assistir.
                Event::ShareStarted(id) => self.watch(*id, true),
                Event::ShareEnded(id) | Event::Left(id) => self.screens.set_active(*id, false),
                Event::KeyframeWanted => {
                    if let Some(sharing) = &self.sharing {
                        sharing.request_keyframe();
                    }
                }
                _ => {}
            }
        }
        events
    }

    pub fn watch(&self, person: PeerId, on: bool) {
        self.screens.set_active(person, on);
        self.room.watch(person, on);
    }

    /// `None` quando não estou assistindo a esta pessoa.
    pub fn screen(&self, person: PeerId) -> Option<Arc<Screen>> {
        self.screens.screen(person)
    }

    /// De 0 a 200.
    pub fn set_voice_volume(&self, person: PeerId, percent: u16) {
        if let Some((_, volume)) = lock(&self.voices).get(&person) {
            volume.set_percent(percent);
        }
    }

    pub fn screen_volume(&self, person: PeerId) -> Volume {
        self.screens.volume(person)
    }

    pub const fn sharing(&self) -> Option<&Sharing> {
        self.sharing.as_ref()
    }

    /// Começa a compartilhar, ou troca o que já estava compartilhando.
    pub fn share(&mut self, choice: Choice) {
        let muted = self.sharing.as_ref().is_some_and(|sharing| sharing.muted);
        let mut sharing = Sharing::new(choice);
        sharing.set_muted(muted);
        self.sharing = Some(sharing);
        self.follow_share();
    }

    pub fn stop_sharing(&mut self) {
        if self.sharing.take().is_some() {
            self.room.share(None, 0);
        }
    }

    /// Silencia ou reativa o som da minha tela. Devolve se ficou mudo.
    pub fn toggle_share_sound(&mut self) -> Option<bool> {
        let sharing = self.sharing.as_mut().filter(|sharing| sharing.has_sound())?;
        sharing.set_muted(!sharing.muted);
        Some(sharing.muted)
    }

    /// Se a transmissão acabou sozinha, já a encerra.
    pub fn follow_share(&mut self) -> Option<Trouble> {
        let trouble = self.sharing.as_mut()?.tick(&self.snapshot, &self.room)?;
        if !matches!(trouble, Trouble::Silent(_)) {
            self.stop_sharing();
        }
        Some(trouble)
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
        lock(&self.voices).get(&id).is_some_and(|(level, _)| level.is_speaking())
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
