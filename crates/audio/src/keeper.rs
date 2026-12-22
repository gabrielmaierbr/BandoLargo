//! Mantém um aparelho aberto: troca quando pedem e reabre quando ele some e volta.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use crate::Result;
use crate::platform::{Flow, Stream, default_device};

/// Intervalo entre as conferências.
const CHECK: Duration = Duration::from_secs(1);

/// Fecha o aparelho ao ser descartado.
pub struct Keeper {
    choose: Sender<Option<String>>,
    working: Arc<AtomicBool>,
}

impl Keeper {
    /// `open` abre o aparelho escolhido. `None` é o padrão do sistema.
    pub fn start(
        flow: Flow,
        device: Option<String>,
        open: impl Fn(Option<&str>) -> Result<Stream> + Send + 'static,
    ) -> Self {
        let (choose, choices) = channel();
        let working = Arc::new(AtomicBool::new(true));
        let status = working.clone();
        thread::spawn(move || {
            let mut choice: Option<String> = device;
            let mut stream: Option<Stream> = None;
            loop {
                if stream.as_ref().is_none_or(|stream| {
                    stream.has_failed() || !is_right(stream, flow, choice.as_deref())
                }) {
                    // O antigo fecha antes: alguns aparelhos não abrem duas vezes.
                    drop(stream.take());
                    let chosen = choice.as_deref();
                    // O escolhido sumiu: o padrão do sistema é melhor que o silêncio.
                    let opened = open(chosen)
                        .or_else(|error| if chosen.is_some() { open(None) } else { Err(error) });
                    status.store(opened.is_ok(), Ordering::Relaxed);
                    stream = opened.ok();
                }
                match choices.recv_timeout(CHECK) {
                    Ok(new) => choice = new,
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        });
        Self { choose, working }
    }

    pub fn choose(&self, device: Option<String>) {
        let _ = self.choose.send(device);
    }

    pub fn is_working(&self) -> bool {
        self.working.load(Ordering::Relaxed)
    }
}

/// O aparelho aberto ainda é o que deveria ser?
fn is_right(stream: &Stream, flow: Flow, choice: Option<&str>) -> bool {
    let default = default_device(flow);
    match choice {
        Some(choice) if stream.device() == choice => true,
        // Aberto no lugar do escolhido, que pode ter voltado.
        Some(choice) => {
            !crate::platform::exists(choice) && default.is_none_or(|id| id == stream.device())
        }
        None => default.is_none_or(|id| id == stream.device()),
    }
}
