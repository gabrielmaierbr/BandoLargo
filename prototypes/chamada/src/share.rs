//! Compartilha o monitor principal: captura, codifica e entrega à conexão.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Sender, channel};
use std::thread::{self, JoinHandle};

use prototipo_video::encoder::{Encoder, Message, Settings, Tuning};
use prototipo_video::gpu::{create_device, dedicated_beside_integrated};
use prototipo_video::screen::{self, Screen};
use prototipo_video::{Codec, Result};
use windows::Win32::Graphics::Direct3D11::ID3D11Device;

use crate::clock;
use crate::session::Command;
use crate::state::State;

const FPS: u32 = 60;
const START_MBPS: u32 = 6;

/// Encerra o compartilhamento ao ser descartado.
pub struct Share {
    messages: Sender<Message>,
    thread: Option<JoinHandle<()>>,
}

impl Share {
    /// Falhou ou terminou por conta própria.
    pub fn is_over(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }

    /// Encerra e espera a placa ficar livre.
    pub fn finish(mut self) {
        let _ = self.messages.send(Message::End);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        let _ = self.messages.send(Message::End);
    }
}

/// Começa a compartilhar no primeiro formato de `codecs` que a placa codificar.
///
/// `other_card` força o caminho entre duas placas, para testar em um PC com uma só.
pub fn start(
    codecs: Vec<Codec>,
    commands: Sender<Command>,
    state: Arc<State>,
    other_card: bool,
) -> Share {
    let (messages, received) = channel();
    let ending = messages.clone();
    let thread = thread::spawn(move || {
        let result = run(&codecs, messages, &received, &commands, &state, other_card);
        // Ao desligar, a conexão fecha antes do compartilhamento. Isso não é falha.
        if let Err(error) = result
            && !state.ended.load(Ordering::Relaxed)
        {
            state.update(|details| details.screen_error = Some(error.to_string()));
        }
        let _ = commands.send(Command::Sharing(None));
        state.update(|details| details.encoder = None);
    });
    Share { messages: ending, thread: Some(thread) }
}

fn run(
    codecs: &[Codec],
    messages: Sender<Message>,
    received: &std::sync::mpsc::Receiver<Message>,
    commands: &Sender<Command>,
    state: &Arc<State>,
    other_card: bool,
) -> Result<()> {
    let (screen, encoder, codec) = open(codecs, &messages, other_card)?;
    state.set_monitor_hertz(screen.hertz);
    state.update(|details| {
        details.encoder = Some(encoder.name().to_owned());
        let refused = encoder.refused().join(", ");
        details.used = Some(if refused.is_empty() {
            encoder.name().to_owned()
        } else {
            format!("{}, recusou: {refused}", encoder.name())
        });
        details.screen_error = None;
    });
    commands.send(Command::Sharing(Some(messages.clone())))?;
    let result = encoder.run(received, messages, &screen.returns, &mut |output| {
        state.sent_frame(output.arrived.elapsed(), output.waited, output.held);
        Ok(commands.send(Command::Video(clock::at(output.arrived), codec, output.data))?)
    });
    state.frames_skipped.fetch_add(screen.skipped(), Ordering::Relaxed);
    screen.stop()?;
    result
}

/// Usa sempre a placa dedicada, se houver. A da tela só entra se a dedicada não codificar.
fn open(
    codecs: &[Codec],
    messages: &Sender<Message>,
    other_card: bool,
) -> Result<(Screen, Encoder, Codec)> {
    let dedicated = if other_card { Some(None) } else { dedicated_beside_integrated().map(Some) };
    if let Some(adapter) = dedicated
        && let Ok(target) = create_device(adapter)
        && let Ok((encoder, codec)) = choose(&target.0, codecs, screen::size()?)
    {
        let screen = Screen::start(FPS, false, messages.clone(), Some(target))?;
        return Ok((screen, encoder, codec));
    }
    let screen = Screen::start(FPS, false, messages.clone(), None)?;
    match choose(&screen.device, codecs, screen.size) {
        Ok((encoder, codec)) => Ok((screen, encoder, codec)),
        Err(error) => {
            screen.stop()?;
            Err(error)
        }
    }
}

/// Primeiro formato que esta placa codifica.
fn choose(device: &ID3D11Device, codecs: &[Codec], size: (u32, u32)) -> Result<(Encoder, Codec)> {
    let mut failure = "nenhum formato de vídeo em comum".into();
    for &codec in codecs {
        let settings =
            Settings { codec, size, fps: FPS, mbps: START_MBPS, tuning: Tuning::default() };
        match Encoder::new(device, settings) {
            Ok(encoder) => return Ok((encoder, codec)),
            Err(error) => failure = error,
        }
    }
    Err(failure)
}
