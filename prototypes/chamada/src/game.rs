//! Mede quanto um jogo perde de FPS enquanto a tela é transmitida.
//!
//! Alterna trechos com e sem transmissão e compara. A imagem é capturada e codificada como em
//! uma chamada, mas não sai do computador.

use std::fmt::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use prototipo_video::Codec;
use prototipo_video::encoder::Message;

use crate::presents::{Presents, Source};
use crate::session::{self, Command};
use crate::share;
use crate::state::State;
use crate::{clock, foreground};

/// Descartado no começo de cada trecho, até o jogo e a placa se acomodarem.
const SETTLE: Duration = Duration::from_secs(3);
const MEASURE: Duration = Duration::from_secs(12);
const ROUNDS: usize = 4;
/// Seguidos em tela cheia e desenhando, para não começar em uma tela de carregamento.
const STEADY_SECONDS: u32 = 8;
const MINIMUM_FPS: usize = 20;
/// Teto de uma transmissão em 1440p a 60 FPS.
const BITRATE: u32 = 20_000_000;

#[derive(Debug, Clone)]
pub enum Progress {
    /// Procurando um jogo em tela cheia.
    Waiting,
    /// Trecho em andamento, a partir de 1.
    Running(usize, usize),
    /// A pessoa saiu do jogo. O trecho recomeça quando ela voltar.
    Paused,
    Finished(String),
    Failed(String),
}

/// Teste em andamento. Descartar interrompe.
pub struct GameTest {
    progress: Receiver<Progress>,
    stopped: Arc<AtomicBool>,
}

impl GameTest {
    /// `each` troca a duração dos trechos, para conferir o teste sem esperar.
    pub fn start(
        presents: Presents,
        only_h264: bool,
        other_card: bool,
        each: Option<Duration>,
    ) -> Self {
        let (sender, progress) = channel();
        let stopped = Arc::new(AtomicBool::new(false));
        let flag = stopped.clone();
        thread::spawn(move || {
            let mut codecs = vec![Codec::H264];
            if !only_h264 {
                codecs.push(Codec::Av1);
            }
            let runner = Runner {
                presents,
                progress: sender,
                stopped: flag,
                other_card,
                each: each.unwrap_or(MEASURE),
            };
            let last = match runner.run(codecs) {
                Ok(text) => Progress::Finished(text),
                Err(Stop::Failed(reason)) => Progress::Failed(reason),
                Err(Stop::Cancelled | Stop::LeftGame) => return,
            };
            let _ = runner.progress.send(last);
        });
        Self { progress, stopped }
    }

    pub fn poll(&self) -> Option<Progress> {
        self.progress.try_recv().ok()
    }
}

impl Drop for GameTest {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
    }
}

enum Stop {
    Cancelled,
    LeftGame,
    Failed(String),
}

/// Medidas de um trecho.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Sample {
    fps: f64,
    /// Média dos quadros mais demorados, 1% do total, em FPS.
    low: f64,
    sent_fps: f64,
    encoding_ms: f64,
    skipped: u32,
}

struct Runner {
    presents: Presents,
    progress: Sender<Progress>,
    stopped: Arc<AtomicBool>,
    other_card: bool,
    each: Duration,
}

/// Ordem espelhada: aquecimento ou mudança lenta na cena pesa igual em todas as condições.
fn order(conditions: usize) -> Vec<usize> {
    (0..ROUNDS)
        .flat_map(|round| {
            (0..conditions).map(
                move |index| {
                    if round % 2 == 0 { index } else { conditions - 1 - index }
                },
            )
        })
        .collect()
}

impl Runner {
    fn run(&self, codecs: Vec<Codec>) -> Result<String, Stop> {
        let _ = self.progress.send(Progress::Waiting);
        let game = self.find_game()?;
        let name = foreground::name(game).unwrap_or_else(|| "jogo".to_owned());
        // A primeira condição é sem transmitir.
        let mut conditions = vec![None];
        conditions.extend(codecs.into_iter().map(Some));
        let mut notes = Vec::new();
        self.drop_unsupported(&mut conditions, &mut notes);
        if conditions.len() == 1 {
            return Err(Stop::Failed(notes.join("; ")));
        }
        let order = order(conditions.len());
        let mut samples = vec![Vec::new(); conditions.len()];
        let mut sources = Vec::new();
        let mut hertz = 0;
        for (index, condition) in order.iter().enumerate() {
            let _ = self.progress.send(Progress::Running(index + 1, order.len()));
            let (sample, source) = loop {
                match self.segment(game, conditions[*condition], &mut hertz) {
                    Err(Stop::LeftGame) => {
                        let _ = self.progress.send(Progress::Paused);
                        self.wait_for(game)?;
                        let _ = self.progress.send(Progress::Running(index + 1, order.len()));
                    }
                    result => break result?,
                }
            };
            samples[*condition].push(sample);
            sources.push(source);
        }
        let kernel = sources.iter().filter(|source| **source == Source::Kernel).count();
        if kernel != 0 && kernel != sources.len() {
            notes.push("a forma de contar mudou no meio do teste: repita".to_owned());
        }
        let lost = self.presents.lost();
        if lost > 0 {
            notes.push(format!("o Windows descartou {lost} registros: repita"));
        }
        let way = if kernel == 0 { "DirectX" } else { "núcleo do Windows" };
        let head = format!("teste com jogo: {name}, monitor de {hertz} Hz, contagem por {way}");
        Ok(report(&head, &conditions, &samples, hertz, notes))
    }

    /// Espera sem deixar de atender ao cancelamento.
    fn sleep(&self, time: Duration, game: Option<u32>) -> Result<(), Stop> {
        let until = Instant::now() + time;
        loop {
            if self.stopped.load(Ordering::Relaxed) {
                return Err(Stop::Cancelled);
            }
            if game.is_some() && foreground::fullscreen() != game {
                return Err(Stop::LeftGame);
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Ok(());
            }
            thread::sleep(left.min(Duration::from_millis(200)));
        }
    }

    fn find_game(&self) -> Result<u32, Stop> {
        let (mut candidate, mut steady) = (None, 0);
        loop {
            self.presents.clear();
            let from = clock::now();
            self.sleep(Duration::from_secs(1), None)?;
            let current = foreground::fullscreen();
            let frames = current
                .and_then(|process| self.presents.of(process, from, clock::now()))
                .map_or(0, |(_, frames)| frames.len());
            if current.is_some() && current == candidate && frames >= MINIMUM_FPS {
                steady += 1;
            } else {
                (candidate, steady) = (current, 0);
            }
            if let Some(process) = candidate
                && steady >= STEADY_SECONDS
            {
                return Ok(process);
            }
        }
    }

    fn wait_for(&self, game: u32) -> Result<(), Stop> {
        loop {
            self.sleep(Duration::from_millis(500), None)?;
            if foreground::name(game).is_none() {
                return Err(Stop::Failed("o jogo foi fechado antes do fim do teste".to_owned()));
            }
            if foreground::fullscreen() == Some(game) {
                match self.sleep(SETTLE, Some(game)) {
                    Err(Stop::LeftGame) => {}
                    result => return result,
                }
            }
        }
    }

    /// Tira os formatos que esta placa não codifica, antes de gastar o tempo da pessoa.
    fn drop_unsupported(&self, conditions: &mut Vec<Option<Codec>>, notes: &mut Vec<String>) {
        conditions.retain(|condition| {
            let Some(codec) = condition else { return true };
            let sharing = Sharing::start(*codec, self.other_card);
            let started = Instant::now();
            while !sharing.is_sending() && !sharing.share.is_over() {
                if started.elapsed() > Duration::from_secs(5) {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
            let works = sharing.is_sending();
            if !works {
                let reason = sharing.state.details().screen_error;
                let reason = reason.unwrap_or_else(|| "não respondeu".to_owned());
                notes.push(format!("{codec:?} não foi testado: {reason}"));
            }
            works
        });
    }

    fn segment(
        &self,
        game: u32,
        codec: Option<Codec>,
        hertz: &mut u32,
    ) -> Result<(Sample, Source), Stop> {
        let sharing = codec.map(|codec| Sharing::start(codec, self.other_card));
        self.sleep(SETTLE, Some(game))?;
        self.presents.clear();
        let counted = |sharing: &Sharing| {
            let read = |value: &std::sync::atomic::AtomicU32| value.load(Ordering::Relaxed);
            read(&sharing.state.frames_sent)
        };
        let before = sharing.as_ref().map_or(0, counted);
        let from = clock::now();
        self.sleep(self.each, Some(game))?;
        let until = clock::now();
        let seconds = Duration::from_nanos(until - from).as_secs_f64();
        let mut sample = Sample::default();
        if let Some(sharing) = sharing {
            sample.sent_fps = f64::from(counted(&sharing) - before) / seconds;
            sample.encoding_ms = sharing.state.encoding_time().as_secs_f64() * 1000.0;
            *hertz = sharing.state.monitor_hertz();
            let failed = sharing.share.is_over();
            let state = sharing.state.clone();
            // Esperar o fim deixa o próximo trecho limpo e completa a contagem de perdidos.
            sharing.finish();
            sample.skipped = state.frames_skipped.load(Ordering::Relaxed);
            if failed {
                let reason = state.details().screen_error.unwrap_or_default();
                return Err(Stop::Failed(format!("a transmissão parou: {reason}")));
            }
        }
        let counted = self.presents.of(game, from, until);
        let (source, frames) = counted
            .filter(|(_, frames)| frames.len() > 1)
            .ok_or_else(|| Stop::Failed("o jogo parou de desenhar durante o teste".to_owned()))?;
        (sample.fps, sample.low) = rates(&frames, seconds);
        Ok((sample, source))
    }
}

/// Transmissão igual à de uma chamada, sem ninguém do outro lado.
struct Sharing {
    share: share::Share,
    state: Arc<State>,
}

impl Sharing {
    fn start(codec: Codec, other_card: bool) -> Self {
        let state = Arc::new(State::default());
        let (commands, received) = session::commands();
        thread::spawn(move || {
            for command in received {
                if let Command::Sharing(Some(encoder)) = command {
                    let _ = encoder.send(Message::Bitrate(BITRATE));
                }
            }
        });
        let share = share::start(vec![codec], commands, state.clone(), other_card);
        Self { share, state }
    }

    fn is_sending(&self) -> bool {
        self.state.frames_sent.load(Ordering::Relaxed) > 0
    }

    fn finish(self) {
        self.share.finish();
    }
}

/// FPS médio e o dos quadros mais demorados.
#[allow(clippy::cast_precision_loss)]
fn rates(frames: &[u64], seconds: f64) -> (f64, f64) {
    let mut gaps: Vec<_> = frames.windows(2).map(|pair| pair[1] - pair[0]).collect();
    gaps.sort_unstable_by(|a, b| b.cmp(a));
    let slowest = gaps.len().div_ceil(100);
    let total: u64 = gaps.iter().take(slowest).sum();
    let low = if total == 0 { 0.0 } else { slowest as f64 * 1e9 / total as f64 };
    (frames.len() as f64 / seconds, low)
}

#[allow(clippy::cast_precision_loss)]
fn mean(samples: &[Sample], value: impl Fn(&Sample) -> f64) -> f64 {
    samples.iter().map(value).sum::<f64>() / samples.len().max(1) as f64
}

/// Diferença entre o melhor e o pior trecho iguais, em porcentagem da média.
fn variation(samples: &[Sample]) -> f64 {
    let fps = || samples.iter().map(|sample| sample.fps);
    let spread = fps().fold(f64::MIN, f64::max) - fps().fold(f64::MAX, f64::min);
    100.0 * spread / mean(samples, |sample| sample.fps)
}

fn report(
    head: &str,
    conditions: &[Option<Codec>],
    samples: &[Vec<Sample>],
    hertz: u32,
    mut notes: Vec<String>,
) -> String {
    let mut text = head.to_owned();
    let alone = &samples[0];
    let (fps, low) = (mean(alone, |sample| sample.fps), mean(alone, |sample| sample.low));
    let _ = write!(text, "\nsem transmitir: {fps:.1} FPS, 1% piores {low:.1}");
    let mut widest = variation(alone);
    for (condition, samples) in conditions.iter().zip(samples).skip(1) {
        let Some(codec) = condition else { continue };
        let with = mean(samples, |sample| sample.fps);
        let low_with = mean(samples, |sample| sample.low);
        widest = widest.max(variation(samples));
        let _ = write!(
            text,
            "\ntransmitindo em {codec:?}: {with:.1} FPS, 1% piores {low_with:.1}. \
             Perda de {:.1}% na média e {:.1}% nos piores. \
             Transmissão a {:.1} FPS, {:.1} ms por quadro, {} perdidos",
            100.0 * (1.0 - with / fps),
            100.0 * (1.0 - low_with / low),
            mean(samples, |sample| sample.sent_fps),
            mean(samples, |sample| sample.encoding_ms),
            samples.iter().map(|sample| sample.skipped).sum::<u32>(),
        );
    }
    let _ = write!(text, "\nvariação do próprio jogo entre trechos iguais: até {widest:.1}%");
    if hertz > 0 && (fps / f64::from(hertz) - 1.0).abs() < 0.03 || variation(alone) < 0.2 {
        notes.push(
            "o FPS parece limitado (V-Sync ou limite do jogo), o que esconde a perda: \
             desligue o limite e repita"
                .to_owned(),
        );
    }
    if widest > 10.0 {
        notes.push("a cena mudou demais: repita parado em um lugar calmo".to_owned());
    }
    for (condition, samples) in conditions.iter().zip(samples) {
        let name = condition.map_or_else(|| "sem".to_owned(), |codec| format!("{codec:?}"));
        let list: Vec<_> = samples.iter().map(|sample| format!("{:.1}", sample.fps)).collect();
        let _ = write!(text, "\ntrechos {name}: {}", list.join(" "));
    }
    for note in notes {
        let _ = write!(text, "\natenção: {note}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_drift_does_not_look_like_a_loss() {
        for conditions in 2..=3 {
            // O jogo perde 1 FPS a cada trecho, com ou sem transmissão.
            let mut samples = vec![Vec::new(); conditions];
            let mut fps = 200.0;
            for condition in order(conditions) {
                samples[condition].push(Sample { fps, ..Sample::default() });
                fps -= 1.0;
            }
            let means: Vec<_> = samples.iter().map(|list| mean(list, |s| s.fps)).collect();
            assert!(means.iter().all(|value| (value - means[0]).abs() < 1e-9), "{means:?}");
        }
    }

    #[test]
    fn slowest_frames_stand_out() {
        // 99 quadros de 10 ms e um engasgo de 100 ms.
        let mut at = 0;
        let mut frames = vec![0];
        for index in 0..100 {
            at += if index == 50 { 100_000_000 } else { 10_000_000 };
            frames.push(at);
        }
        let (fps, low) = rates(&frames, 1.09);
        assert!((fps - 101.0 / 1.09).abs() < 1e-9);
        assert!((low - 10.0).abs() < 1e-9, "{low}");
    }

    #[test]
    fn report_states_the_loss_and_warns_about_limits() {
        let list = |values: [f64; 4]| {
            values.map(|fps| Sample { fps, low: fps / 2.0, ..Sample::default() }).to_vec()
        };
        let conditions = [None, Some(Codec::H264)];
        let free = [list([200.0, 202.0, 198.0, 200.0]), list([180.0; 4])];
        let text = report("x", &conditions, &free, 144, Vec::new());
        assert!(text.contains("Perda de 10.0% na média"), "{text}");
        assert!(!text.contains("limitado"), "{text}");
        let capped = [list([144.0, 143.5, 144.2, 144.0]), list([144.0; 4])];
        assert!(report("x", &conditions, &capped, 144, Vec::new()).contains("limitado"));
    }
}
