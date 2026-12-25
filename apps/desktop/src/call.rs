//! Liga a sala ao microfone e ao fone.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use bandolargo_audio::block::{Block, MAX_SAMPLES};
use bandolargo_audio::codec::VoiceEncoder;
use bandolargo_audio::{Engine, Level, Speaker, Speakers, Volume, kept};
use bandolargo_network::{
    About, Event, Feed, Invite, Key, Network, PeerId, Picture, Room, Sink, Sinks, Snapshot,
};
use bandolargo_session::{Change, MuteState};
use bandolargo_video::{CameraTrouble, Device, Quality, Screen, playable};

use crate::camera::{MyCamera, budgets};
use crate::sharing::{Choice, Sharing, Trouble};
use crate::watching::Screens;

/// Quanto a voz continua saindo depois de soltar a tecla de falar.
const TAIL: Duration = Duration::from_millis(200);

/// Quanto cada pessoa fala, o volume escolhido para ela, e o que ela deixou do próprio áudio.
type Voice = (Level, Volume, Volume);
type Voices = Arc<Mutex<HashMap<PeerId, Voice>>>;

/// Um trecho da tela de alguém, pronto para virar um arquivo.
pub struct Moment {
    cut: moment::Cut,
    size: (u32, u32),
    /// Em dois canais e 48 kHz.
    sound: Vec<f32>,
}

impl Moment {
    /// O arquivo MP4. Leva um instante: rodar fora da tela.
    pub fn write(&self) -> Option<Vec<u8>> {
        const BITRATE: i32 = 128_000;
        let mut encoder = VoiceEncoder::stereo(BITRATE).ok()?;
        let packets = self.sound.chunks(MAX_SAMPLES).map(|piece| {
            let mut block = Block { len: MAX_SAMPLES, ..Block::empty() };
            block.samples[..piece.len()].copy_from_slice(piece);
            encoder.encode(&block).ok().map(<[u8]>::to_vec)
        });
        moment::write(&self.cut, self.size, &packets.collect::<Option<Vec<_>>>()?)
    }
}

/// Chamada em andamento. Descartar sai da sala e fecha o microfone.
/// A minha tela e a minha câmera no ar.
pub type Images = (Option<Sharing>, Option<MyCamera>);

pub struct Call {
    room: Room,
    engine: Engine,
    mute: MuteState,
    /// Se estava falando, na última vez que contei aos que desligaram o áudio total.
    told_speaking: bool,
    /// De quem a voz é descartada, como a rede já sabe.
    unheard: HashSet<PeerId>,
    /// A tecla de falar foi solta: a voz sai até aqui, para não cortar o fim da frase.
    talk_until: Option<Instant>,
    voices: Voices,
    screens: Screens,
    sharing: Option<Sharing>,
    camera: Option<MyCamera>,
    /// Câmeras que a pessoa preferiu não ver.
    hidden: HashSet<PeerId>,
    pub snapshot: Snapshot,
    pub since: Instant,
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

    fn picture(&mut self, feed: Feed, picture: Picture) {
        self.screens.show(feed, self.id, picture);
    }
}

fn lock(voices: &Voices) -> MutexGuard<'_, HashMap<PeerId, Voice>> {
    voices.lock().unwrap_or_else(PoisonError::into_inner)
}

fn sinks(speakers: Speakers, voices: Voices, screens: Screens) -> Sinks {
    Box::new(move |id| {
        let level = Level::default();
        let (volume, kept) = {
            // Quem volta depois de uma queda continua no volume em que estava.
            let mut voices = lock(&voices);
            let voice = voices.entry(id).or_default();
            voice.0 = level.clone();
            (voice.1.clone(), voice.2.clone())
        };
        Box::new(Incoming {
            id,
            voice: speakers.add(level, volume, kept).ok(),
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
        about: About,
        muted: bool,
        network: Network,
    ) -> Result<Self, String> {
        let (voices, screens) = (Voices::default(), Screens::default());
        let sinks = sinks(engine.speakers(), voices.clone(), screens.clone());
        let room =
            Room::host(name, about, (muted, false), network, sinks).map_err(|e| e.to_string())?;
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
        (key, about): (Key, About),
        name: &str,
        muted: bool,
        network: Network,
    ) -> Self {
        let (voices, screens) = (Voices::default(), Screens::default());
        let sinks = sinks(engine.speakers(), voices.clone(), screens.clone());
        let room = Room::reopen(key, about, name, (muted, false), network, sinks);
        Self::new(room, engine, muted, voices, screens)
    }

    fn new(room: Room, engine: Engine, muted: bool, voices: Voices, screens: Screens) -> Self {
        let voice = room.media();
        engine.send_to(move |at, packet| voice.voice(at, packet));
        screens.connect(room.media());
        room.set_plays(playable());
        let snapshot = room.snapshot();
        let mute = MuteState::new(muted);
        let call = Self {
            room,
            engine,
            mute,
            told_speaking: false,
            unheard: HashSet::new(),
            talk_until: None,
            voices,
            screens,
            sharing: None,
            camera: None,
            hidden: HashSet::new(),
            snapshot,
            since: Instant::now(),
        };
        call.apply();
        call
    }

    /// Atualiza o retrato e devolve o que aconteceu desde a última vez.
    pub fn refresh(&mut self) -> Vec<Event> {
        self.snapshot = self.room.snapshot();
        let am_speaking = self.am_speaking();
        if am_speaking != self.told_speaking {
            self.told_speaking = am_speaking;
            self.room.set_speaking(am_speaking);
        }
        self.engine.remember(self.screens.is_watching());
        for (feed, person) in self.screens.overdue() {
            self.room.watch_again(feed, person);
        }
        let events: Vec<_> = std::iter::from_fn(|| self.room.poll()).collect();
        for event in &events {
            match event {
                // A câmera aparece para todos. A tela espera a pessoa querer assistir: ninguém
                // gasta internet com ela sem pedir.
                Event::ShareStarted(Feed::Camera, id) if !self.hidden.contains(id) => {
                    self.watch(Feed::Camera, *id, true);
                }
                Event::ShareEnded(feed, id) => self.screens.set_active(*feed, *id, false),
                Event::Left(id) => {
                    for feed in Feed::ALL {
                        self.screens.set_active(feed, *id, false);
                    }
                    self.hidden.remove(id);
                }
                Event::KeyframeWanted(Feed::Camera) => {
                    if let Some(camera) = &mut self.camera {
                        camera.request_keyframe();
                    }
                }
                Event::KeyframeWanted(Feed::Screen) => {
                    if let Some(sharing) = &mut self.sharing {
                        sharing.request_keyframe();
                    }
                }
                _ => {}
            }
        }
        events
    }

    /// Os últimos segundos da tela desta pessoa, com o que se ouviu e se falou. Os outros ficam sabendo
    /// quando o arquivo estiver pronto.
    pub fn moment(&self, person: PeerId) -> Option<Moment> {
        let cut = self.screens.moment(person)?;
        let shown = self.screens.screen(Feed::Screen, person);
        let shown = shown.and_then(|screen| screen.latest()).map(|frame| frame.size);
        let told = self.snapshot.people.iter().find(|it| it.id == person);
        let told = || told.and_then(|it| it.stream.screen).map(|stream| stream.size);
        let sound = self.engine.remembered(cut.from, cut.length);
        let size = shown.or_else(told).or_else(|| cfg!(test).then_some((640, 360)))?;
        Some(Moment { size, cut, sound })
    }

    /// Faz de conta que esta tela chegou nos últimos segundos, sem abri-la.
    #[cfg(test)]
    pub fn pretend_watching(&mut self, person: PeerId, seconds: u64) {
        self.screens.set_active(Feed::Screen, person, true);
        self.screens.set_away(true);
        // No Linux, o relógio conta desde que o programa abriu: antes disso não houve nada.
        let length = seconds * 1_000_000_000;
        while bandolargo_clock::now() < length {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let start = bandolargo_clock::now() - length;
        for step in 0..=seconds * 10 {
            let mut data = vec![0, 0, 1, 0x67, 0x64, 0, 40, 0xac, 0, 0, 1, 0x68, 0xee, 0x3c];
            data.extend([0, 0, 1, 0x65, 9, 9, 9]);
            let picture = Picture {
                codec: bandolargo_video::Codec::H264,
                data: data.into(),
                is_keyframe: true,
                contiguous: true,
                captured_at: start + step * 100_000_000,
            };
            self.screens.show(Feed::Screen, person, picture);
        }
    }

    pub fn watch(&mut self, feed: Feed, person: PeerId, on: bool) {
        if feed == Feed::Camera {
            // Vale também se ela desligar e ligar de novo.
            if on {
                self.hidden.remove(&person)
            } else {
                self.hidden.insert(person)
            };
        }
        self.screens.set_active(feed, person, on);
        self.room.watch(feed, person, on);
    }

    /// `None` quando não estou assistindo a esta pessoa.
    pub fn screen(&self, feed: Feed, person: PeerId) -> Option<Arc<Screen>> {
        self.screens.screen(feed, person)
    }

    pub const fn camera(&self) -> Option<&MyCamera> {
        self.camera.as_ref()
    }

    /// Liga a câmera só para mim, ou troca a que estava na prévia.
    pub fn preview_camera(&mut self, id: String, quality: Quality) {
        // A anterior desliga antes: o aparelho pode ser o mesmo.
        self.camera = None;
        self.camera = Some(MyCamera::open(id, quality));
    }

    /// Chega com a câmera que já estava na prévia.
    pub fn bring_camera(&mut self, camera: MyCamera) {
        self.camera = Some(camera);
        self.start_camera();
    }

    pub fn start_camera(&mut self) {
        if let Some(camera) = &mut self.camera {
            camera.on_air = true;
        }
    }

    pub fn stop_camera(&mut self) {
        if self.camera.take().is_some_and(|camera| camera.on_air) {
            self.room.share(Feed::Camera, None, 0);
        }
    }

    /// Se a câmera falhou no ar, já a desliga. Na prévia, a tela mostra o motivo.
    pub fn follow_camera(&mut self, upload: u32, device: &Device) -> Option<CameraTrouble> {
        let camera = self.camera.as_mut()?;
        let upload = budgets(upload, self.sharing.is_some(), 0).camera;
        let trouble = camera.tick(&self.snapshot, &self.room, (upload, device))?;
        if !camera.on_air {
            return None;
        }
        self.stop_camera();
        Some(trouble)
    }

    /// De 0 a 200.
    pub fn set_voice_volume(&self, person: PeerId, percent: u16) {
        if let Some((_, volume, _)) = lock(&self.voices).get(&person) {
            volume.set_percent(percent);
        }
    }

    /// Quanto cada pessoa reduziu o próprio áudio.
    pub fn follow_reductions(&self) {
        let voices = lock(&self.voices);
        for person in &self.snapshot.people {
            if let Some((.., own)) = voices.get(&person.id) {
                own.set(kept(person.reduced));
            }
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
        match &mut self.sharing {
            Some(sharing) => sharing.change(choice),
            None => self.sharing = Some(Sharing::new(choice)),
        }
        self.follow_share();
    }

    /// Novo limite de envio, em bits por segundo.
    pub fn set_upload(&mut self, limit: u32) {
        if let Some(sharing) = &mut self.sharing {
            sharing.choice.upload = limit;
        }
    }

    /// Taxa da minha tela, em bits por segundo.
    pub fn set_bitrate(&mut self, bitrate: u32) {
        if let Some(sharing) = &mut self.sharing {
            sharing.choice.bitrate = bitrate;
        }
    }

    /// Com a janela fora da vista, as imagens dos outros não são decodificadas. O som continua.
    pub fn set_away(&self, away: bool) {
        self.screens.set_away(away);
    }

    /// Tira daqui o que estou mostrando, para continuar em outra chamada. A prévia da câmera, que
    /// ninguém vê ainda, fica.
    pub fn take_images(&mut self) -> Images {
        let camera = self.camera.take_if(|camera| camera.on_air);
        (self.sharing.take(), camera)
    }

    pub fn put_images(&mut self, (sharing, camera): Images) {
        self.sharing = sharing.map(Sharing::moved);
        self.camera = camera.map(MyCamera::moved);
        self.follow_share();
    }

    pub fn stop_sharing(&mut self) {
        if self.sharing.take().is_some() {
            self.room.share(Feed::Screen, None, 0);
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
        let trouble = {
            let camera = self.camera.as_ref().map_or(0, |camera| camera.usage(&self.snapshot));
            self.sharing.as_mut()?.tick(&self.snapshot, &self.room, camera)?
        };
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

    /// Quem cuida do servidor me calou, ou desfez. Falso se nada mudou.
    pub fn set_hushed(&mut self, on: bool) -> bool {
        let has_changed = self.mute.set_hushed(on);
        if has_changed {
            self.apply();
        }
        has_changed
    }

    /// Reduz o que ouço e o que falo. Os outros ficam sabendo.
    pub fn reduce(&mut self, cut: u8) {
        self.mute.reduce(cut);
        self.engine.reduce(self.mute.cut());
        self.room.set_reduced(self.mute.cut());
    }

    pub fn set_push_to_talk(&mut self, on: bool) {
        self.mute.set_push_to_talk(on);
        self.talk_until = None;
        self.engine.set_sending(self.mute.sends_voice());
    }

    /// A tecla de falar foi apertada ou solta.
    pub fn hold_to_talk(&mut self, on: bool) {
        if on {
            self.talk_until = None;
            self.mute.hold_to_talk(true);
            self.engine.set_sending(self.mute.sends_voice());
        } else if self.mute.push_to_talk() == Some(true) {
            self.talk_until = Some(Instant::now() + TAIL);
        }
    }

    /// Fecha o microfone depois que a tecla foi solta. Chamar várias vezes por segundo.
    pub fn follow_key(&mut self) {
        if self.talk_until.is_some_and(|until| Instant::now() >= until) {
            self.talk_until = None;
            self.mute.hold_to_talk(false);
            self.engine.set_sending(self.mute.sends_voice());
        }
    }

    fn apply(&self) {
        let deafened = self.mute.is_deafened();
        self.engine.set_sending(self.mute.sends_voice());
        self.engine.set_hearing(!deafened);
        self.room.set_muted(self.mute.is_mic_muted(), deafened);
    }

    /// Quem silenciei, bloqueei ou a administração calou: a voz nem é aberta.
    pub fn set_unheard(&mut self, who: HashSet<PeerId>) {
        if self.unheard != who {
            self.room.set_unheard(who.clone());
            self.unheard = who;
        }
    }

    pub const fn mute(&self) -> MuteState {
        self.mute
    }

    pub const fn engine(&self) -> &Engine {
        &self.engine
    }

    pub fn is_speaking(&self, id: PeerId) -> bool {
        // Sem receber som nenhum, só sei o que cada um conta.
        if self.mute.is_deafened() {
            return self.snapshot.people.iter().any(|person| person.id == id && person.speaking);
        }
        lock(&self.voices).get(&id).is_some_and(|(level, ..)| level.is_speaking())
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
