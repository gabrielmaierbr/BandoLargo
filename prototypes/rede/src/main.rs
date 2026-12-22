//! Protótipo da etapa 0: o mesmo teste de chamada em `str0m` e `rtc` (webrtc-rs).
//!
//! Tudo roda na memória, com rede simulada e relógio virtual. Nada sai do computador.

mod link;
mod media;
mod peer;
mod simulation;
mod with_rtc;
mod with_str0m;

use std::time::{Duration, Instant};

use link::Conditions;
use peer::{Codec, Peer, Result, Setup};
use simulation::{Outcome, Scenario, run};
use with_rtc::RtcPeer;
use with_str0m::Str0mPeer;

const START_BPS: f64 = 8e6;
const MAX_BPS: f64 = 30e6;
const SEEDS: [u64; 3] = [11, 1_234_567, 987_654_321];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Library {
    Str0m,
    Rtc,
}

impl Library {
    const fn name(self) -> &'static str {
        match self {
            Self::Str0m => "str0m",
            Self::Rtc => "rtc",
        }
    }

    fn open(self, now: Instant, setup: Setup) -> Result<Box<dyn Peer>> {
        Ok(match self {
            Self::Str0m => Box::new(Str0mPeer::new(now, setup)?),
            Self::Rtc => Box::new(RtcPeer::new(now, setup)?),
        })
    }
}

fn scenarios() -> Vec<Scenario> {
    let net = |mbps, delay, loss| Conditions { mbps, delay: Duration::from_millis(delay), loss };
    let scenario =
        |name, steps| Scenario { name, steps, seconds: 30, video_max_mbps: 8.0, with_file: false };
    vec![
        scenario("rede boa", vec![(0, net(100.0, 10, 0.0))]),
        scenario("perda de 2%", vec![(0, net(100.0, 25, 0.02))]),
        scenario("perda de 5%", vec![(0, net(100.0, 25, 0.05))]),
        scenario("banda de 5 Mbps", vec![(0, net(5.0, 25, 0.0))]),
        scenario(
            "banda cai de 20 para 4 e volta",
            vec![(0, net(20.0, 25, 0.0)), (10, net(4.0, 25, 0.0)), (20, net(20.0, 25, 0.0))],
        ),
        Scenario {
            with_file: true,
            ..scenario("arquivo junto, 20 Mbps", vec![(0, net(20.0, 25, 0.0))])
        },
    ]
}

/// Quem envia, quem recebe e com qual ajuste.
#[derive(Debug, Clone, Copy)]
struct Pair {
    from: Library,
    to: Library,
    codec: Codec,
    tuned: bool,
}

fn call(scenario: &Scenario, pair: Pair, seed: u64) -> Result<Outcome> {
    let start = Instant::now();
    let (a, b) = (([10, 0, 0, 1], 1000).into(), ([10, 0, 0, 2], 2000).into());
    let Pair { codec, tuned, .. } = pair;
    let setup = |local, remote| Setup {
        codec,
        local,
        remote,
        start_bps: START_BPS,
        max_bps: MAX_BPS,
        needed_bps: scenario.video_max_mbps * 1e6 / 0.8,
        tuned,
    };
    let mut sender = pair.from.open(start, setup(a, b))?;
    let mut receiver = pair.to.open(start, setup(b, a))?;
    run(scenario, codec, seed, start, sender.as_mut(), receiver.as_mut())
}

fn percentile(values: &[Duration], percent: usize) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let index = (sorted.len() * percent).div_ceil(100).saturating_sub(1);
    sorted.get(index).copied().unwrap_or_default().as_secs_f64() * 1000.0
}

/// Pior e melhor valor entre as sementes.
fn range(outs: &[Outcome], value: impl Fn(&Outcome) -> f64) -> String {
    let values: Vec<f64> = outs.iter().map(value).collect();
    let low = values.iter().copied().fold(f64::INFINITY, f64::min);
    let high = values.iter().copied().fold(0.0, f64::max);
    let places = usize::from(high < 100.0 && high - low < 10.0);
    if high - low < 0.05 {
        format!("{high:.places$}")
    } else {
        format!("{low:.places$}–{high:.places$}")
    }
}

#[allow(clippy::cast_precision_loss)]
fn print(pair: Pair, seconds: u64, outs: &[Outcome]) {
    let share = |got: usize, sent: usize| got as f64 * 100.0 / sent.max(1) as f64;
    println!(
        "  {:>5} → {:<5} {:?} {}",
        pair.from.name(),
        pair.to.name(),
        pair.codec,
        if pair.tuned { "ajustado" } else { "padrão" }
    );
    println!(
        "      voz   {}% P50 {} P95 {} P99 {} ms",
        range(outs, |o| share(o.voice.len(), o.voice_sent)),
        range(outs, |o| percentile(&o.voice, 50)),
        range(outs, |o| percentile(&o.voice, 95)),
        range(outs, |o| percentile(&o.voice, 99)),
    );
    println!(
        "      vídeo {}% P50 {} P95 {} P99 {} ms, maior pausa {} ms",
        range(outs, |o| share(o.video.len(), o.video_sent)),
        range(outs, |o| percentile(&o.video, 50)),
        range(outs, |o| percentile(&o.video, 95)),
        range(outs, |o| percentile(&o.video, 99)),
        range(outs, |o| o.longest_freeze.as_secs_f64() * 1000.0),
    );
    let target: Vec<String> = [2, 5, 10, 15, 20, 25, 30]
        .iter()
        .map(|second| format!("{:.1}", outs[0].target.get(second - 1).unwrap_or(&0.0)))
        .collect();
    println!(
        "      conecta {} ms, estimativa 2/5/10/15/20/25/30 s: {} Mbps, enviado {} MB, arquivo {} MB",
        range(outs, |o| o.connected_after.as_secs_f64() * 1000.0),
        target.join(" "),
        range(outs, |o| o.wire_bytes as f64 / 1e6),
        range(outs, |o| o.file_bytes as f64 / 1e6),
    );
    println!(
        "      processamento das duas pontas {} ms por segundo, acorda {} vezes por segundo",
        range(outs, |o| o.processing.as_secs_f64() * 1000.0 / seconds as f64),
        range(outs, |o| o.wakeups as f64 / seconds as f64),
    );
}

fn main() {
    use Library::{Rtc, Str0m};
    let pair = |from, to, codec, tuned| Pair { from, to, codec, tuned };
    // `prototipo-rede str0m banda` roda só essa biblioteca nos cenários com esse nome.
    let mut words = std::env::args().skip(1);
    let (library, name) = (words.next(), words.next().unwrap_or_default());
    for scenario in scenarios().into_iter().filter(|scenario| scenario.name.contains(&name)) {
        println!("{}", scenario.name);
        let mut pairs = Vec::new();
        for library in [Str0m, Rtc] {
            pairs.extend([false, true].map(|tuned| pair(library, library, Codec::H264, tuned)));
        }
        if scenario.name == "rede boa" {
            for codec in [Codec::H264, Codec::Av1] {
                pairs.extend([pair(Str0m, Rtc, codec, true), pair(Rtc, Str0m, codec, true)]);
            }
        }
        pairs.retain(|pair| library.as_ref().is_none_or(|name| pair.from.name() == name));
        for pair in pairs {
            let outs: Result<Vec<_>> =
                SEEDS.iter().map(|seed| call(&scenario, pair, *seed)).collect();
            match outs {
                Ok(outs) => print(pair, scenario.seconds, &outs),
                Err(error) => println!("  {pair:?}: FALHOU: {error}"),
            }
        }
    }
}
