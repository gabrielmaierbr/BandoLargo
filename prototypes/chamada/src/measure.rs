//! Compara ajustes do codificador nesta placa, sem rede e sem gravar imagem.

use std::fmt::Write;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use prototipo_video::encoder::{Encoder, Message, Settings, Tuning};
use prototipo_video::screen::Screen;
use prototipo_video::{Codec, Result};

const EACH: Duration = Duration::from_secs(4);
const FPS: u32 = 60;
const MBPS: u32 = 8;

struct Case {
    name: &'static str,
    every_update: bool,
    tuning: Tuning,
}

fn cases() -> [Case; 6] {
    let standard = Tuning { low_latency: None, quality: None };
    let case = |name, tuning| Case { name, every_update: false, tuning };
    [
        case("padrão do programa", standard),
        Case { every_update: true, ..case("todas as atualizações do monitor", standard) },
        case("com baixo atraso", Tuning { low_latency: Some(true), ..standard }),
        case("sem baixo atraso", Tuning { low_latency: Some(false), ..standard }),
        case("mais rápido", Tuning { quality: Some(0), ..standard }),
        case("mais qualidade", Tuning { quality: Some(100), ..standard }),
    ]
}

pub enum Progress {
    /// Quantos ajustes já terminaram.
    Done(usize),
    Finished(String),
}

/// Medição em andamento. Continua até o fim mesmo se descartada.
pub struct Measurement(Receiver<Progress>);

pub const CASES: usize = 6;

impl Measurement {
    pub fn start() -> Self {
        let (sender, progress) = channel();
        thread::spawn(move || {
            let mut text = String::from("medição da placa de vídeo, H.264 a 60 FPS");
            for (index, case) in cases().iter().enumerate() {
                let result = measure(case).unwrap_or_else(|error| format!("falhou: {error}"));
                let _ = write!(text, "\n{}: {result}", case.name);
                if sender.send(Progress::Done(index + 1)).is_err() {
                    return;
                }
            }
            let _ = sender.send(Progress::Finished(text));
        });
        Self(progress)
    }

    pub fn poll(&self) -> Option<Progress> {
        self.0.try_recv().ok()
    }
}

fn measure(case: &Case) -> Result<String> {
    let (sender, receiver) = channel();
    let screen = Screen::start(FPS, case.every_update, sender.clone())?;
    let settings = Settings {
        codec: Codec::H264,
        size: screen.size,
        fps: FPS,
        mbps: MBPS,
        tuning: case.tuning,
    };
    let (mut total, mut waited, mut sent) = (Vec::new(), Vec::new(), Vec::new());
    let result = Encoder::new(&screen.device, settings).and_then(|encoder| {
        let name = encoder.name().to_owned();
        let ending = sender.clone();
        thread::spawn(move || {
            thread::sleep(EACH);
            let _ = ending.send(Message::End);
        });
        let started = Instant::now();
        encoder.run(&receiver, sender, &screen.returns, &mut |output| {
            // O primeiro segundo inclui ligar o codificador.
            if started.elapsed() > Duration::from_secs(1) {
                total.push(output.arrived.elapsed());
                waited.push(output.waited);
                sent.push(Instant::now());
            }
            Ok(())
        })?;
        Ok(name)
    });
    let (skipped, hertz) = (screen.skipped(), screen.hertz);
    screen.stop()?;
    let name = result?;
    let mut gaps: Vec<_> = sent.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let fps = match (sent.first(), sent.last()) {
        (Some(first), Some(last)) if last > first => {
            #[allow(clippy::cast_precision_loss)]
            let frames = (sent.len() - 1) as f64;
            frames / (*last - *first).as_secs_f64()
        }
        _ => 0.0,
    };
    Ok(format!(
        "{fps:.1} FPS, total P50 {:.1} P95 {:.1} ms, espera P50 {:.1} P95 {:.1} ms, \
         intervalo P95 {:.1} ms, {skipped} perdidos ({hertz} Hz, {name})",
        percentile(&mut total, 50),
        percentile(&mut total, 95),
        percentile(&mut waited, 50),
        percentile(&mut waited, 95),
        percentile(&mut gaps, 95),
    ))
}

/// Em milissegundos.
fn percentile(values: &mut [Duration], percent: usize) -> f64 {
    values.sort_unstable();
    let index = (values.len() * percent).div_ceil(100).saturating_sub(1);
    values.get(index).copied().unwrap_or_default().as_secs_f64() * 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_total_matches_cases() {
        assert_eq!(cases().len(), CASES);
        let mut values: Vec<_> = (1..=100).rev().map(Duration::from_millis).collect();
        assert!((percentile(&mut values, 95) - 95.0).abs() < 1e-9);
        assert!(percentile(&mut [], 50).abs() < 1e-9);
    }
}
