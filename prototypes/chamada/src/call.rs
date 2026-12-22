//! Junta conexão, voz e tela. A janela só conversa com este módulo.

use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use prototipo_captura::frame::Shared;
use prototipo_video::Codec;
use prototipo_video::decoder;
use prototipo_video::gpu::{adapters, create_device};
use prototipo_voz::player::Event;

use crate::Result;
use crate::invite::Invite;
use crate::session::{self, Command, Pending};
use crate::share::{self, Share};
use crate::signaling::{self, Host};
use crate::state::State;
use crate::voice::{self, Voice};
use crate::watch;

#[derive(Debug, Clone, Copy)]
pub struct Config {
    /// De 0 a 1.
    pub volume: f32,
    pub only_h264: bool,
    pub other_card: bool,
}

pub struct Call {
    pub state: Arc<State>,
    pub screen: Arc<Shared>,
    voice: Voice,
    commands: Sender<Command>,
    share: Option<Share>,
    other_card: bool,
}

/// Tentativa em andamento. Descartar cancela.
pub struct Attempt {
    result: Receiver<Result<Option<Call>>>,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Attempt {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl Attempt {
    fn start(connect: impl FnOnce(&AtomicBool) -> Result<Option<Call>> + Send + 'static) -> Self {
        let (sender, result) = channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = cancelled.clone();
        thread::spawn(move || {
            let _ = sender.send(connect(&flag));
        });
        Self { result, cancelled }
    }

    pub fn host(host: Host, config: Config) -> Self {
        Self::start(move |cancelled| {
            let codecs = playable(config);
            let pending =
                host.wait(cancelled, |ip: IpAddr, offer| Pending::answer(ip, &codecs, offer))?;
            pending.map(|pending| Call::start(pending, config)).transpose()
        })
    }

    pub fn join(invite: Invite, config: Config) -> Self {
        Self::start(move |_| {
            let codecs = playable(config);
            let (answer, mut pending) = signaling::join(&invite, |ip| Pending::offer(ip, &codecs))?;
            pending.accept(&answer)?;
            Call::start(pending, config).map(Some)
        })
    }

    pub fn poll(&self) -> Option<Result<Option<Call>>> {
        self.result.try_recv().ok()
    }
}

/// Formatos que este computador consegue mostrar.
fn playable(config: Config) -> Vec<Codec> {
    // Laptops podem ter duas placas, e ainda não se sabe qual desenha a janela.
    // Só vale o formato que todas decodificam.
    let devices: Vec<_> = adapters()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|adapter| create_device(Some(adapter)).ok())
        .collect();
    let mut codecs = vec![Codec::Av1, Codec::H264];
    codecs.retain(|codec| {
        !devices.is_empty() && devices.iter().all(|(device, _)| decoder::supports(device, *codec))
    });
    if config.only_h264 {
        codecs.retain(|codec| *codec == Codec::H264);
    }
    codecs
}

impl Call {
    fn start(pending: Pending, config: Config) -> Result<Self> {
        let state = Arc::new(State::default());
        let screen = Arc::new(Shared::default());
        let (commands, received) = session::commands();
        let (voice, speaker) = voice::open(config.volume, commands.clone(), state.clone())?;
        let packets = watch::start(screen.clone(), commands.clone(), state.clone());
        pending.start((commands.clone(), received), speaker, packets, state.clone())?;
        Ok(Self { state, screen, voice, commands, share: None, other_card: config.other_card })
    }

    /// Devolve se o microfone ficou mudo.
    pub fn toggle_mute(&self) -> bool {
        !self.state.muted.fetch_xor(true, Ordering::Relaxed)
    }

    /// Devolve se a tela passou a ser compartilhada.
    pub fn toggle_share(&mut self) -> bool {
        // Um compartilhamento que falhou não conta como ligado.
        if self.share.take().is_some_and(|share| !share.is_over()) {
            return false;
        }
        let codecs = self.state.details().codecs;
        self.share =
            Some(share::start(codecs, self.commands.clone(), self.state.clone(), self.other_card));
        true
    }

    /// Falso também quando o compartilhamento acabou por falha.
    pub fn is_sharing(&self) -> bool {
        self.share.is_some() && self.state.details().encoder.is_some()
    }

    /// Atrasos da voz desde a última leitura, em nanossegundos.
    pub fn voice_delays(&mut self) -> Vec<u64> {
        std::iter::from_fn(|| self.voice.events.pop().ok())
            .filter_map(|event| match event {
                Event::Latency(nanos) => Some(nanos),
                Event::Underrun | Event::Dropped => None,
            })
            .collect()
    }

    /// Conectado e com os formatos de vídeo combinados.
    pub fn is_ready(&self) -> bool {
        self.state.connected.load(Ordering::Relaxed) && !self.state.details().codecs.is_empty()
    }

    pub fn has_ended(&self) -> bool {
        self.state.ended.load(Ordering::Relaxed) || self.voice.health.has_failed()
    }
}

impl Drop for Call {
    fn drop(&mut self) {
        self.share = None;
        let _ = self.commands.send(Command::Stop);
    }
}
