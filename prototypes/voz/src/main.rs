//! Protótipo da etapa 0: microfone, Opus e fone no mesmo computador.
//!
//! Nada é gravado em arquivo nem enviado pela rede.

mod options;
mod report;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use options::{Backend, Options};
use prototipo_voz::backend;
use prototipo_voz::backend::{Health, OnInput, OnOutput, Result, Streams};
use prototipo_voz::block::{Block, Framer, SAMPLE_RATE, samples_to_nanos};
use prototipo_voz::codec::Codec;
use prototipo_voz::player::{Event, Player};
use report::{Report, percentile};
use rtrb::{Consumer, Producer, RingBuffer};

const BITRATE: i32 = 64_000;

fn main() -> Result<()> {
    let options = Options::parse(std::env::args().skip(1))?;
    println!("{}", backend::cpal::describe_devices()?);
    #[cfg(windows)]
    print_periods()?;
    if options.list_only {
        return Ok(());
    }

    let (mut captured_tx, captured_rx) = RingBuffer::new(32);
    let (ready_tx, ready_rx) = RingBuffer::new(32);
    let (events_tx, events_rx) = RingBuffer::new(1 << 16);
    let health = Arc::new(Health::default());
    let peak = Arc::new(AtomicU32::new(0));
    // Última espera imposta por cada lado do Windows, em microssegundos.
    let input_wait = Arc::new(AtomicU32::new(0));
    let output_wait = Arc::new(AtomicU32::new(0));

    let mut framer = Framer::new(options.frame_ms * SAMPLE_RATE as usize / 1000);
    let (input_peak, wait) = (peak.clone(), input_wait.clone());
    let on_input: OnInput = Box::new(move |data, channels, timing| {
        let level = data.iter().fold(0.0_f32, |level, sample| level.max(sample.abs()));
        // Números positivos em ponto flutuante mantêm a ordem quando vistos como inteiros.
        input_peak.fetch_max(level.to_bits(), Ordering::Relaxed);
        wait.store(micros_between(timing.at, timing.now), Ordering::Relaxed);
        framer.push(data, channels, timing.at, |block| {
            let _ = captured_tx.push(block);
        });
    });
    let gain = f32::from(options.volume) / 100.0;
    let mut player = Player::new(ready_rx, events_tx, options.margin, gain);
    let wait = output_wait.clone();
    let on_output: OnOutput = Box::new(move |data, channels, timing| {
        wait.store(micros_between(timing.now, timing.at), Ordering::Relaxed);
        player.fill(data, channels, timing.at);
    });

    let running = Arc::new(AtomicBool::new(true));
    let worker_running = running.clone();
    let worker = thread::spawn(move || process(captured_rx, ready_tx, &worker_running));
    let streams = open(options, on_input, on_output, &health)?;
    let started = Instant::now();
    while started.elapsed() < options.run_for && !health.has_failed() {
        thread::sleep(Duration::from_millis(50));
    }
    drop(streams);
    running.store(false, Ordering::Relaxed);
    let codec = worker.join().map_err(|_| "a thread do Opus parou")??;

    print_report(&collect(events_rx), &codec, f32::from_bits(peak.load(Ordering::Relaxed)));
    let ms = |wait: &AtomicU32| f64::from(wait.load(Ordering::Relaxed)) / 1000.0;
    println!(
        "filas do Windows: entrada {:.1} ms, saída {:.1} ms",
        ms(&input_wait),
        ms(&output_wait)
    );
    println!("interrupções do dispositivo: {}", health.glitches());
    if health.has_failed() { Err("o áudio parou antes do fim".into()) } else { Ok(()) }
}

fn open(
    options: Options,
    on_input: OnInput,
    on_output: OnOutput,
    health: &Arc<Health>,
) -> Result<Box<dyn Streams>> {
    match options.backend {
        Backend::Cpal => backend::cpal::start(on_input, on_output, health),
        #[cfg(windows)]
        Backend::LowLatency => {
            backend::wasapi::start(on_input, on_output, options.output_periods, health)
        }
        #[cfg(not(windows))]
        Backend::LowLatency => Err("períodos curtos só existem no Windows".into()),
    }
}

#[cfg(windows)]
fn print_periods() -> Result<()> {
    use backend::wasapi::{period_ms, periods};
    for (name, periods) in ["do microfone", "da saída"].iter().zip(periods()?) {
        println!(
            "período {name}: padrão {:.2} ms, mínimo {:.2} ms",
            period_ms(periods.default),
            period_ms(periods.min)
        );
    }
    Ok(())
}

fn micros_between(start: u64, end: u64) -> u32 {
    u32::try_from(end.saturating_sub(start) / 1000).unwrap_or(u32::MAX)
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
