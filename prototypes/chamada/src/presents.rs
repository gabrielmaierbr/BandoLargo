//! Conta os quadros que cada programa entrega ao Windows, pelo registro de eventos do sistema.
//!
//! Serve para DirectX, OpenGL e Vulkan, sem tocar no jogo. O Windows só libera esse registro
//! para administradores.
#![allow(unsafe_code)]

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Diagnostics::Etw::*;
use windows::core::{GUID, PCWSTR, PWSTR, w};

use crate::clock;

const SESSION: PCWSTR = w!("BandoLargo-quadros");
const SESSION_LEN: usize = 18;
/// O registro usa o contador de desempenho, o mesmo relógio da chamada.
const PERFORMANCE_COUNTER: u32 = 1;
/// O Windows entrega os registros em blocos, com atraso variável.
const CHECK_EVERY: Duration = Duration::from_millis(50);
/// Sem nenhum quadro novo por este tempo, o jogo parou de desenhar.
const DELIVERY_LIMIT: Duration = Duration::from_secs(3);

const DXGI: GUID = GUID::from_u128(0xca11c036_0102_4a2d_a6ad_f03cfed5d3c9);
const D3D9: GUID = GUID::from_u128(0x783aca0a_790e_4d7f_8451_aa850511c6b9);
const KERNEL: GUID = GUID::from_u128(0x802ec45a_1e99_4b83_9920_87c98277ba9d);
/// Cada fonte e o grupo de eventos que traz os quadros.
const PROVIDERS: [(GUID, u64); 3] = [(DXGI, 0x2), (D3D9, 0x2), (KERNEL, 0x800_0000)];
/// O programa só perguntou se poderia entregar um quadro.
const ONLY_A_TEST: u32 = 1;

/// Por onde os quadros foram contados.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    /// DirectX 9 a 12. O número identifica a imagem da janela.
    Directx(u64),
    /// OpenGL, Vulkan e o que não passa pelo DirectX.
    Kernel,
}

type Frames = HashMap<(u32, Source), Vec<u64>>;

#[derive(Default)]
struct Log(Mutex<Frames>);

impl Log {
    fn frames(&self) -> std::sync::MutexGuard<'_, Frames> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Identifica um evento de quadro. `None` para todos os outros.
fn source(provider: GUID, id: u16, data: &[u8]) -> Option<Source> {
    if provider == KERNEL {
        return (id == 184).then_some(Source::Kernel);
    }
    let is_frame = (provider == DXGI && matches!(id, 42 | 55)) || (provider == D3D9 && id == 1);
    let chain = u64::from_ne_bytes(data.get(..8)?.try_into().ok()?);
    let flags = u32::from_ne_bytes(data.get(8..12)?.try_into().ok()?);
    let is_test = provider == DXGI && flags & ONLY_A_TEST != 0;
    (is_frame && !is_test).then_some(Source::Directx(chain))
}

/// Escolhe a contagem do jogo entre as várias que um mesmo processo pode ter.
///
/// O DirectX descreve melhor o quadro. O núcleo só vale quando conta bem mais, sinal de que
/// o jogo usa OpenGL ou Vulkan e o DirectX é de um painel por cima.
fn choose(frames: &Frames, process: u32) -> Option<(Source, &Vec<u64>)> {
    let of_process = || frames.iter().filter(|((owner, _), _)| *owner == process);
    let directx = of_process()
        .filter(|((_, source), _)| *source != Source::Kernel)
        .max_by_key(|(_, times)| times.len());
    let kernel = of_process().find(|((_, source), _)| *source == Source::Kernel);
    let count = |group: Option<(_, &Vec<u64>)>| group.map_or(0, |(_, times)| times.len());
    let best = if count(kernel) > 2 * count(directx) { kernel } else { directx };
    best.map(|((_, source), times)| (*source, times))
}

unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
    // SAFETY: o Windows entrega um registro válido durante a chamada. `UserContext` é o `Log`
    // passado em `listen`, que vive até `ProcessTrace` voltar.
    let (record, log) = unsafe {
        let Some(record) = record.as_ref() else { return };
        let Some(log) = record.UserContext.cast::<Log>().as_ref() else { return };
        (record, log)
    };
    let data = if record.UserData.is_null() {
        &[]
    } else {
        // SAFETY: `UserData` tem `UserDataLength` bytes legíveis durante a chamada.
        unsafe {
            std::slice::from_raw_parts(record.UserData.cast::<u8>(), record.UserDataLength.into())
        }
    };
    let header = &record.EventHeader;
    if let Some(source) = source(header.ProviderId, header.EventDescriptor.Id, data) {
        let at = clock::from_ticks(header.TimeStamp);
        log.frames().entry((header.ProcessId, source)).or_default().push(at);
    }
}

/// Propriedades seguidas do espaço para o nome, como o Windows pede.
#[repr(C)]
struct Properties {
    head: EVENT_TRACE_PROPERTIES,
    name: [u16; SESSION_LEN + 1],
}

impl Properties {
    fn new() -> Self {
        let mut head = EVENT_TRACE_PROPERTIES::default();
        head.Wnode.BufferSize = size_of::<Self>().try_into().unwrap_or(0);
        head.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        head.Wnode.ClientContext = PERFORMANCE_COUNTER;
        head.BufferSize = 256;
        head.MinimumBuffers = 32;
        head.MaximumBuffers = 128;
        head.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        head.FlushTimer = 1;
        head.LoggerNameOffset = std::mem::offset_of!(Self, name).try_into().unwrap_or(0);
        Self { head, name: [0; SESSION_LEN + 1] }
    }
}

fn control(code: EVENT_TRACE_CONTROL) -> (WIN32_ERROR, Properties) {
    let mut properties = Properties::new();
    // SAFETY: as propriedades vivem durante a chamada e informam o próprio tamanho.
    let result = unsafe {
        ControlTraceW(CONTROLTRACE_HANDLE::default(), SESSION, (&raw mut properties).cast(), code)
    };
    (result, properties)
}

#[derive(Debug)]
pub enum Refusal {
    /// Falta abrir o programa como administrador.
    NeedsAdministrator,
    Failed(String),
}

impl Refusal {
    fn from(step: &str, code: WIN32_ERROR) -> Self {
        if code == ERROR_ACCESS_DENIED {
            Self::NeedsAdministrator
        } else {
            Self::Failed(format!("{step}: {}", code.to_hresult().message()))
        }
    }
}

/// Fecha a sessão que um teste interrompido deixaria aberta no Windows.
pub fn close() {
    let _ = control(EVENT_TRACE_CONTROL_STOP);
}

/// Contagem em andamento. Termina ao ser descartada.
pub struct Presents {
    log: Arc<Log>,
    thread: Option<JoinHandle<()>>,
}

impl Presents {
    pub fn start() -> Result<Self, Refusal> {
        // Uma execução derrubada pode ter deixado a sessão aberta.
        close();
        let mut session = CONTROLTRACE_HANDLE::default();
        let mut properties = Properties::new();
        // SAFETY: os ponteiros são de variáveis locais vivas durante a chamada.
        let code = unsafe { StartTraceW(&raw mut session, SESSION, (&raw mut properties).cast()) };
        if code != ERROR_SUCCESS {
            return Err(Refusal::from("abrir o registro", code));
        }
        // Daqui em diante, qualquer falha fecha a sessão ao descartar `presents`.
        let mut presents = Self { log: Arc::default(), thread: None };
        for (provider, keywords) in &PROVIDERS {
            // SAFETY: a sessão está aberta e o identificador vive durante a chamada.
            let code = unsafe {
                EnableTraceEx2(
                    session,
                    provider,
                    EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
                    // Zero traz só os eventos sem nível, que é o caso dos quadros.
                    u8::MAX,
                    *keywords,
                    0,
                    0,
                    None,
                )
            };
            if code != ERROR_SUCCESS {
                return Err(Refusal::from("ligar a contagem", code));
            }
        }
        let log = presents.log.clone();
        presents.thread = Some(thread::spawn(move || listen(&log)));
        Ok(presents)
    }

    /// Esquece o que já contou.
    pub fn clear(&self) {
        self.log.frames().clear();
    }

    /// Instantes dos quadros de um processo entre `from` e `until`, em ordem.
    ///
    /// Espera chegar um quadro posterior a `until`, prova de que os anteriores já chegaram.
    /// Sem isso, o fim do trecho se perde e parece queda de FPS.
    pub fn of(&self, process: u32, from: u64, until: u64) -> Option<(Source, Vec<u64>)> {
        let limit = Instant::now() + DELIVERY_LIMIT;
        loop {
            let _ = control(EVENT_TRACE_CONTROL_FLUSH);
            thread::sleep(CHECK_EVERY);
            let newest = choose(&self.log.frames(), process)
                .and_then(|(_, times)| times.iter().max().copied());
            if newest.is_some_and(|at| at > until) || Instant::now() > limit {
                break;
            }
        }
        // Cada núcleo do processador entrega a própria fila: uma rodada a mais alcança todas.
        let _ = control(EVENT_TRACE_CONTROL_FLUSH);
        thread::sleep(CHECK_EVERY);
        let frames = self.log.frames();
        let (source, times) = choose(&frames, process)?;
        let mut times: Vec<_> =
            times.iter().copied().filter(|at| (from..=until).contains(at)).collect();
        // Cada núcleo do processador tem a própria fila.
        times.sort_unstable();
        Some((source, times))
    }

    /// Eventos que o Windows descartou por falta de espaço. Acima de zero, a contagem é menor
    /// que a real.
    pub fn lost(&self) -> u32 {
        let (_, properties) = control(EVENT_TRACE_CONTROL_QUERY);
        properties.head.EventsLost + properties.head.RealTimeBuffersLost
    }
}

impl Drop for Presents {
    fn drop(&mut self) {
        close();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Recebe os eventos até a sessão fechar.
fn listen(log: &Log) {
    let mut name: Vec<u16> = "BandoLargo-quadros\0".encode_utf16().collect();
    let mut file = EVENT_TRACE_LOGFILEW {
        LoggerName: PWSTR(name.as_mut_ptr()),
        Context: std::ptr::from_ref(log).cast_mut().cast::<c_void>(),
        ..EVENT_TRACE_LOGFILEW::default()
    };
    file.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME
        | PROCESS_TRACE_MODE_EVENT_RECORD
        | PROCESS_TRACE_MODE_RAW_TIMESTAMP;
    file.Anonymous2.EventRecordCallback = Some(on_event);
    // SAFETY: `file`, `name` e `log` vivem até o fim da função, e `ProcessTrace` só volta quando
    // a sessão fecha.
    unsafe {
        let trace = OpenTraceW(&raw mut file);
        let _ = ProcessTrace(&[trace], None, None);
        let _ = CloseTrace(trace);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(chain: u64, flags: u32) -> Vec<u8> {
        [&chain.to_ne_bytes()[..], &flags.to_ne_bytes(), &[0; 12]].concat()
    }

    #[test]
    fn recognizes_only_real_frames() {
        assert_eq!(source(DXGI, 42, &data(7, 0)), Some(Source::Directx(7)));
        assert_eq!(source(DXGI, 55, &data(7, 512)), Some(Source::Directx(7)));
        assert_eq!(source(DXGI, 42, &data(7, ONLY_A_TEST)), None);
        assert_eq!(source(DXGI, 43, &data(7, 0)), None);
        assert_eq!(source(D3D9, 1, &data(9, 0)), Some(Source::Directx(9)));
        assert_eq!(source(DXGI, 42, &[0; 4]), None);
        assert_eq!(source(KERNEL, 184, &[]), Some(Source::Kernel));
        assert_eq!(source(KERNEL, 42, &data(7, 0)), None);
    }

    #[test]
    fn prefers_directx_unless_it_is_an_overlay() {
        let group = |source, count| ((1, source), vec![0; count]);
        let mut frames = Frames::from([
            group(Source::Directx(1), 100),
            group(Source::Directx(2), 10),
            group(Source::Kernel, 110),
        ]);
        frames.insert((2, Source::Kernel), vec![0; 999]);
        assert_eq!(choose(&frames, 1).unwrap().0, Source::Directx(1));
        frames.insert((1, Source::Kernel), vec![0; 300]);
        assert_eq!(choose(&frames, 1).unwrap().0, Source::Kernel);
        assert_eq!(choose(&frames, 2).unwrap().0, Source::Kernel);
        assert!(choose(&frames, 3).is_none());
    }

    #[test]
    fn session_name_has_the_declared_length() {
        // SAFETY: literal terminado em zero.
        assert_eq!(unsafe { SESSION.as_wide() }.len(), SESSION_LEN);
    }
}
