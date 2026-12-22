//! Compartilha o monitor principal: captura, codifica e entrega à conexão.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Sender, channel};
use std::thread::{self, JoinHandle};

use prototipo_video::encoder::{Encoder, Message, Settings, Tuning};
use prototipo_video::screen::Screen;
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
    thread: JoinHandle<()>,
}

impl Share {
    /// Falhou ou terminou por conta própria.
    pub fn is_over(&self) -> bool {
        self.thread.is_finished()
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        let _ = self.messages.send(Message::End);
    }
}

/// Começa a compartilhar no primeiro formato de `codecs` que a placa codificar.
pub fn start(codecs: Vec<Codec>, commands: Sender<Command>, state: Arc<State>) -> Share {
    let (messages, received) = channel();
    let ending = messages.clone();
    let thread = thread::spawn(move || {
        let result = run(&codecs, messages, &received, &commands, &state);
        // Ao desligar, a conexão fecha antes do compartilhamento. Isso não é falha.
        if let Err(error) = result
            && !state.ended.load(Ordering::Relaxed)
        {
            state.update(|details| details.screen_error = Some(error.to_string()));
        }
        let _ = commands.send(Command::Sharing(None));
        state.update(|details| details.encoder = None);
    });
    Share { messages: ending, thread }
}

fn run(
    codecs: &[Codec],
    messages: Sender<Message>,
    received: &std::sync::mpsc::Receiver<Message>,
    commands: &Sender<Command>,
    state: &Arc<State>,
) -> Result<()> {
    let screen = Screen::start(FPS, false, messages.clone())?;
    state.set_monitor_hertz(screen.hertz);
    let result = open(&screen.device, codecs, screen.size).and_then(|(encoder, codec)| {
        state.update(|details| {
            details.encoder = Some(encoder.name().to_owned());
            details.screen_error = None;
        });
        commands.send(Command::Sharing(Some(messages.clone())))?;
        encoder.run(received, messages, &screen.returns, &mut |output| {
            state.sent_frame(output.arrived.elapsed(), output.waited);
            Ok(commands.send(Command::Video(clock::at(output.arrived), codec, output.data))?)
        })
    });
    state.frames_skipped.fetch_add(screen.skipped(), Ordering::Relaxed);
    screen.stop()?;
    result
}

fn open(device: &ID3D11Device, codecs: &[Codec], size: (u32, u32)) -> Result<(Encoder, Codec)> {
    let mut failure = "nenhum formato de vídeo em comum".into();
    for &codec in codecs {
        match Encoder::new(
            device,
            Settings { codec, size, fps: FPS, mbps: START_MBPS, tuning: Tuning::default() },
        ) {
            Ok(encoder) => return Ok((encoder, codec)),
            Err(error) => failure = error,
        }
    }
    Err(failure)
}
