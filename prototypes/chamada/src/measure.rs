//! Compara ajustes do codificador nesta placa, sem rede e sem gravar imagem.

use std::fmt::Write;
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

use prototipo_video::encoder::{Encoder, Message, Rate, Settings, Tuning};
use prototipo_video::gpu::{create_device, dedicated_beside_integrated};
use prototipo_video::screen::Screen;
use prototipo_video::{Codec, Result};

const EACH: Duration = Duration::from_secs(4);
const FPS: u32 = 60;
const MBPS: u32 = 8;

struct Case {
    name: &'static str,
    every_update: bool,
    tuning: Tuning,
    /// Codifica na placa dedicada, em vez da que comanda a tela.
    dedicated: bool,
}

/// Havendo placa dedicada, mede os ajustes nela. A da tela entra só para comparação.
fn cases(has_dedicated: bool) -> Vec<Case> {
    let standard = Tuning::default();
    let case = |name, tuning| Case { name, every_update: false, tuning, dedicated: has_dedicated };
    let mut cases = vec![
        case("padrão do programa", standard),
        case("sem baixo atraso", Tuning { low_latency: Some(false), ..standard }),
        case(
            "baixo atraso e tempo real",
            Tuning { low_latency: Some(true), real_time: Some(true), ..standard },
        ),
        case("mais rápido", Tuning { quality: Some(0), ..standard }),
        case("variável sem guardar quadros", Tuning { rate: Rate::LowDelayVariable, ..standard }),
        case("taxa constante", Tuning { rate: Rate::Constant, ..standard }),
        case(
            "taxa constante, mais rápido",
            Tuning { rate: Rate::Constant, quality: Some(0), ..standard },
        ),
    ];
    if has_dedicated {
        cases.push(case("pelo caminho genérico do Windows", Tuning { generic: true, ..standard }));
        cases.push(Case { dedicated: false, ..case("placa da tela, padrão", standard) });
    } else {
        cases.push(Case { every_update: true, ..case("todas as atualizações", standard) });
    }
    cases
}

pub enum Progress {
    /// Quantos ajustes já terminaram.
    Done(usize),
    Finished(String),
}

/// Medição em andamento. Continua até o fim mesmo se descartada.
pub struct Measurement {
    progress: Receiver<Progress>,
    pub total: usize,
}

impl Measurement {
    /// `other_card` finge que há uma placa dedicada, para testar em um PC com uma só.
    pub fn start(other_card: bool) -> Self {
        let dedicated =
            if other_card { Some(None) } else { dedicated_beside_integrated().map(Some) };
        let cases = cases(dedicated.is_some());
        let total = cases.len();
        let (sender, progress) = channel();
        thread::spawn(move || {
            let mut text = String::from("medição da placa de vídeo, H.264 a 60 FPS");
            for (index, case) in cases.iter().enumerate() {
                let result = measure(case, dedicated.flatten())
                    .unwrap_or_else(|error| format!("falhou: {error}"));
                let _ = write!(text, "\n{}: {result}", case.name);
                if sender.send(Progress::Done(index + 1)).is_err() {
                    return;
                }
            }
            let _ = sender.send(Progress::Finished(text));
        });
        Self { progress, total }
    }

    pub fn poll(&self) -> Option<Progress> {
        self.progress.try_recv().ok()
    }
}

fn measure(case: &Case, adapter: Option<i64>) -> Result<String> {
    let (sender, receiver) = channel();
    let target = if case.dedicated { Some(create_device(adapter)?) } else { None };
    let screen = Screen::start(FPS, case.every_update, sender.clone(), target)?;
    let settings = Settings {
        codec: Codec::H264,
        size: screen.size,
        fps: FPS,
        mbps: MBPS,
        tuning: case.tuning,
    };
    let (mut total, mut waited, mut sent) = (Vec::new(), Vec::new(), Vec::new());
    let mut held = 0;
    let result = Encoder::new(&screen.device, settings).and_then(|encoder| {
        let refused = encoder.refused().join(", ");
        let refused = if refused.is_empty() { "nada".to_owned() } else { refused };
        let name = format!("{}, recusou: {refused}", encoder.name());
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
                held += output.held;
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
    #[allow(clippy::cast_precision_loss)]
    let held = held as f64 / total.len().max(1) as f64;
    Ok(format!(
        "{fps:.1} FPS, total P50 {:.1} P95 {:.1} ms, espera P50 {:.1} P95 {:.1} ms, \
         {held:.1} presos, intervalo P95 {:.1} ms, {skipped} perdidos ({hertz} Hz, {name})",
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
    fn dedicated_card_is_the_one_measured() {
        assert!(cases(false).iter().all(|case| !case.dedicated));
        assert_eq!(cases(true).iter().filter(|case| !case.dedicated).count(), 1);
        let mut values: Vec<_> = (1..=100).rev().map(Duration::from_millis).collect();
        assert!((percentile(&mut values, 95) - 95.0).abs() < 1e-9);
        assert!(percentile(&mut [], 50).abs() < 1e-9);
    }
}
