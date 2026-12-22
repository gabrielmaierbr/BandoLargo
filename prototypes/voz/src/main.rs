//! Protótipo da etapa 0: microfone, Opus e fone no mesmo computador.
//!
//! Nada é gravado em arquivo nem enviado pela rede.

mod block;
mod codec;
mod options;
mod player;
mod report;

use std::error::Error;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use block::{Block, Framer, SAMPLE_RATE, samples_to_nanos};
use codec::Codec;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    BufferSize, ErrorKind, SampleFormat, StreamConfig, StreamInstant, SupportedStreamConfig,
};
use options::Options;
use player::{Event, Player};
use report::{Report, percentile};
use rtrb::{Consumer, Producer, RingBuffer};

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

const BITRATE: i32 = 64_000;

fn main() -> Result<()> {
    let options = Options::parse(std::env::args().skip(1))?;
    let host = cpal::default_host();
    let input = host.default_input_device().ok_or("nenhum microfone encontrado")?;
    let output = host.default_output_device().ok_or("nenhuma saída de áudio encontrada")?;
    let input_config = input.default_input_config()?;
    let output_config = output.default_output_config()?;
    println!("microfone: {input} ({})", describe(&input_config));
    println!("saída: {output} ({})", describe(&output_config));
    if options.list_only {
        return Ok(());
    }
    if input_config.sample_rate() != SAMPLE_RATE
        || input_config.sample_format() != SampleFormat::F32
    {
        return Err("o protótipo só aceita microfone em 48 kHz e ponto flutuante".into());
    }

    let (captured_tx, captured_rx) = RingBuffer::new(32);
    let (ready_tx, ready_rx) = RingBuffer::new(32);
    let (events_tx, events_rx) = RingBuffer::new(1 << 16);
    let failed = Arc::new(AtomicBool::new(false));
    let peak = Arc::new(AtomicU32::new(0));
    // Última espera imposta por cada lado do Windows, em microssegundos.
    let input_wait = Arc::new(AtomicU32::new(0));
    let output_wait = Arc::new(AtomicU32::new(0));
    let gaps = Arc::new(AtomicU32::new(0));
    let on_error = |failed: Arc<AtomicBool>| {
        let gaps = gaps.clone();
        move |error: cpal::Error| {
            if is_transient(error.kind()) {
                gaps.fetch_add(1, Ordering::Relaxed);
                return;
            }
            eprintln!("falha no áudio: {error}");
            failed.store(true, Ordering::Relaxed);
        }
    };

    let channels = usize::from(input_config.channels());
    let mut framer = Framer::new(options.frame_ms * SAMPLE_RATE as usize / 1000, channels);
    let mut captured_tx: Producer<Block> = captured_tx;
    let input_peak = peak.clone();
    let wait = input_wait.clone();
    let microphone = input.build_input_stream(
        stream_config(&input_config),
        move |data: &[f32], info| {
            let level = data.iter().fold(0.0_f32, |level, sample| level.max(sample.abs()));
            // Números positivos em ponto flutuante mantêm a ordem quando vistos como inteiros.
            input_peak.fetch_max(level.to_bits(), Ordering::Relaxed);
            let timestamp = info.timestamp();
            wait.store(micros_between(timestamp.capture, timestamp.callback), Ordering::Relaxed);
            framer.push(data, nanos(timestamp.capture), |block| {
                let _ = captured_tx.push(block);
            });
        },
        on_error(failed.clone()),
        None,
    )?;

    let channels = usize::from(output_config.channels());
    let gain = f32::from(options.volume) / 100.0;
    let mut player = Player::new(ready_rx, events_tx, options.margin, gain);
    let wait = output_wait.clone();
    let headphones = output.build_output_stream(
        stream_config(&output_config),
        move |data: &mut [f32], info| {
            let timestamp = info.timestamp();
            wait.store(micros_between(timestamp.callback, timestamp.playback), Ordering::Relaxed);
            player.fill(data, channels, nanos(timestamp.playback));
        },
        on_error(failed.clone()),
        None,
    )?;

    let running = Arc::new(AtomicBool::new(true));
    let worker_running = running.clone();
    let worker = thread::spawn(move || process(captured_rx, ready_tx, &worker_running));
    headphones.play()?;
    microphone.play()?;
    let started = Instant::now();
    while started.elapsed() < options.run_for && !failed.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(50));
    }
    drop((microphone, headphones));
    running.store(false, Ordering::Relaxed);
    let codec = worker.join().map_err(|_| "a thread do Opus parou")??;

    print_report(&collect(events_rx), &codec, f32::from_bits(peak.load(Ordering::Relaxed)));
    let ms = |wait: &AtomicU32| f64::from(wait.load(Ordering::Relaxed)) / 1000.0;
    println!(
        "filas do Windows: entrada {:.1} ms, saída {:.1} ms",
        ms(&input_wait),
        ms(&output_wait)
    );
    println!("avisos passageiros do Windows: {}", gaps.load(Ordering::Relaxed));
    if failed.load(Ordering::Relaxed) { Err("o áudio parou antes do fim".into()) } else { Ok(()) }
}

/// O áudio continua depois destes avisos. Encerrar a chamada seria pior que o estalo.
const fn is_transient(kind: ErrorKind) -> bool {
    matches!(kind, ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied)
}

fn describe(config: &SupportedStreamConfig) -> String {
    format!("{} Hz, {} canais, {}", config.sample_rate(), config.channels(), config.sample_format())
}

fn stream_config(supported: &SupportedStreamConfig) -> StreamConfig {
    StreamConfig {
        channels: supported.channels(),
        sample_rate: SAMPLE_RATE,
        buffer_size: BufferSize::Default,
    }
}

fn nanos(instant: StreamInstant) -> u64 {
    u64::try_from(instant.as_nanos()).unwrap_or(u64::MAX)
}

fn micros_between(start: StreamInstant, end: StreamInstant) -> u32 {
    u32::try_from(end.saturating_duration_since(start).as_micros()).unwrap_or(u32::MAX)
}

#[derive(Debug, Default)]
struct CodecReport {
    frames: u32,
    bytes: usize,
    samples: usize,
    times: Vec<u64>,
    lookahead: usize,
}

/// Faz a ida e volta pelo Opus fora das threads de áudio.
fn process(
    mut captured: Consumer<Block>,
    mut ready: Producer<Block>,
    running: &AtomicBool,
) -> Result<CodecReport> {
    let mut codec = Codec::new(BITRATE)?;
    let mut report = CodecReport { lookahead: codec.lookahead()?, ..CodecReport::default() };
    while running.load(Ordering::Relaxed) {
        let Ok(mut block) = captured.pop() else {
            thread::sleep(Duration::from_micros(500));
            continue;
        };
        let started = Instant::now();
        report.bytes += codec.round_trip(&mut block)?;
        report.times.push(u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX));
        report.frames += 1;
        report.samples += block.len;
        let _ = ready.push(block);
    }
    Ok(report)
}

fn collect(mut events: Consumer<Event>) -> Report {
    let mut report = Report::default();
    while let Ok(event) = events.pop() {
        match event {
            Event::Latency(nanos) => report.latencies.push(nanos),
            Event::Underrun => report.underruns += 1,
            Event::Dropped => report.dropped += 1,
        }
    }
    report
}

#[allow(clippy::cast_precision_loss)]
fn print_report(report: &Report, codec: &CodecReport, peak: f32) {
    // O Opus atrasa o som dentro do quadro. O relógio dos quadros não vê isso.
    let lookahead = samples_to_nanos(codec.lookahead);
    let mut latencies: Vec<u64> = report.latencies.iter().map(|nanos| nanos + lookahead).collect();
    latencies.sort_unstable();
    let mut times = codec.times.clone();
    times.sort_unstable();
    let seconds = codec.samples as f64 / f64::from(SAMPLE_RATE);
    println!("pico do microfone: {:.1} dBFS", 20.0 * peak.max(1e-6).log10());
    println!(
        "atraso microfone → fone: mediana {:.1} ms, P95 {:.1} ms, máximo {:.1} ms",
        percentile(&latencies, 50),
        percentile(&latencies, 95),
        percentile(&latencies, 100)
    );
    println!("  incluído o atraso do Opus: {:.1} ms", lookahead as f64 / 1e6);
    println!(
        "Opus, ida e volta: mediana {:.3} ms, P95 {:.3} ms, {:.0} kbps",
        percentile(&times, 50),
        percentile(&times, 95),
        codec.bytes as f64 * 8.0 / 1000.0 / seconds.max(f64::EPSILON)
    );
    println!(
        "quadros: {}, falhas: {}, descartados: {}",
        codec.frames, report.underruns, report.dropped
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glitch_does_not_end_the_call() {
        assert!(is_transient(ErrorKind::Xrun));
        assert!(!is_transient(ErrorKind::DeviceNotAvailable));
        assert!(!is_transient(ErrorKind::StreamInvalidated));
    }
}
