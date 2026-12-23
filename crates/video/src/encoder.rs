//! Codificador da placa de vídeo.
//!
//! O Media Foundation atende AMD, NVIDIA e Intel. Em H.264, a NVIDIA vai pelo caminho direto.
#![allow(unsafe_code)]

use std::collections::VecDeque;
use std::mem::ManuallyDrop;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::{IDXGIAdapter, IDXGIDevice};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::Variant::VARIANT;
use windows::core::{GUID, Interface, PWSTR};

use crate::nvenc::Nvenc;
use crate::pace::Beat;
use crate::software::Software;
use crate::{Codec, Result};

/// Quanto esperar pela primeira imagem codificada.
const PATIENCE: Duration = Duration::from_secs(3);

/// Nos testes, finge que a placa falha nesta etapa, como as antigas. `BANDO_FAULT` diz quais.
pub fn fault(step: &str) -> windows::core::Result<()> {
    let is_on = cfg!(debug_assertions)
        && std::env::var("BANDO_FAULT").is_ok_and(|steps| steps.split(',').any(|it| it == step));
    if is_on { Err(E_FAIL.into()) } else { Ok(()) }
}

/// Unidade de tempo do Media Foundation: 100 ns.
const TICKS_PER_SECOND: i64 = 10_000_000;

/// Imagem em NV12.
pub enum Picture {
    Card(ID3D11Texture2D),
    Memory(Vec<u8>),
}

impl Picture {
    fn on_card(&self) -> Result<&ID3D11Texture2D> {
        match self {
            Self::Card(texture) => Ok(texture),
            Self::Memory(_) => Err("a imagem não está na placa".into()),
        }
    }
}

/// Quadro pronto para codificar.
pub struct Frame {
    pub picture: Picture,
    pub arrived: Instant,
}

pub enum Message {
    Frame(Frame),
    /// Quadro que só vale se nenhum outro chegar até o instante dado.
    Late(Frame, Instant),
    /// Novo teto, em bits por segundo.
    Bitrate(u32),
    /// O próximo quadro deve ser completo.
    Keyframe,
    /// Nada mudou há um tempo: manda a última de novo.
    Repeat,
    /// Não haverá mais quadros.
    End,
    Event(MF_EVENT_TYPE),
    Failed(Box<dyn std::error::Error + Send + Sync>),
}

#[derive(Clone, Copy)]
pub struct Settings {
    pub codec: Codec,
    pub size: (u32, u32),
    pub fps: u32,
    /// Teto, em bits por segundo.
    pub bitrate: u32,
}

/// Codificador e fila de eventos, livres para trocar de thread.
struct EventSource(IMFMediaEventGenerator);

// SAFETY: codificadores de placa são assíncronos, e o Media Foundation exige que eles aceitem
// chamadas de qualquer thread do apartamento livre, onde todas as nossas estão.
unsafe impl Send for EventSource {}

impl EventSource {
    fn forward(self, messages: &Sender<Message>) {
        loop {
            // SAFETY: espera bloqueante. Termina com erro quando o codificador é desligado.
            let kind = unsafe {
                self.0
                    .GetEvent(MEDIA_EVENT_GENERATOR_GET_EVENT_FLAGS(0))
                    .and_then(|event| event.GetType())
            };
            let message = match kind {
                Ok(kind) => Message::Event(MF_EVENT_TYPE(kind.cast_signed())),
                Err(error) if error.code() == MF_E_SHUTDOWN => return,
                Err(error) => Message::Failed(at("codificar na placa")(error)),
            };
            let is_last = matches!(message, Message::Failed(_));
            if messages.send(message).is_err() || is_last {
                return;
            }
        }
    }
}

/// Codificador aberto, pelo caminho que esta placa aceitou.
pub enum Encoder {
    Nvidia(Box<Nvenc>),
    Windows(Box<Transform>),
    /// Só o processador.
    Software(Box<Software>),
}

/// Identificador da NVIDIA no barramento da placa.
const NVIDIA: u32 = 0x10DE;

/// Codificador que entrega cada quadro antes de aceitar o próximo.
trait Direct {
    fn encode(&mut self, picture: &Picture) -> Result<Vec<u8>>;
    fn request_keyframe(&mut self);
    fn set_bitrate(&mut self, bitrate: u32) -> Result<()>;
}

impl Direct for Nvenc {
    fn encode(&mut self, picture: &Picture) -> Result<Vec<u8>> {
        fault("codificar")?;
        Ok(Self::encode(self, picture.on_card()?)?.0)
    }

    fn request_keyframe(&mut self) {
        Self::request_keyframe(self);
    }

    fn set_bitrate(&mut self, bitrate: u32) -> Result<()> {
        Self::set_bitrate(self, bitrate)
    }
}

impl Direct for Software {
    fn encode(&mut self, picture: &Picture) -> Result<Vec<u8>> {
        Self::encode(self, picture)
    }

    fn request_keyframe(&mut self) {
        Self::request_keyframe(self);
    }

    fn set_bitrate(&mut self, bitrate: u32) -> Result<()> {
        Self::set_bitrate(self, bitrate);
        Ok(())
    }
}

/// Liga o Media Foundation nesta thread. O programa o mantém até fechar.
pub(crate) fn start_media_foundation() -> Result<()> {
    // SAFETY: inicializações contadas pelo sistema.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_LITE)?;
    }
    Ok(())
}

impl Encoder {
    /// Sem usar a placa para codificar. Sem `device`, nem para ler a imagem.
    pub fn software(device: Option<&ID3D11Device>, settings: &Settings) -> Result<Self> {
        Ok(Self::Software(Box::new(Software::new(device, settings)?)))
    }

    pub fn new(device: &ID3D11Device, settings: Settings) -> Result<Self> {
        // SAFETY: só consulta a descrição da placa.
        let vendor = unsafe { device.cast::<IDXGIDevice>()?.GetAdapter()?.GetDesc()?.VendorId };
        if vendor != NVIDIA || settings.codec != Codec::H264 {
            return Ok(Self::Windows(Box::new(Transform::new(device, settings)?)));
        }
        let direct = match Nvenc::new(device, &settings) {
            Ok(encoder) => return Ok(Self::Nvidia(Box::new(encoder))),
            Err(error) => error,
        };
        match Transform::new(device, settings) {
            Ok(encoder) => Ok(Self::Windows(Box::new(encoder))),
            Err(generic) => Err(format!("{direct}; pelo Windows: {generic}").into()),
        }
    }

    /// Codifica até receber [`Message::End`]. `messages` também recebe os eventos da placa.
    pub fn run(
        self,
        messages: &Receiver<Message>,
        events: Sender<Message>,
        returns: &Sender<Picture>,
        on_output: &mut dyn FnMut(Output) -> Result<()>,
    ) -> Result<()> {
        let inbox = Inbox { beat: Beat::default(), messages, returns, late: None, closed: false };
        match self {
            Self::Nvidia(encoder) => run_direct(*encoder, inbox, on_output),
            Self::Software(encoder) => run_direct(*encoder, inbox, on_output),
            Self::Windows(encoder) => encoder.run(inbox, events, on_output),
        }
    }
}

/// Mensagens já filtradas: resolve os quadros atrasados e ignora os que chegam depois do fim.
struct Inbox<'a> {
    beat: Beat,
    messages: &'a Receiver<Message>,
    returns: &'a Sender<Picture>,
    late: Option<(Frame, Instant)>,
    /// Depois do fim, a captura ainda pode mandar quadros. Os codificadores da Intel e da
    /// NVIDIA recusam a entrada enquanto encerram.
    closed: bool,
}

impl Inbox<'_> {
    fn give_back(&self, picture: Picture) {
        let _ = self.returns.send(picture);
    }

    /// Nunca devolve [`Message::Late`].
    fn next(&mut self) -> Result<Message> {
        loop {
            let message = match &self.late {
                Some((_, until)) => {
                    let wait = until.saturating_duration_since(Instant::now());
                    match self.messages.recv_timeout(wait) {
                        Ok(message) => message,
                        Err(RecvTimeoutError::Timeout) => match self.late.take() {
                            // Segue pelo mesmo caminho das outras.
                            Some((frame, _)) => Message::Frame(frame),
                            None => continue,
                        },
                        Err(error) => return Err(error.into()),
                    }
                }
                None => match self.beat.at().filter(|_| !self.closed) {
                    None => self.messages.recv()?,
                    Some(at) => {
                        let wait = at.saturating_duration_since(Instant::now());
                        match self.messages.recv_timeout(wait) {
                            Ok(message) => message,
                            Err(RecvTimeoutError::Timeout) => {
                                self.beat.beaten(Instant::now());
                                return Ok(Message::Repeat);
                            }
                            Err(error) => return Err(error.into()),
                        }
                    }
                },
            };
            match message {
                Message::Frame(frame) | Message::Late(frame, _) if self.closed => {
                    self.give_back(frame.picture);
                }
                Message::Late(frame, until) => {
                    if let Some((old, _)) = self.late.replace((frame, until)) {
                        self.give_back(old.picture);
                    }
                }
                message => {
                    self.closed |= matches!(message, Message::End);
                    if matches!(message, Message::Frame(_)) {
                        self.beat.moved(Instant::now());
                    }
                    if matches!(message, Message::Frame(_) | Message::End)
                        && let Some((old, _)) = self.late.take()
                    {
                        self.give_back(old.picture);
                    }
                    return Ok(message);
                }
            }
        }
    }
}

/// Cada quadro sai antes de o próximo entrar. Nada fica preso.
fn run_direct(
    mut encoder: impl Direct,
    mut inbox: Inbox,
    on_output: &mut dyn FnMut(Output) -> Result<()>,
) -> Result<()> {
    let mut last: Option<Picture> = None;
    loop {
        let frame = match inbox.next()? {
            Message::Frame(frame) => frame,
            message @ (Message::Keyframe | Message::Repeat) => {
                if matches!(message, Message::Keyframe) {
                    encoder.request_keyframe();
                }
                // Tela parada não gera quadro novo: repete o último.
                match last.take() {
                    Some(picture) => Frame { picture, arrived: Instant::now() },
                    None => continue,
                }
            }
            Message::Bitrate(bitrate) => {
                encoder.set_bitrate(bitrate)?;
                continue;
            }
            Message::End => return Ok(()),
            Message::Failed(error) => return Err(error),
            Message::Late(..) | Message::Event(_) => continue,
        };
        let data = encoder.encode(&frame.picture)?;
        if let Some(previous) = last.replace(frame.picture) {
            inbox.give_back(previous);
        }
        if !data.is_empty() {
            on_output(Output { data, arrived: frame.arrived })?;
        }
    }
}

/// Codificador do Media Foundation.
pub struct Transform {
    transform: IMFTransform,
    /// O codificador usa o gerente enquanto existir.
    _manager: IMFDXGIDeviceManager,
    settings: Settings,
}

impl Transform {
    fn new(device: &ID3D11Device, settings: Settings) -> Result<Self> {
        start_media_foundation()?;
        let (transform, name) = find_hardware(device, settings.codec)?;
        // SAFETY: chamadas na ordem exigida: liberar o modo assíncrono, ligar o dispositivo,
        // tipo de saída, tipo de entrada. Os ponteiros vivem durante cada chamada.
        let manager = unsafe {
            let attributes = transform.GetAttributes()?;
            attributes.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
            let (mut token, mut manager) = (0, None);
            MFCreateDXGIDeviceManager(&raw mut token, &raw mut manager)?;
            let manager = manager.ok_or("o Windows não criou o gerente de dispositivo")?;
            manager.ResetDevice(device, token)?;
            transform
                .ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize)
                .map_err(at("ligar a placa"))?;
            if wants_low_latency_flag(&name) {
                // Algumas placas leem o ajuste daqui, e não da interface de ajustes.
                let _ = attributes.SetUINT32(&MF_LOW_LATENCY, 1);
            }
            configure(&transform, &name, &settings);
            transform
                .SetOutputType(0, &output_type(&settings)?, 0)
                .map_err(at("definir a saída"))?;
            transform
                .SetInputType(0, &media_type(&settings, &MFVideoFormat_NV12)?, 0)
                .map_err(at("definir a entrada"))?;
            // Parte das placas só aceita os ajustes, ou volta ao padrão, depois dos formatos.
            configure(&transform, &name, &settings);
            manager
        };
        Ok(Self { transform, _manager: manager, settings })
    }

    fn run(
        self,
        inbox: Inbox,
        events: Sender<Message>,
        on_output: &mut dyn FnMut(Output) -> Result<()>,
    ) -> Result<()> {
        let source = EventSource(self.transform.cast()?);
        let forwarder = thread::spawn(move || source.forward(&events));
        let result = self.work(inbox, on_output);
        // Também depois de uma falha: o próximo codificador pode precisar desta vaga na placa.
        // SAFETY: desliga o codificador, o que também encerra a thread de eventos.
        let closed = unsafe { self.transform.cast::<IMFShutdown>()?.Shutdown() };
        if closed.is_ok() {
            forwarder.join().map_err(|_| "a thread de eventos parou")?;
        }
        result
    }

    fn work(
        &self,
        mut inbox: Inbox,
        on_output: &mut dyn FnMut(Output) -> Result<()>,
    ) -> Result<()> {
        // SAFETY: aviso de início, depois dos tipos definidos.
        unsafe {
            self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        }

        let mut waiting: VecDeque<Frame> = VecDeque::new();
        let mut encoding: VecDeque<Frame> = VecDeque::new();
        let mut last: Option<Picture> = None;
        let (mut requests, mut sent, mut ending) = (0, 0_i64, false);
        // Desde quando a placa deve a primeira imagem. Algumas aceitam tudo e não entregam nada.
        let (mut owed, mut has_worked): (Option<Instant>, bool) = (None, false);
        loop {
            if !has_worked && owed.is_some_and(|since| since.elapsed() > PATIENCE) {
                return Err("a placa não entregou nenhuma imagem".into());
            }
            match inbox.next()? {
                Message::Frame(frame) => {
                    owed.get_or_insert(frame.arrived);
                    waiting.push_back(frame);
                }
                Message::Bitrate(bitrate) => {
                    self.set(&CODECAPI_AVEncCommonMeanBitRate, bitrate);
                    self.set(&CODECAPI_AVEncCommonMaxBitRate, bitrate);
                }
                message @ (Message::Keyframe | Message::Repeat) => {
                    if matches!(message, Message::Keyframe) {
                        self.set(&CODECAPI_AVEncVideoForceKeyFrame, 1);
                    }
                    // Tela parada não gera quadro novo: repete o último.
                    if !inbox.closed
                        && waiting.is_empty()
                        && encoding.is_empty()
                        && let Some(picture) = last.take()
                    {
                        waiting.push_back(Frame { picture, arrived: Instant::now() });
                    }
                }
                Message::End => ending = true,
                Message::Failed(error) => return Err(error),
                Message::Event(kind) if kind == METransformNeedInput => requests += 1,
                Message::Event(kind) if kind == METransformHaveOutput => {
                    if fault("calar").is_err() {
                        continue;
                    }
                    let Some(data) = self.take_output()? else { continue };
                    has_worked = true;
                    let frame = encoding.pop_front().ok_or("saída sem quadro correspondente")?;
                    if let Some(previous) = last.replace(frame.picture) {
                        inbox.give_back(previous);
                    }
                    on_output(Output { data, arrived: frame.arrived })?;
                }
                Message::Event(kind) if kind == METransformDrainComplete => break,
                Message::Late(..) | Message::Event(_) => {}
            }
            while requests > 0
                && let Some(frame) = waiting.pop_front()
            {
                self.send(frame.picture.on_card()?, sent)?;
                encoding.push_back(frame);
                sent += 1;
                requests -= 1;
            }
            if ending && waiting.is_empty() {
                ending = false;
                // SAFETY: pede os quadros restantes. O fim chega como evento.
                unsafe {
                    self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0)?;
                    self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0)?;
                }
            }
        }
        Ok(())
    }

    /// Ajuste durante a transmissão. A placa pode recusar e continuar funcionando.
    fn set(&self, key: &GUID, value: u32) {
        if let Ok(api) = self.transform.cast::<ICodecAPI>() {
            // SAFETY: chave e valor vivem durante a chamada.
            let _ = unsafe { api.SetValue(key, &VARIANT::from(value)) };
        }
    }

    fn send(&self, texture: &ID3D11Texture2D, index: i64) -> Result<()> {
        let fps = i64::from(self.settings.fps);
        // SAFETY: a textura fica reservada em `encoding` até a saída correspondente.
        unsafe {
            let buffer = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, texture, 0, false)?;
            buffer.SetCurrentLength(buffer.GetMaxLength()?)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(index * TICKS_PER_SECOND / fps)?;
            sample.SetSampleDuration(TICKS_PER_SECOND / fps)?;
            fault("codificar")
                .and_then(|()| self.transform.ProcessInput(0, &sample, 0))
                .map_err(at("entregar a imagem à placa"))?;
        }
        Ok(())
    }

    /// `None` quando o codificador só avisou que mudou o formato de saída.
    fn take_output(&self) -> Result<Option<Vec<u8>>> {
        // SAFETY: o codificador de placa fornece a amostra. Ela sai de `ManuallyDrop` uma vez,
        // e a memória do pacote só é lida entre `Lock` e `Unlock`.
        unsafe {
            let mut buffers = [MFT_OUTPUT_DATA_BUFFER::default()];
            let mut status = 0;
            let result = self.transform.ProcessOutput(0, &mut buffers, &raw mut status);
            let [mut buffer] = buffers;
            let sample = ManuallyDrop::take(&mut buffer.pSample);
            ManuallyDrop::drop(&mut buffer.pEvents);
            if let Err(error) = result {
                if error.code() == MF_E_TRANSFORM_STREAM_CHANGE {
                    let kind = self.transform.GetOutputAvailableType(0, 0)?;
                    self.transform.SetOutputType(0, &kind, 0)?;
                    return Ok(None);
                }
                return Err(at("receber o vídeo da placa")(error));
            }
            let sample = sample.ok_or("o codificador não entregou a amostra")?;
            let packet = sample.ConvertToContiguousBuffer()?;
            let (mut data, mut len) = (std::ptr::null_mut(), 0);
            packet.Lock(&raw mut data, None, Some(&raw mut len))?;
            let bytes = std::slice::from_raw_parts(data, len as usize).to_vec();
            packet.Unlock()?;
            Ok(Some(bytes))
        }
    }
}

/// Quadro codificado, pronto para enviar.
pub struct Output {
    pub data: Vec<u8>,
    /// Quando o quadro original chegou.
    pub arrived: Instant,
}

pub(crate) const fn subtype(codec: Codec) -> GUID {
    match codec {
        Codec::H264 => MFVideoFormat_H264,
        Codec::Av1 => MFVideoFormat_AV1,
    }
}

/// Acrescenta ao erro o passo em que aconteceu.
pub fn at(
    step: &'static str,
) -> impl Fn(windows::core::Error) -> Box<dyn std::error::Error + Send + Sync> {
    move |error| format!("{step}: {error}").into()
}

/// Primeiro codificador da mesma placa que fez a captura.
fn find_hardware(device: &ID3D11Device, codec: Codec) -> Result<(IMFTransform, String)> {
    let output =
        MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: subtype(codec) };
    // SAFETY: a lista devolvida tem `count` posições. Cada item é tomado uma vez e a memória da
    // lista é liberada em seguida.
    unsafe {
        let adapter: IDXGIAdapter = device.cast::<IDXGIDevice>()?.GetAdapter()?;
        let luid = adapter.GetDesc()?.AdapterLuid;
        let mut attributes = None;
        MFCreateAttributes(&raw mut attributes, 1)?;
        let attributes = attributes.ok_or("o Windows não criou os atributos")?;
        let luid = (u64::from(luid.HighPart.cast_unsigned()) << 32) | u64::from(luid.LowPart);
        attributes.SetBlob(&MFT_ENUM_ADAPTER_LUID, &luid.to_le_bytes())?;
        let (mut list, mut count) = (std::ptr::null_mut(), 0);
        MFTEnum2(
            MFT_CATEGORY_VIDEO_ENCODER,
            MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER,
            None,
            Some(&raw const output),
            &attributes,
            &raw mut list,
            &raw mut count,
        )?;
        let found: Vec<IMFActivate> =
            (0..count as usize).filter_map(|index| list.add(index).read()).collect();
        CoTaskMemFree(Some(list.cast_const().cast()));
        let activate = found.first().ok_or("a placa não tem codificador para este formato")?;
        let (mut text, mut len) = (PWSTR::null(), 0);
        activate.GetAllocatedString(&MFT_FRIENDLY_NAME_Attribute, &raw mut text, &raw mut len)?;
        let name = text.to_string()?;
        CoTaskMemFree(Some(text.0.cast_const().cast()));
        Ok((activate.ActivateObject().map_err(at("ativar"))?, name))
    }
}

pub(crate) fn media_type(settings: &Settings, subtype: &GUID) -> Result<IMFMediaType> {
    let pair = |high: u32, low: u32| (u64::from(high) << 32) | u64::from(low);
    // SAFETY: só grava valores em um objeto novo.
    unsafe {
        let kind = MFCreateMediaType()?;
        kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        kind.SetGUID(&MF_MT_SUBTYPE, subtype)?;
        kind.SetUINT64(&MF_MT_FRAME_SIZE, pair(settings.size.0, settings.size.1))?;
        kind.SetUINT64(&MF_MT_FRAME_RATE, pair(settings.fps, 1))?;
        kind.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pair(1, 1))?;
        for (key, value) in [
            (MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0),
            (MF_MT_VIDEO_PRIMARIES, MFVideoPrimaries_BT709.0),
            (MF_MT_TRANSFER_FUNCTION, MFVideoTransFunc_709.0),
            (MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT709.0),
            (MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0),
        ] {
            kind.SetUINT32(&raw const key, value.cast_unsigned())?;
        }
        Ok(kind)
    }
}

pub(crate) fn output_type(settings: &Settings) -> Result<IMFMediaType> {
    let kind = media_type(settings, &subtype(settings.codec))?;
    let profile = match settings.codec {
        Codec::H264 => eAVEncH264VProfile_High.0,
        Codec::Av1 => eAVEncAV1VProfile_Main_420_8.0,
    };
    // SAFETY: só grava valores no objeto.
    unsafe {
        kind.SetUINT32(&MF_MT_AVG_BITRATE, settings.bitrate)?;
        kind.SetUINT32(&MF_MT_VIDEO_PROFILE, profile.cast_unsigned())?;
    }
    Ok(kind)
}

/// Na AMD este ajuste faz o codificador dormir em intervalos de 15,6 ms entre consultas.
/// Em 1440p, o H.264 passou de 8 ms para 125 ms por quadro. Sem quadros B, ele não faz falta.
fn wants_low_latency_flag(encoder: &str) -> bool {
    !encoder.starts_with("AMD")
}

/// Quadros completos só quando alguém pede. Um deles pode ter cem vezes o tamanho dos outros.
/// De tempos em tempos, sem motivo, eles enchiam a conexão, e a qualidade caía em seguida.
pub(crate) const fn rare_keyframes(fps: u32) -> u32 {
    // Zero e “infinito” não valem em todas as placas. Seis horas valem.
    fps * 6 * 3600
}

/// Ajustes de chamada ao vivo. A placa pode recusar algum e continuar funcionando.
fn configure(transform: &IMFTransform, encoder: &str, settings: &Settings) {
    let Ok(api) = transform.cast::<ICodecAPI>() else { return };
    let bitrate = settings.bitrate;
    let live = wants_low_latency_flag(encoder);
    // Taxa constante enche os quadros fáceis com dados inúteis e gasta upload à toa.
    let mode = eAVEncCommonRateControlMode_PeakConstrainedVBR.0.cast_unsigned();
    let mut values: Vec<(GUID, VARIANT)> = vec![
        (CODECAPI_AVEncCommonRateControlMode, mode.into()),
        (CODECAPI_AVEncCommonMeanBitRate, bitrate.into()),
        (CODECAPI_AVEncCommonMaxBitRate, bitrate.into()),
        // Um décimo de segundo de reserva limita o tamanho dos quadros grandes.
        (CODECAPI_AVEncCommonBufferSize, (bitrate / 10).into()),
        (CODECAPI_AVEncMPVGOPSize, rare_keyframes(settings.fps).into()),
        (CODECAPI_AVEncMPVDefaultBPictureCount, 0_u32.into()),
        (CODECAPI_AVLowLatencyMode, live.into()),
    ];
    if live {
        values.push((CODECAPI_AVEncCommonRealTime, true.into()));
    } else {
        // Sem isto, a AMD usa o esforço alto. Em 1440p60, na RX 9070 XT, o codificador passou de
        // 37% para 15% de uso, e cada quadro, de 7 ms para 3 ms. A imagem perde meio ponto em cem.
        values.push((CODECAPI_AVEncCommonQualityVsSpeed, 0_u32.into()));
    }
    for (key, value) in &values {
        // SAFETY: chave e valor vivem durante a chamada.
        let _ = unsafe { api.SetValue(key, value) };
    }
}

#[cfg(test)]
mod tests {
    use super::wants_low_latency_flag;

    #[test]
    fn low_latency_flag_is_off_only_on_amd() {
        assert!(!wants_low_latency_flag("AMDh264Encoder"));
        assert!(!wants_low_latency_flag("AMDav1Encoder"));
        assert!(wants_low_latency_flag("NVIDIA H.264 Encoder MFT"));
    }
}
