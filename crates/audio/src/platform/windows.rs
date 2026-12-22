//! WASAPI compartilhado em períodos curtos (`IAudioClient3`).
//!
//! Não toma o aparelho só para si: o jogo e a música continuam tocando.
//! Todo o código `unsafe` do áudio fica aqui.
#![allow(unsafe_code)]

use std::marker::PhantomData;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows::Win32::Media::Multimedia::{KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize, STGM_READ,
};
use windows::Win32::System::Threading::{
    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW,
    WaitForSingleObject,
};
use windows::core::{HSTRING, Interface, PCWSTR, w};

use super::{Device, Flow, OnInput, OnOutput};
use crate::Result;
use crate::block::SAMPLE_RATE;

/// Sem sinal por este tempo, o dispositivo parou.
const TIMEOUT_MS: u32 = 1000;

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

pub fn record(device: Option<&str>, on_input: OnInput) -> Result<Stream> {
    spawn(Flow::Input, device, move |device, running| capture(device, on_input, running))
}

/// `periods` é quanto áudio fica pronto à frente. Mais evita falhas, menos evita atraso.
pub fn play(device: Option<&str>, periods: u32, on_output: OnOutput) -> Result<Stream> {
    spawn(Flow::Output, device, move |device, running| render(device, on_output, periods, running))
}

/// Aparelhos ligados agora.
pub fn devices(flow: Flow) -> Result<Vec<Device>> {
    with_com(move || {
        // SAFETY: COM está ligado nesta thread. Os objetos são usados só aqui.
        unsafe {
            let all = enumerator()?.EnumAudioEndpoints(data_flow(flow), DEVICE_STATE_ACTIVE)?;
            let mut found = Vec::new();
            for index in 0..all.GetCount()? {
                let device = all.Item(index)?;
                let properties = device.OpenPropertyStore(STGM_READ)?;
                let name = properties.GetValue(&PKEY_Device_FriendlyName)?.to_string();
                found.push(Device { id: id(&device)?, name });
            }
            Ok(found)
        }
    })
}

pub fn default_device(flow: Flow) -> Option<String> {
    // SAFETY: COM está ligado nesta thread.
    with_com(move || unsafe {
        id(&enumerator()?.GetDefaultAudioEndpoint(data_flow(flow), eConsole)?)
    })
    .ok()
}

pub fn exists(device: &str) -> bool {
    let device = HSTRING::from(device);
    // SAFETY: COM está ligado nesta thread e o texto vive durante a chamada.
    with_com(move || unsafe {
        Ok(enumerator()?.GetDevice(&device)?.GetState()? == DEVICE_STATE_ACTIVE)
    })
    .unwrap_or(false)
}

/// Roda em uma thread própria: a de quem chama pode usar outro modo de COM.
fn with_com<T: Send + 'static>(run: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    let job = thread::spawn(move || {
        let _com = Com::new()?;
        run()
    });
    job.join().map_err(|_| "a consulta de áudio parou")?
}

unsafe fn enumerator() -> windows::core::Result<IMMDeviceEnumerator> {
    // SAFETY: quem chama já ligou o COM.
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

const fn data_flow(flow: Flow) -> EDataFlow {
    match flow {
        Flow::Input => eCapture,
        Flow::Output => eRender,
    }
}

unsafe fn id(device: &IMMDevice) -> Result<String> {
    // SAFETY: o texto devolvido é nosso, e é liberado depois de copiado.
    unsafe {
        let text = device.GetId()?;
        let copy = text.to_string();
        CoTaskMemFree(Some(text.0.cast_const().cast()));
        Ok(copy?)
    }
}

/// Períodos do motor de áudio, em amostras.
#[derive(Debug, Clone, Copy, Default)]
struct Periods {
    default: u32,
    min: u32,
}

/// Abre o dispositivo na thread que vai usá-lo e espera o resultado da abertura.
fn spawn(
    flow: Flow,
    device: Option<&str>,
    run: impl FnOnce(&Open, &AtomicBool) -> Result<()> + Send + 'static,
) -> Result<Stream> {
    let wanted = device.map(HSTRING::from);
    launch(move || Open::new(flow, wanted.as_ref()), run)
}

/// Abre e usa o som em uma thread própria, com prioridade de áudio.
pub(super) fn launch(
    open: impl FnOnce() -> Result<Open> + Send + 'static,
    run: impl FnOnce(&Open, &AtomicBool) -> Result<()> + Send + 'static,
) -> Result<Stream> {
    let (opened_tx, opened) = mpsc::channel();
    let running = Arc::new(AtomicBool::new(true));
    let failed = Arc::new(AtomicBool::new(false));
    let (active, failure) = (running.clone(), failed.clone());
    let thread = thread::spawn(move || {
        let opened = Com::new().and_then(|com| open().map(|device| (com, device)));
        match opened {
            Ok((_com, device)) => {
                let _ = opened_tx.send(Ok(device.id.clone()));
                let _priority = Priority::raise();
                if run(&device, &active).is_err() {
                    failure.store(true, Ordering::Relaxed);
                }
                // Os objetos de áudio precisam acabar antes do COM.
                drop(device);
            }
            Err(error) => {
                let _ = opened_tx.send(Err(error));
            }
        }
    });
    let device = opened.recv().map_err(|_| "a thread de áudio parou")??;
    Ok(Stream { device, running, failed, thread: Some(thread) })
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

/// Aparelho pronto para começar.
pub(super) struct Open {
    pub id: String,
    pub client: IAudioClient,
    pub channels: usize,
    pub period: u32,
    pub event: OwnedHandle,
}

/// Toma posse de um identificador recém-criado.
pub(super) unsafe fn owned(handle: HANDLE) -> OwnedHandle {
    // SAFETY: quem chama garante que é o único dono.
    unsafe { OwnedHandle::from_raw_handle(handle.0) }
}

impl Open {
    fn new(flow: Flow, wanted: Option<&HSTRING>) -> Result<Self> {
        // SAFETY: COM está ligado nesta thread. Formato e evento vivem durante as chamadas.
        unsafe {
            let devices = enumerator()?;
            let device = match wanted {
                Some(wanted) => devices.GetDevice(wanted)?,
                None => devices.GetDefaultAudioEndpoint(data_flow(flow), eConsole)?,
            };
            let client: IAudioClient3 = device.Activate(CLSCTX_ALL, None)?;
            let format = MixFormat(client.GetMixFormat()?);
            let (channels, period) = if format.is_supported() {
                (format.channels(), short_period(&client, &format)?)
            } else {
                (CONVERTED_CHANNELS, converted(&client)?)
            };
            let event = owned(CreateEventW(None, false, false, PCWSTR::null())?);
            client.SetEventHandle(HANDLE(event.as_raw_handle()))?;
            Ok(Self { id: id(&device)?, client: client.cast()?, channels, period, event })
        }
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

/// Abre no menor período que o aparelho aceita.
unsafe fn short_period(client: &IAudioClient3, format: &MixFormat) -> Result<u32> {
    let mut periods = Periods::default();
    let (mut step, mut max) = (0, 0);
    // SAFETY: os ponteiros são de variáveis locais, e o formato vive durante as chamadas.
    unsafe {
        client.GetSharedModeEnginePeriod(
            format.0,
            &raw mut periods.default,
            &raw mut step,
            &raw mut periods.min,
            &raw mut max,
        )?;
        let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
        // Alguns aparelhos anunciam um período curto e depois o recusam.
        client.InitializeSharedAudioStream(flags, periods.min, format.0, None).or_else(|_| {
            periods.min = periods.default;
            client.InitializeSharedAudioStream(flags, periods.default, format.0, None)
        })?;
    }
    Ok(periods.min)
}

pub(super) const CONVERTED_CHANNELS: usize = 2;

/// Dois canais em 48 kHz, para o que o Windows converte por nós.
pub(super) const fn common_format() -> WAVEFORMATEX {
    let channels = CONVERTED_CHANNELS as u16;
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
        nChannels: channels,
        nSamplesPerSec: SAMPLE_RATE,
        nAvgBytesPerSec: SAMPLE_RATE * channels as u32 * 4,
        nBlockAlign: channels * 4,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}

/// Aparelho em outra frequência, como 44,1 kHz: o Windows converte, com um pouco mais de atraso.
unsafe fn converted(client: &IAudioClient) -> Result<u32> {
    let format = common_format();
    let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
        | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
        | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    let mut period = 0;
    // SAFETY: os ponteiros são de variáveis locais vivas durante as chamadas.
    unsafe {
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 0, 0, &raw const format, None)?;
        client.GetDevicePeriod(Some(&raw mut period), None)?;
    }
    // De unidades de 100 ns para amostras.
    Ok(u32::try_from(period * i64::from(SAMPLE_RATE) / 10_000_000)?.max(1))
}

fn render(
    device: &Open,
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
            target = grown(target, device.period, capacity);
        }
        let frames = target.saturating_sub(padding);
        if frames == 0 {
            return Ok(());
        }
        let queued = samples_to_nanos_u64(written).saturating_sub(reading.played);
        let at = reading.now + queued + latency;
        // SAFETY: o Windows entrega `frames` quadros de `channels` amostras `f32`, alinhados.
        // São zerados antes de virar `&mut [f32]` e devolvidos antes da próxima chamada.
        unsafe {
            let len = frames as usize * device.channels;
            let data = render.GetBuffer(frames)?.cast::<f32>();
            ptr::write_bytes(data, 0, len);
            on_output(std::slice::from_raw_parts_mut(data, len), device.channels, at);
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

pub(super) fn capture(device: &Open, mut on_input: OnInput, running: &AtomicBool) -> Result<()> {
    // SAFETY: serviços pedidos ao cliente já inicializado e com o evento definido.
    let capture = unsafe {
        let capture: IAudioCaptureClient = device.client.GetService()?;
        device.client.Start()?;
        capture
    };
    let mut silence = Vec::new();
    while running.load(Ordering::Relaxed) {
        device.wait()?;
        // SAFETY: cada pacote é lido entre `GetBuffer` e `ReleaseBuffer`, com o tamanho dado.
        // Um pacote marcado como silencioso pode ter lixo, por isso não é lido.
        unsafe {
            while capture.GetNextPacketSize()? > 0 {
                let mut data = ptr::null_mut();
                let (mut frames, mut flags, mut captured) = (0, 0, 0);
                capture.GetBuffer(
                    &raw mut data,
                    &raw mut frames,
                    &raw mut flags,
                    None,
                    Some(&raw mut captured),
                )?;
                if frames == 0 {
                    break;
                }
                let at = captured * 100;
                let len = frames as usize * device.channels;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0.cast_unsigned() != 0 {
                    silence.resize(len, 0.0);
                    on_input(&silence, device.channels, at);
                } else {
                    let samples = std::slice::from_raw_parts(data.cast::<f32>(), len);
                    on_input(samples, device.channels, at);
                }
                capture.ReleaseBuffer(frames)?;
            }
        }
    }
    // SAFETY: encerra o que `Start` começou.
    unsafe { device.client.Stop()? };
    Ok(())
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

    /// Precisa de um aparelho de som. Rodar com `--ignored`.
    #[test]
    #[ignore = "abre a saída de som deste computador"]
    fn windows_converts_other_rates() {
        let _com = Com::new().unwrap();
        // SAFETY: COM ligado nesta thread, objetos usados só aqui.
        unsafe {
            let device = enumerator().unwrap().GetDefaultAudioEndpoint(eRender, eConsole).unwrap();
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None).unwrap();
            let period = converted(&client).unwrap();
            assert!((100..=2_400).contains(&period), "{period}");
        }
    }
}
