//! WASAPI compartilhado em períodos curtos (`IAudioClient3`).
//!
//! Não toma o dispositivo só para si: o jogo e a música continuam tocando.
//! Todo o código `unsafe` do protótipo de voz fica aqui.
#![allow(unsafe_code)]

use std::marker::PhantomData;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY, AUDCLNT_BUFFERFLAGS_SILENT,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, EDataFlow, IAudioCaptureClient, IAudioClient3, IAudioClock,
    IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX,
    WAVEFORMATEXTENSIBLE, eCapture, eConsole, eRender,
};
use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows::Win32::Media::Multimedia::{KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW,
    WaitForSingleObject,
};
use windows::core::{PCWSTR, w};

use super::{Health, OnInput, OnOutput, Result, Streams, Timing};
use crate::block::{SAMPLE_RATE, samples_to_nanos};

/// Sem sinal por este tempo, o dispositivo parou.
const TIMEOUT_MS: u32 = 1000;

struct WasapiStreams {
    running: Arc<AtomicBool>,
    threads: Vec<JoinHandle<()>>,
}

impl Streams for WasapiStreams {}

impl Drop for WasapiStreams {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Relaxed);
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

pub fn start(
    on_input: OnInput,
    on_output: OnOutput,
    output_periods: u32,
    health: &Arc<Health>,
) -> Result<Box<dyn Streams>> {
    let running = Arc::new(AtomicBool::new(true));
    let mut streams = WasapiStreams { running: running.clone(), threads: Vec::new() };
    let run = running.clone();
    streams
        .threads
        .push(spawn(eRender, health, move |device| play(device, on_output, output_periods, &run))?);
    streams
        .threads
        .push(spawn(eCapture, health, move |device| record(device, on_input, &running))?);
    Ok(Box::new(streams))
}

/// Abre só a saída, para os sons do programa.
pub fn start_output(
    on_output: OnOutput,
    output_periods: u32,
    health: &Arc<Health>,
) -> Result<Box<dyn Streams>> {
    let running = Arc::new(AtomicBool::new(true));
    let run = running.clone();
    let thread =
        spawn(eRender, health, move |device| play(device, on_output, output_periods, &run))?;
    Ok(Box::new(WasapiStreams { running, threads: vec![thread] }))
}

/// Períodos do motor de áudio, em amostras.
#[derive(Debug, Clone, Copy, Default)]
pub struct Periods {
    pub default: u32,
    pub min: u32,
}

/// Períodos aceitos pelo microfone e pela saída padrão, sem abrir nenhum dos dois.
pub fn periods() -> Result<[Periods; 2]> {
    thread::spawn(|| {
        let _com = Com::new()?;
        Ok([Client::open(eCapture)?.periods, Client::open(eRender)?.periods])
    })
    .join()
    .map_err(|_| "a consulta de períodos parou")?
}

/// Abre o dispositivo na thread que vai usá-lo e espera o resultado da abertura.
fn spawn(
    flow: EDataFlow,
    health: &Arc<Health>,
    run: impl FnOnce(&Device) -> Result<()> + Send + 'static,
) -> Result<JoinHandle<()>> {
    let (opened_tx, opened) = mpsc::channel();
    let health = health.clone();
    let thread = thread::spawn(move || {
        let opened = Com::new().and_then(|com| Device::open(flow, &health).map(|d| (com, d)));
        match opened {
            Ok((_com, device)) => {
                let _ = opened_tx.send(Ok(()));
                let _priority = Priority::raise();
                if let Err(error) = run(&device) {
                    health.fail(&error);
                }
                // Os objetos de áudio precisam acabar antes do COM.
                drop(device);
            }
            Err(error) => {
                let _ = opened_tx.send(Err(error));
            }
        }
    });
    opened.recv().map_err(|_| "a thread de áudio parou")??;
    Ok(thread)
}

/// COM ligado nesta thread. Não pode ir para outra.
struct Com(PhantomData<*const ()>);

impl Com {
    fn new() -> Result<Self> {
        // SAFETY: cada sucesso é desfeito uma vez, em `drop`, na mesma thread.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        Ok(Self(PhantomData))
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: desfaz a inicialização feita em `new`.
        unsafe { CoUninitialize() };
    }
}

/// Prioridade de áudio profissional do Windows para a thread atual.
struct Priority(Option<HANDLE>);

impl Priority {
    fn raise() -> Self {
        let mut task = 0;
        // SAFETY: o texto é estático e `task` vive durante a chamada.
        // Sem a prioridade, o áudio ainda funciona.
        Self(unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &raw mut task) }.ok())
    }
}

impl Drop for Priority {
    fn drop(&mut self) {
        if let Some(handle) = self.0 {
            // SAFETY: o identificador veio de `raise`, nesta mesma thread.
            let _ = unsafe { AvRevertMmThreadCharacteristics(handle) };
        }
    }
}

/// Formato do motor de áudio, alocado pelo Windows.
struct MixFormat(*mut WAVEFORMATEX);

impl MixFormat {
    fn channels(&self) -> usize {
        // SAFETY: o ponteiro é válido até `drop`. A leitura copia o campo.
        usize::from(unsafe { (*self.0).nChannels })
    }

    fn is_supported(&self) -> bool {
        // SAFETY: a estrutura estendida só é lida quando o próprio formato diz que ela existe.
        unsafe {
            let format = self.0.read_unaligned();
            let is_float = match u32::from(format.wFormatTag) {
                WAVE_FORMAT_IEEE_FLOAT => true,
                WAVE_FORMAT_EXTENSIBLE => {
                    let extended = self.0.cast::<WAVEFORMATEXTENSIBLE>().read_unaligned();
                    let subformat = extended.SubFormat;
                    subformat == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
                }
                _ => false,
            };
            is_float && format.wBitsPerSample == 32 && format.nSamplesPerSec == SAMPLE_RATE
        }
    }
}

impl Drop for MixFormat {
    fn drop(&mut self) {
        // SAFETY: memória devolvida por `GetMixFormat`, liberada uma vez.
        unsafe { CoTaskMemFree(Some(self.0.cast_const().cast())) };
    }
}

/// Dispositivo escolhido, ainda sem áudio aberto.
struct Client {
    client: IAudioClient3,
    format: MixFormat,
    periods: Periods,
}

impl Client {
    fn open(flow: EDataFlow) -> Result<Self> {
        // SAFETY: COM está ligado nesta thread. Os ponteiros vivem durante as chamadas.
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = devices.GetDefaultAudioEndpoint(flow, eConsole)?;
            let client: IAudioClient3 = device.Activate(CLSCTX_ALL, None)?;
            let format = MixFormat(client.GetMixFormat()?);
            if !format.is_supported() {
                return Err("o protótipo só aceita áudio em 48 kHz e ponto flutuante".into());
            }
            let mut periods = Periods::default();
            let (mut step, mut max) = (0, 0);
            client.GetSharedModeEnginePeriod(
                format.0,
                &raw mut periods.default,
                &raw mut step,
                &raw mut periods.min,
                &raw mut max,
            )?;
            Ok(Self { client, format, periods })
        }
    }
}

/// Dispositivo pronto para começar.
struct Device {
    client: IAudioClient3,
    channels: usize,
    period: u32,
    event: OwnedHandle,
    health: Arc<Health>,
}

impl Device {
    fn open(flow: EDataFlow, health: &Arc<Health>) -> Result<Self> {
        let Client { client, format, periods } = Client::open(flow)?;
        // SAFETY: formato e evento vivem durante as chamadas. O evento é só nosso.
        let event = unsafe {
            client.InitializeSharedAudioStream(
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                periods.min,
                format.0,
                None,
            )?;
            let event = CreateEventW(None, false, false, PCWSTR::null())?;
            let event = OwnedHandle::from_raw_handle(event.0);
            client.SetEventHandle(HANDLE(event.as_raw_handle()))?;
            event
        };
        let channels = format.channels();
        Ok(Self { client, channels, period: periods.min, event, health: health.clone() })
    }

    /// Espera o próximo período do Windows.
    fn wait(&self) -> Result<()> {
        // SAFETY: o evento vive tanto quanto `self`.
        let result = unsafe { WaitForSingleObject(HANDLE(self.event.as_raw_handle()), TIMEOUT_MS) };
        if result == WAIT_OBJECT_0 {
            Ok(())
        } else {
            Err("o dispositivo parou de responder".into())
        }
    }
}

fn play(
    device: &Device,
    mut on_output: OnOutput,
    periods: u32,
    running: &AtomicBool,
) -> Result<()> {
    let client = &device.client;
    // SAFETY: serviços pedidos ao cliente já inicializado.
    let (render, clock, frequency, latency, capacity) = unsafe {
        let clock: IAudioClock = client.GetService()?;
        let frequency = clock.GetFrequency()?;
        let latency = u64::try_from(client.GetStreamLatency()?).unwrap_or(0) * 100;
        let render: IAudioRenderClient = client.GetService()?;
        (render, clock, frequency, latency, client.GetBufferSize()?)
    };
    let mut target = (device.period * periods).min(capacity);
    let mut written = 0_u64;
    let mut previous: Option<ClockReading> = None;
    let mut write = || -> Result<()> {
        // SAFETY: consultas sem ponteiros guardados. `position` e `qpc` vivem na chamada.
        let (padding, position, qpc) = unsafe {
            let (mut position, mut qpc) = (0, 0);
            clock.GetPosition(&raw mut position, Some(&raw mut qpc))?;
            (client.GetCurrentPadding()?, position, qpc)
        };
        let reading = ClockReading { now: qpc * 100, played: ticks_to_nanos(position, frequency) };
        if previous.replace(reading).is_some_and(|previous| reading.stalled_since(previous)) {
            device.health.glitch();
            target = grown(target, device.period, capacity);
        }
        let frames = target.saturating_sub(padding);
        if frames == 0 {
            return Ok(());
        }
        let queued = samples_to_nanos_u64(written).saturating_sub(reading.played);
        let timing = Timing { now: reading.now, at: reading.now + queued + latency };
        // SAFETY: o Windows entrega `frames` quadros de `channels` amostras `f32`, alinhados.
        // São zerados antes de virar `&mut [f32]` e devolvidos antes da próxima chamada.
        unsafe {
            let len = frames as usize * device.channels;
            let data = render.GetBuffer(frames)?.cast::<f32>();
            ptr::write_bytes(data, 0, len);
            on_output(std::slice::from_raw_parts_mut(data, len), device.channels, timing);
            render.ReleaseBuffer(frames, 0)?;
        }
        written += u64::from(frames);
        Ok(())
    };
    write()?;
    // SAFETY: o cliente está inicializado e com o evento definido.
    unsafe { client.Start()? };
    while running.load(Ordering::Relaxed) {
        device.wait()?;
        write()?;
    }
    // SAFETY: encerra o que `Start` começou.
    unsafe { client.Stop()? };
    Ok(())
}

/// Depois de uma interrupção, guarda um período a mais, até quatro.
fn grown(target: u32, period: u32, capacity: u32) -> u32 {
    (target + period).min(period * 4).min(capacity).max(target)
}

/// Diferença entre os relógios que indica silêncio forçado, e não arredondamento.
const STALL_NANOS: u64 = 1_000_000;

/// Relógio do computador e quanto áudio o dispositivo já tocou, lidos juntos.
#[derive(Debug, Clone, Copy)]
struct ClockReading {
    now: u64,
    played: u64,
}

impl ClockReading {
    /// O tempo andou e o áudio não: faltaram amostras na saída.
    fn stalled_since(self, previous: Self) -> bool {
        // Antes da primeira amostra o dispositivo ainda está partindo.
        previous.played > 0
            && self.now.saturating_sub(previous.now)
                > self.played.saturating_sub(previous.played) + STALL_NANOS
    }
}

fn ticks_to_nanos(ticks: u64, frequency: u64) -> u64 {
    let nanos = u128::from(ticks) * 1_000_000_000 / u128::from(frequency.max(1));
    u64::try_from(nanos).unwrap_or(u64::MAX)
}

fn samples_to_nanos_u64(samples: u64) -> u64 {
    ticks_to_nanos(samples, u64::from(SAMPLE_RATE))
}

fn record(device: &Device, mut on_input: OnInput, running: &AtomicBool) -> Result<()> {
    // SAFETY: serviços pedidos ao cliente já inicializado e com o evento definido.
    let (capture, clock) = unsafe {
        let capture: IAudioCaptureClient = device.client.GetService()?;
        let clock: IAudioClock = device.client.GetService()?;
        device.client.Start()?;
        (capture, clock)
    };
    let mut silence = Vec::new();
    while running.load(Ordering::Relaxed) {
        device.wait()?;
        // SAFETY: cada pacote é lido entre `GetBuffer` e `ReleaseBuffer`, com o tamanho dado.
        // Um pacote marcado como silencioso pode ter lixo, por isso não é lido.
        unsafe {
            while capture.GetNextPacketSize()? > 0 {
                let mut data = ptr::null_mut();
                let (mut frames, mut flags, mut position, mut captured) = (0, 0, 0, 0);
                capture.GetBuffer(
                    &raw mut data,
                    &raw mut frames,
                    &raw mut flags,
                    Some(&raw mut position),
                    Some(&raw mut captured),
                )?;
                if frames == 0 {
                    break;
                }
                let has = |flag: i32| flags & flag.cast_unsigned() != 0;
                // No primeiro pacote este aviso não significa nada.
                if position != 0 && has(AUDCLNT_BUFFERFLAGS_DATA_DISCONTINUITY.0) {
                    device.health.glitch();
                }
                let (mut played, mut now) = (0, 0);
                clock.GetPosition(&raw mut played, Some(&raw mut now))?;
                let timing = Timing { now: now * 100, at: captured * 100 };
                let len = frames as usize * device.channels;
                if has(AUDCLNT_BUFFERFLAGS_SILENT.0) {
                    silence.resize(len, 0.0);
                    on_input(&silence, device.channels, timing);
                } else {
                    let samples = std::slice::from_raw_parts(data.cast::<f32>(), len);
                    on_input(samples, device.channels, timing);
                }
                capture.ReleaseBuffer(frames)?;
            }
        }
    }
    // SAFETY: encerra o que `Start` começou.
    unsafe { device.client.Stop()? };
    Ok(())
}

/// Amostras em milissegundos, para mostrar.
pub fn period_ms(samples: u32) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    let nanos = samples_to_nanos(samples as usize) as f64;
    nanos / 1e6
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_ticks_become_time() {
        assert_eq!(ticks_to_nanos(480 * 8, 48_000 * 8), 10_000_000);
        assert_eq!(samples_to_nanos_u64(480), 10_000_000);
    }

    #[test]
    fn queue_grows_within_limits() {
        assert_eq!(grown(336, 336, 2_000), 672);
        assert_eq!(grown(1_344, 336, 2_000), 1_344);
        assert_eq!(grown(672, 336, 700), 700);
        assert_eq!(grown(2_688, 336, 4_000), 2_688);
    }

    #[test]
    fn stall_needs_time_without_audio() {
        let start = ClockReading { now: 100_000_000, played: 50_000_000 };
        let steady = ClockReading { now: 107_000_000, played: 57_000_000 };
        let stalled = ClockReading { now: 107_000_000, played: 53_000_000 };
        assert!(!steady.stalled_since(start));
        assert!(stalled.stalled_since(start));
        let starting = ClockReading { now: 100_000_000, played: 0 };
        assert!(!stalled.stalled_since(starting));
    }
}
