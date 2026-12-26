//! Som no Mac. Os aparelhos ficam em `nekoyobu-mac`; aqui, só o jeito que o resto do programa espera.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use nekoyobu_clock as clock;
use nekoyobu_mac::Listening;
use nekoyobu_mac::sound::{Line, is_there, plugs, usual};

use super::{Device, Flow, Heard, OnInput, OnOutput, Playing};
use crate::Result;
use crate::block::SAMPLE_RATE;

/// 10 ms.
const PERIOD: usize = SAMPLE_RATE as usize / 100;
/// Voltas na fila do microfone: a que o sistema enche, e as de folga.
const TAKES: usize = 4;
/// De quanto em quanto tempo ver se o aparelho continua ligado.
const LOOK_EVERY: Duration = Duration::from_millis(700);

/// O que mantém o som aberto.
#[allow(dead_code)] // Só existe para ser descartado.
enum Open {
    Line(Line),
    Listening(Listening),
}

/// Aparelho aberto. Fecha ao ser descartado.
pub struct Stream {
    device: String,
    failed: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    _open: Open,
}

impl Stream {
    fn new(open: Open, device: String) -> Self {
        let failed = Arc::new(AtomicBool::new(false));
        let running = Arc::new(AtomicBool::new(true));
        let (end, on, id) = (failed.clone(), running.clone(), device.clone());
        if !id.is_empty() {
            thread::spawn(move || {
                let mut looked = Instant::now();
                while on.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_millis(50));
                    if looked.elapsed() >= LOOK_EVERY {
                        looked = Instant::now();
                        if !is_there(&id) {
                            end.store(true, Ordering::Relaxed);
                            return;
                        }
                    }
                }
            });
        }
        Self { device, failed, running, _open: open }
    }

    /// Parou de responder ou foi desligado.
    pub fn has_failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }

    pub fn device(&self) -> &str {
        &self.device
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
    }
}

const fn is_input(flow: Flow) -> bool {
    matches!(flow, Flow::Input)
}

/// O pedido, ou o que o sistema usa.
fn chosen(device: Option<&str>, flow: Flow) -> Result<String> {
    let device = device.map(str::to_owned).or_else(|| default_device(flow));
    Ok(device.ok_or("nenhum aparelho de som")?)
}

pub fn record(device: Option<&str>, mut on_input: OnInput) -> Result<Stream> {
    let device = chosen(device, Flow::Input)?;
    let length = clock::nanos(Duration::from_millis(10));
    let line = Line::take(Some(&device), (PERIOD, TAKES), move |samples| {
        on_input(samples, 1, clock::now().saturating_sub(length));
    })?;
    Ok(Stream::new(Open::Line(line), device))
}

pub fn play(device: Option<&str>, periods: u32, mut on_output: OnOutput) -> Result<Stream> {
    let device = chosen(device, Flow::Output)?;
    let count = (periods.max(1) as usize + 1).clamp(2, 8);
    // O que já está na fila toca antes.
    let ahead = clock::nanos(Duration::from_millis(10) * u32::try_from(count).unwrap_or(3));
    let line = Line::fill(Some(&device), (PERIOD, count), move |samples| {
        on_output(samples, 2, clock::now() + ahead);
    })?;
    Ok(Stream::new(Open::Line(line), device))
}

/// O som de outros programas.
pub fn listen(heard: Heard, mut on_input: OnInput) -> Result<Stream> {
    let only = match heard {
        Heard::Only(process) => Some(process),
        // O sistema já deixa este programa de fora.
        Heard::AllBut(_) => None,
    };
    let length = clock::nanos(Duration::from_millis(20));
    let listening = Listening::start(only, move |samples| {
        on_input(samples, 2, clock::now().saturating_sub(length));
    })?;
    Ok(Stream::new(Open::Listening(listening), String::new()))
}

/// Os programas são escolhidos pelas janelas.
pub const fn playing() -> Vec<Playing> {
    Vec::new()
}

#[allow(clippy::unnecessary_wraps)] // Nos outros sistemas, perguntar pode falhar.
pub fn devices(flow: Flow) -> Result<Vec<Device>> {
    let device = |plug: nekoyobu_mac::sound::Plug| Device { id: plug.id, name: plug.name };
    Ok(plugs(is_input(flow)).into_iter().map(device).collect())
}

pub fn default_device(flow: Flow) -> Option<String> {
    usual(is_input(flow))
}

pub fn exists(device: &str) -> bool {
    is_there(device)
}
