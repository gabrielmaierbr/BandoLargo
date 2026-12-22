//! Som no Linux, pelo protocolo do PulseAudio. O PipeWire, que o substituiu na maioria dos
//! sistemas, atende pelo mesmo caminho.
//!
//! Cada aparelho aberto tem a própria thread e a própria ligação com o servidor de som.

use std::cell::RefCell;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use bandolargo_clock as clock;
use libpulse_binding::callbacks::ListResult;
use libpulse_binding::context::{Context, FlagSet as ContextFlags, State as ContextState};
use libpulse_binding::def::BufferAttr;
use libpulse_binding::mainloop::standard::Mainloop;
use libpulse_binding::proplist::properties::{APPLICATION_NAME, APPLICATION_PROCESS_ID};
use libpulse_binding::sample::{Format, Spec};
use libpulse_binding::stream::{
    FlagSet, Latency, PeekResult, SeekMode, State as StreamState, Stream as Channel,
};
use libpulse_binding::time::MicroSeconds;

use super::{Device, Flow, Heard, OnInput, OnOutput, Playing};
use crate::Result;
use crate::block::SAMPLE_RATE;

const CHANNELS: usize = 2;
const BYTES_PER_FRAME: usize = CHANNELS * 4;
/// 10 ms.
const PERIOD: usize = SAMPLE_RATE as usize / 100;
/// Espera para abrir ou perguntar algo.
const TIMEOUT: Duration = Duration::from_secs(3);
/// O que fica pronto à frente, no início e no máximo, em períodos.
const FIRST_AHEAD: usize = 2;
const MOST_AHEAD: usize = 8;
/// De quanto em quanto tempo procurar programas que começaram a tocar.
const LOOK_EVERY: Duration = Duration::from_millis(500);

/// Aparelho aberto. Fecha ao ser descartado.
pub struct Stream {
    device: String,
    running: Arc<AtomicBool>,
    failed: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Stream {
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
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

const fn spec() -> Spec {
    Spec { format: Format::F32le, channels: CHANNELS as u8, rate: SAMPLE_RATE }
}

fn attributes(frames: usize) -> BufferAttr {
    let bytes = u32::try_from(frames * BYTES_PER_FRAME).unwrap_or(u32::MAX);
    BufferAttr {
        maxlength: u32::MAX,
        tlength: bytes,
        prebuf: 0,
        minreq: u32::try_from(PERIOD * BYTES_PER_FRAME / 2).unwrap_or(u32::MAX),
        fragsize: bytes,
    }
}

/// Ligação com o servidor de som, usada só pela thread que a abriu.
struct Server {
    // A ligação precisa acabar antes do laço que a atende.
    context: Context,
    mainloop: Mainloop,
}

impl Server {
    fn connect() -> Result<Self> {
        let mainloop = Mainloop::new().ok_or("sem memória para o som")?;
        let mut context = Context::new(&mainloop, "BandoLargo").ok_or("sem memória para o som")?;
        context.connect(None, ContextFlags::NOFLAGS, None)?;
        let mut server = Self { context, mainloop };
        server.until("o servidor de som não respondeu", |server| {
            match server.context.get_state() {
                ContextState::Ready => Some(Ok(())),
                ContextState::Failed | ContextState::Terminated => {
                    Some(Err("nenhum servidor de som".into()))
                }
                _ => None,
            }
        })?;
        Ok(server)
    }

    /// Atende o que chegou, esperando no máximo `limit`.
    fn turn(&mut self, limit: Duration) -> Result<()> {
        let limit = MicroSeconds(u64::try_from(limit.as_micros()).unwrap_or(0));
        self.mainloop.prepare(Some(limit))?;
        self.mainloop.poll()?;
        self.mainloop.dispatch()?;
        match self.context.get_state() {
            ContextState::Failed | ContextState::Terminated => {
                Err("o servidor de som fechou".into())
            }
            _ => Ok(()),
        }
    }

    fn until<T>(
        &mut self,
        failure: &str,
        mut done: impl FnMut(&mut Self) -> Option<Result<T>>,
    ) -> Result<T> {
        let limit = Instant::now() + TIMEOUT;
        loop {
            if let Some(answer) = done(self) {
                return answer;
            }
            if Instant::now() > limit {
                return Err(failure.into());
            }
            self.turn(Duration::from_millis(20))?;
        }
    }

    /// Espera o servidor aceitar um fluxo recém-pedido.
    fn open(&mut self, stream: &Channel) -> Result<()> {
        self.until("o aparelho de som não respondeu", |_| match stream.get_state() {
            StreamState::Ready => Some(Ok(())),
            StreamState::Failed | StreamState::Terminated => {
                Some(Err("o aparelho de som não abriu".into()))
            }
            _ => None,
        })
    }

    /// Faz uma pergunta que responde em partes. `ask` recebe onde guardar e o sinal de fim.
    fn gather<T: 'static>(
        &mut self,
        ask: impl FnOnce(&Context, Rc<RefCell<Vec<T>>>, Rc<RefCell<bool>>),
    ) -> Result<Vec<T>> {
        let (found, done) = (Rc::new(RefCell::new(Vec::new())), Rc::new(RefCell::new(false)));
        ask(&self.context, found.clone(), done.clone());
        self.until("o servidor de som não respondeu", |_| done.borrow().then_some(Ok(())))?;
        Ok(found.take())
    }

    fn devices(&mut self, flow: Flow) -> Result<Vec<Device>> {
        self.gather(move |context, found, done| {
            macro_rules! collect {
                ($skip:expr) => {
                    move |item| match item {
                        ListResult::Item(item) if $skip(item) => {}
                        ListResult::Item(item) => {
                            if let Some(id) = &item.name {
                                let name = item.description.as_ref().unwrap_or(id).to_string();
                                found.borrow_mut().push(Device { id: id.to_string(), name });
                            }
                        }
                        ListResult::End | ListResult::Error => *done.borrow_mut() = true,
                    }
                };
            }
            use libpulse_binding::context::introspect::{SinkInfo, SourceInfo};
            // Cada saída tem uma entrada que a ouve. Não é um microfone.
            let is_monitor = |source: &SourceInfo<'_>| source.monitor_of_sink.is_some();
            match flow {
                Flow::Input => {
                    context.introspect().get_source_info_list(collect!(is_monitor));
                }
                Flow::Output => {
                    context.introspect().get_sink_info_list(collect!(|_: &SinkInfo<'_>| false));
                }
            }
        })
    }

    fn default_device(&mut self, flow: Flow) -> Result<Option<String>> {
        let found = self.gather(move |context, found, done| {
            context.introspect().get_server_info(move |server| {
                let name = match flow {
                    Flow::Input => &server.default_source_name,
                    Flow::Output => &server.default_sink_name,
                };
                found.borrow_mut().extend(name.as_ref().map(ToString::to_string));
                *done.borrow_mut() = true;
            });
        })?;
        Ok(found.into_iter().next())
    }

    /// O que cada programa está tocando.
    fn playing(&mut self) -> Result<Vec<Tune>> {
        self.gather(move |context, found, done| {
            context.introspect().get_sink_input_info_list(move |item| match item {
                ListResult::Item(item) => {
                    let process = item.proplist.get_str(APPLICATION_PROCESS_ID);
                    let name = item.proplist.get_str(APPLICATION_NAME);
                    found.borrow_mut().push(Tune {
                        index: item.index,
                        process: process.and_then(|text| text.parse().ok()),
                        name: name.unwrap_or_default(),
                    });
                }
                ListResult::End | ListResult::Error => *done.borrow_mut() = true,
            });
        })
    }
}

/// Um som que um programa está tocando.
struct Tune {
    index: u32,
    process: Option<u32>,
    name: String,
}

/// Abre o som em uma thread própria e a mantém até o descarte.
fn launch<T>(
    open: impl FnOnce(&mut Server) -> Result<(T, String)> + Send + 'static,
    run: impl FnOnce(&mut Server, &mut T, &AtomicBool) -> Result<()> + Send + 'static,
) -> Result<Stream> {
    let (opened_tx, opened) = mpsc::channel();
    let running = Arc::new(AtomicBool::new(true));
    let failed = Arc::new(AtomicBool::new(false));
    let (active, failure) = (running.clone(), failed.clone());
    let thread = thread::spawn(move || {
        let opened = Server::connect().and_then(|mut server| {
            let (open, device) = open(&mut server)?;
            Ok((server, open, device))
        });
        match opened {
            Ok((mut server, mut open, device)) => {
                let _ = opened_tx.send(Ok(device));
                if run(&mut server, &mut open, &active).is_err() {
                    failure.store(true, Ordering::Relaxed);
                }
                // O fluxo precisa acabar antes da ligação.
                drop(open);
            }
            Err(error) => {
                let _ = opened_tx.send(Err(error));
            }
        }
    });
    let device = opened.recv().map_err(|_| "a thread de áudio parou")??;
    Ok(Stream { device, running, failed, thread: Some(thread) })
}

fn new_channel(server: &mut Server) -> Result<Channel> {
    let channel = Channel::new(&mut server.context, "Chamada", &spec(), None);
    Ok(channel.ok_or("o servidor de som recusou o formato")?)
}

fn name_of(channel: &Channel) -> String {
    channel.get_device_name().map(|name| name.to_string()).unwrap_or_default()
}

const TIMED: FlagSet =
    FlagSet::ADJUST_LATENCY.union(FlagSet::AUTO_TIMING_UPDATE).union(FlagSet::INTERPOLATE_TIMING);

/// Quanto tempo entre o aparelho e este programa.
fn latency(channel: &Channel) -> u64 {
    match channel.get_latency() {
        Ok(Latency::Positive(time)) => time.0 * 1000,
        _ => 0,
    }
}

/// Entrega o que chegou. Uma falha no meio vira silêncio, para o tempo não encolher.
fn drain(
    channel: &mut Channel,
    samples: &mut Vec<f32>,
    mut take: impl FnMut(&[f32]),
) -> Result<()> {
    loop {
        samples.clear();
        match channel.peek()? {
            PeekResult::Empty => return Ok(()),
            PeekResult::Hole(len) => samples.resize(len / 4, 0.0),
            PeekResult::Data(bytes) => {
                samples.extend(bytes.as_chunks().0.iter().map(|bytes| f32::from_le_bytes(*bytes)));
            }
        }
        channel.discard()?;
        take(samples);
    }
}

pub fn record(device: Option<&str>, mut on_input: OnInput) -> Result<Stream> {
    let device = device.map(str::to_owned);
    let open = move |server: &mut Server| {
        let mut channel = new_channel(server)?;
        channel.connect_record(device.as_deref(), Some(&attributes(PERIOD)), TIMED)?;
        server.open(&channel)?;
        let name = name_of(&channel);
        Ok((channel, name))
    };
    launch(open, move |server, channel, running| {
        let mut samples = Vec::new();
        while running.load(Ordering::Relaxed) {
            server.turn(Duration::from_millis(50))?;
            is_alive(channel)?;
            let first = clock::now().saturating_sub(latency(channel));
            drain(channel, &mut samples, |samples| on_input(samples, CHANNELS, first))?;
        }
        Ok(())
    })
}

fn is_alive(channel: &Channel) -> Result<()> {
    match channel.get_state() {
        StreamState::Ready => Ok(()),
        _ => Err("o aparelho de som foi desligado".into()),
    }
}

/// `periods` é quanto áudio fica pronto à frente. Mais evita falhas, menos evita atraso.
pub fn play(device: Option<&str>, periods: u32, mut on_output: OnOutput) -> Result<Stream> {
    let device = device.map(str::to_owned);
    let first = FIRST_AHEAD.max(periods as usize);
    let open = move |server: &mut Server| {
        let mut channel = new_channel(server)?;
        let attributes = attributes(first * PERIOD);
        channel.connect_playback(device.as_deref(), Some(&attributes), TIMED, None, None)?;
        server.open(&channel)?;
        let name = name_of(&channel);
        Ok((channel, name))
    };
    launch(open, move |server, channel, running| {
        let starved = Rc::new(RefCell::new(false));
        let mark = starved.clone();
        channel.set_underflow_callback(Some(Box::new(move || *mark.borrow_mut() = true)));
        let (mut ahead, started) = (first, Instant::now());
        let (mut samples, mut bytes) = (Vec::new(), Vec::new());
        while running.load(Ordering::Relaxed) {
            let wanted = channel.writable_size().unwrap_or(0) / BYTES_PER_FRAME;
            if wanted >= PERIOD / 2 {
                samples.clear();
                samples.resize(wanted * CHANNELS, 0.0);
                on_output(&mut samples, CHANNELS, clock::now() + latency(channel));
                bytes.clear();
                bytes.extend(samples.iter().flat_map(|sample: &f32| sample.to_le_bytes()));
                channel.write_copy(&bytes, 0, SeekMode::Relative)?;
            }
            server.turn(Duration::from_millis(5))?;
            is_alive(channel)?;
            // Faltou som: guarda mais, até um limite. No começo é normal.
            if starved.take() && ahead < MOST_AHEAD && started.elapsed() > Duration::from_secs(1) {
                ahead += 1;
                channel.set_buffer_attr(&attributes(ahead * PERIOD), |_| {});
            }
        }
        Ok(())
    })
}

/// Um programa ouvido, com o que dele ainda não foi entregue.
struct Ear {
    channel: Channel,
    waiting: VecDeque<f32>,
    /// Já juntou o bastante para começar.
    is_ready: bool,
}

/// Quanto juntar de um programa antes de começar, e quanto guardar no máximo.
const RESERVE: usize = 3 * PERIOD * CHANNELS;
const MOST_WAITING: usize = 12 * PERIOD * CHANNELS;

/// O que um programa está tocando, ou todos menos um. Quem começar a tocar depois também entra.
///
/// Entrega o tempo todo, mesmo em silêncio, no relógio deste computador.
pub fn listen(heard: Heard, mut on_input: OnInput) -> Result<Stream> {
    let is_wanted = move |tune: &Tune| match heard {
        Heard::Only(process) => tune.process == Some(process),
        Heard::AllBut(process) => tune.process != Some(process),
    };
    // A primeira pergunta já mostra se o servidor responde.
    let open = |server: &mut Server| {
        server.playing()?;
        Ok((HashMap::<u32, Ear>::new(), String::new()))
    };
    launch(open, move |server, ears, running| {
        let (mut looked, start) = (None::<Instant>, Instant::now());
        let (mut samples, mut delivered) = (Vec::new(), 0_u64);
        let mut mixed = [0.0; PERIOD * CHANNELS];
        while running.load(Ordering::Relaxed) {
            if looked.is_none_or(|at| at.elapsed() >= LOOK_EVERY) {
                looked = Some(Instant::now());
                let tunes: Vec<_> =
                    server.playing()?.into_iter().filter(|it| is_wanted(it)).collect();
                ears.retain(|index, ear| {
                    tunes.iter().any(|tune| tune.index == *index) && is_alive(&ear.channel).is_ok()
                });
                for tune in tunes {
                    if let Entry::Vacant(place) = ears.entry(tune.index) {
                        // Um que acabou de parar não derruba os outros.
                        if let Ok(ear) = hear(server, tune.index) {
                            place.insert(ear);
                        }
                    }
                }
            }
            server.turn(Duration::from_millis(3))?;
            for ear in ears.values_mut().filter(|ear| is_alive(&ear.channel).is_ok()) {
                let waiting = &mut ear.waiting;
                drain(&mut ear.channel, &mut samples, |samples| waiting.extend(samples))?;
                ear.is_ready |= waiting.len() >= RESERVE;
                // Os relógios se afastam aos poucos. O excesso sai em pares inteiros.
                let excess = waiting.len().saturating_sub(MOST_WAITING) / CHANNELS * CHANNELS;
                waiting.drain(..excess);
            }
            let due = u64::try_from(start.elapsed().as_nanos()).unwrap_or(0)
                * u64::from(SAMPLE_RATE)
                / 1_000_000_000;
            while delivered + PERIOD as u64 <= due {
                mixed.fill(0.0);
                for ear in ears.values_mut().filter(|ear| ear.is_ready) {
                    let len = ear.waiting.len().min(mixed.len());
                    for (sum, sample) in mixed.iter_mut().zip(ear.waiting.drain(..len)) {
                        *sum += sample;
                    }
                    ear.is_ready = !ear.waiting.is_empty();
                }
                // A reserva, e o que ainda não saiu dela.
                let behind = (due - delivered) * 1_000_000_000 / u64::from(SAMPLE_RATE);
                on_input(&mixed, CHANNELS, clock::now().saturating_sub(behind + 30_000_000));
                delivered += PERIOD as u64;
            }
        }
        Ok(())
    })
}

fn hear(server: &mut Server, index: u32) -> Result<Ear> {
    let mut channel = new_channel(server)?;
    channel.set_monitor_stream(index)?;
    let flags = TIMED.union(FlagSet::DONT_MOVE);
    channel.connect_record(None, Some(&attributes(PERIOD)), flags)?;
    server.open(&channel)?;
    Ok(Ear { channel, waiting: VecDeque::new(), is_ready: false })
}

/// Programas que estão tocando algo agora, uma vez cada, sem este.
pub fn playing() -> Vec<Playing> {
    let mut found: Vec<Playing> = Vec::new();
    for tune in ask(Server::playing).unwrap_or_default() {
        if let Some(process) = tune.process.filter(|process| *process != std::process::id())
            && found.iter().all(|it| it.process != process)
        {
            found.push(Playing { process, name: tune.name });
        }
    }
    found
}

/// Aparelhos ligados agora.
pub fn devices(flow: Flow) -> Result<Vec<Device>> {
    ask(move |server| server.devices(flow))
}

pub fn default_device(flow: Flow) -> Option<String> {
    ask(move |server| server.default_device(flow)).ok()?
}

pub fn exists(device: &str) -> bool {
    [Flow::Input, Flow::Output]
        .into_iter()
        .any(|flow| devices(flow).is_ok_and(|all| all.iter().any(|it| it.id == device)))
}

type Question = Box<dyn FnOnce(&mut Server) + Send>;

/// Faz uma pergunta por uma ligação que fica aberta: elas se repetem a cada segundo.
fn ask<T: Send + 'static>(
    question: impl FnOnce(&mut Server) -> Result<T> + Send + 'static,
) -> Result<T> {
    static QUESTIONS: OnceLock<Mutex<mpsc::Sender<Question>>> = OnceLock::new();
    let questions = QUESTIONS.get_or_init(|| {
        let (sender, received) = mpsc::channel::<Question>();
        thread::spawn(move || {
            let mut server = None;
            for question in received {
                // Descobre se a ligação caiu desde a última pergunta.
                if server
                    .as_mut()
                    .is_some_and(|server: &mut Server| server.turn(Duration::ZERO).is_err())
                {
                    server = None;
                }
                if server.is_none() {
                    server = Server::connect().ok();
                }
                // Sem servidor, a pergunta é descartada, e quem espera percebe.
                if let Some(server) = &mut server {
                    question(server);
                }
            }
        });
        Mutex::new(sender)
    });
    let (sender, answer) = mpsc::channel();
    let question: Question = Box::new(move |server| {
        let _ = sender.send(question(server));
    });
    questions
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .send(question)
        .map_err(|_| "som parado")?;
    answer.recv().map_err(|_| "nenhum servidor de som")?
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No teste, o microfone é a própria saída, ligada por um aparelho de mentira.
    #[test]
    #[ignore = "precisa de um servidor de som em que a entrada ouve a saída"]
    fn what_is_played_is_captured_on_time() {
        assert!(!devices(Flow::Output).unwrap().is_empty());
        let output = default_device(Flow::Output).unwrap();
        assert!(exists(&output) && !exists("não existe"));
        // Um estalo por segundo, com a hora em que sairia.
        let clicks = Arc::new(Mutex::new(Vec::new()));
        let (made, mut position) = (clicks.clone(), 0_usize);
        let speaker = play(
            None,
            1,
            Box::new(move |data, channels, at| {
                for (index, frame) in data.chunks_exact_mut(channels).enumerate() {
                    let phase = position % SAMPLE_RATE as usize;
                    if phase == 0 {
                        made.lock().unwrap().push(at + (index as u64) * 1_000_000 / 48);
                    }
                    frame.fill(if phase < 48 { 0.8 } else { 0.0 });
                    position += 1;
                }
            }),
        )
        .unwrap();
        assert_eq!(speaker.device(), output);
        let heard = Arc::new(Mutex::new((Vec::new(), 0_usize)));
        let found = heard.clone();
        let microphone = record(
            None,
            Box::new(move |data, channels, at| {
                let (times, total) = &mut *found.lock().unwrap();
                let loud = data.chunks_exact(channels).position(|frame| frame[0] > 0.4);
                if let Some(index) = loud {
                    let at = at + (index as u64) * 1_000_000 / 48;
                    if times.last().is_none_or(|last| at > last + 500_000_000) {
                        times.push(at);
                    }
                }
                *total += data.len() / channels;
            }),
        )
        .unwrap();
        // Um aparelho de mentira pode levar uns dois segundos para engrenar.
        thread::sleep(Duration::from_secs(4));
        let (settled, before) = (clock::now(), heard.lock().unwrap().1);
        thread::sleep(Duration::from_secs(4));
        assert!(!speaker.has_failed() && !microphone.has_failed());
        drop((speaker, microphone));
        let (times, total) = &*heard.lock().unwrap();
        println!("{total} amostras, estalos ouvidos em {times:?}, feitos em {clicks:?}");
        let captured = total - before;
        assert!((180_000..205_000).contains(&captured), "{captured}");
        let times: Vec<_> = times.iter().filter(|time| **time > settled).collect();
        assert!(times.len() >= 2);
        for time in times {
            let near = clicks.lock().unwrap().iter().map(|made| made.abs_diff(*time)).min();
            assert!(near.unwrap() < 60_000_000, "{near:?}");
        }
    }
}
