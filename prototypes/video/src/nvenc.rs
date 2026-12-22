//! Codificador da NVIDIA falando direto com o driver, em H.264.
//!
//! Em laptops com duas placas, o caminho do Media Foundation recusa a dedicada com
//! `0x8000FFFF`. Este usa o dispositivo criado na própria placa e entrega cada quadro antes de
//! aceitar o próximo.
#![allow(unsafe_code)]

use std::ffi::{CStr, c_void};
use std::ptr;

use bandolargo_nvenc_sys::*;
use libloading::os::windows::{LOAD_LIBRARY_SEARCH_SYSTEM32, Library};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11Texture2D};
use windows::core::Interface;

use crate::Result;
use crate::encoder::{Rate, Settings};

type Functions = NV_ENCODE_API_FUNCTION_LIST;

/// Funções do driver. A biblioteca fica carregada enquanto elas existirem.
struct Driver {
    functions: Functions,
    _library: Option<Library>,
}

impl Driver {
    fn load() -> Result<Self> {
        // SAFETY: carrega só da pasta do Windows, onde o driver da NVIDIA instala o arquivo. As
        // assinaturas são as do `nvEncodeAPI.h`.
        unsafe {
            let library =
                Library::load_with_flags("nvEncodeAPI64.dll", LOAD_LIBRARY_SEARCH_SYSTEM32)
                    .map_err(|_| "o driver da NVIDIA não está instalado")?;
            let newest = library.get::<unsafe extern "C" fn(*mut u32) -> NVENCSTATUS>(
                b"NvEncodeAPIGetMaxSupportedVersion\0",
            )?;
            let mut version = 0;
            check("consultar versão", newest(&raw mut version))?;
            if version < (NVENCAPI_MAJOR_VERSION << 4 | NVENCAPI_MINOR_VERSION) {
                return Err("o driver da NVIDIA é antigo demais: atualize-o".into());
            }
            let create = library.get::<unsafe extern "C" fn(*mut Functions) -> NVENCSTATUS>(
                b"NvEncodeAPICreateInstance\0",
            )?;
            let mut functions =
                Functions { version: NV_ENCODE_API_FUNCTION_LIST_VER, ..Functions::default() };
            check("carregar funções", create(&raw mut functions))?;
            Ok(Self { functions, _library: Some(library) })
        }
    }
}

fn check(step: &str, status: NVENCSTATUS) -> Result<()> {
    if status == NVENCSTATUS::NV_ENC_SUCCESS {
        Ok(())
    } else {
        Err(format!("NVENC, {step}: erro {}", status.0).into())
    }
}

/// Chama uma função do driver e anexa a explicação dele em caso de erro.
macro_rules! call {
    ($self:expr, $step:literal, $function:ident($($argument:expr),*)) => {{
        let function = $self.driver.functions.$function.ok_or(concat!("NVENC sem ", $step))?;
        let status = function($self.session, $($argument),*);
        check($step, status).map_err(|error| $self.explain(error))
    }};
}

/// Pacote H.264 e se é um quadro completo.
pub type Packet = (Vec<u8>, bool);

pub struct Nvenc {
    driver: Driver,
    session: *mut c_void,
    /// O driver guarda o endereço da configuração dentro de `parameters`.
    config: Box<NV_ENC_CONFIG>,
    parameters: NV_ENC_INITIALIZE_PARAMS,
    output: NV_ENC_OUTPUT_PTR,
    /// Texturas já apresentadas ao driver, mantidas vivas até o fim.
    known: Vec<(*mut c_void, NV_ENC_REGISTERED_PTR, Option<ID3D11Texture2D>)>,
    sent: u32,
    needs_keyframe: bool,
}

impl Nvenc {
    pub fn new(device: &ID3D11Device, settings: &Settings) -> Result<Self> {
        Self::open(Driver::load()?, device.as_raw(), settings)
    }

    fn open(driver: Driver, device: *mut c_void, settings: &Settings) -> Result<Self> {
        let mut request = NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS {
            version: NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS_VER,
            deviceType: NV_ENC_DEVICE_TYPE::NV_ENC_DEVICE_TYPE_DIRECTX,
            device,
            apiVersion: NVENCAPI_VERSION,
            ..Default::default()
        };
        let open = driver.functions.nvEncOpenEncodeSessionEx.ok_or("NVENC sem abrir sessão")?;
        let mut session = ptr::null_mut();
        // SAFETY: `request` vive durante a chamada. O dispositivo é de quem chama, que o mantém
        // vivo pelas texturas.
        let status = unsafe { open(&raw mut request, &raw mut session) };
        let mut encoder = Self {
            driver,
            session,
            config: Box::default(),
            parameters: NV_ENC_INITIALIZE_PARAMS::default(),
            output: ptr::null_mut(),
            known: Vec::new(),
            sent: 0,
            needs_keyframe: false,
        };
        // Mesmo com erro o driver pode ter criado a sessão, que `drop` fecha.
        check("abrir sessão", status)?;
        encoder.initialize(settings)?;
        Ok(encoder)
    }

    fn initialize(&mut self, settings: &Settings) -> Result<()> {
        let codec = NV_ENC_CODEC_H264_GUID;
        let preset = match settings.tuning.quality {
            Some(0..=33) => NV_ENC_PRESET_P1_GUID,
            Some(67..) => NV_ENC_PRESET_P6_GUID,
            _ => NV_ENC_PRESET_P4_GUID,
        };
        let tuning = NV_ENC_TUNING_INFO::NV_ENC_TUNING_INFO_ULTRA_LOW_LATENCY;
        let mut chosen =
            NV_ENC_PRESET_CONFIG { version: NV_ENC_PRESET_CONFIG_VER, ..Default::default() };
        chosen.presetCfg.version = NV_ENC_CONFIG_VER;
        // SAFETY: `chosen` vive durante a chamada, com as versões preenchidas.
        unsafe {
            call!(
                self,
                "ler ajuste",
                nvEncGetEncodePresetConfigEx(codec, preset, tuning, &raw mut chosen)
            )?;
        }
        *self.config = chosen.presetCfg;
        let config = &mut *self.config;
        config.version = NV_ENC_CONFIG_VER;
        config.profileGUID = NV_ENC_H264_PROFILE_HIGH_GUID;
        // Quadro completo só quando pedido, e nenhum quadro que dependa do futuro.
        config.gopLength = NVENC_INFINITE_GOPLENGTH;
        config.frameIntervalP = 1;
        config.rcParams.rateControlMode = match settings.tuning.rate {
            Rate::Constant => NV_ENC_PARAMS_RC_MODE::NV_ENC_PARAMS_RC_CBR,
            Rate::Variable | Rate::LowDelayVariable => NV_ENC_PARAMS_RC_MODE::NV_ENC_PARAMS_RC_VBR,
        };
        config.rcParams.set_enableLookahead(0);
        config.rcParams.set_zeroReorderDelay(1);
        set_bitrate(config, settings.mbps * 1_000_000);
        // SAFETY: a configuração é de H.264, então este é o lado válido da união.
        let h264 = unsafe { &mut config.encodeCodecConfig.h264Config };
        h264.idrPeriod = NVENC_INFINITE_GOPLENGTH;
        // Quem entra depois precisa dos parâmetros junto de cada quadro completo.
        h264.set_repeatSPSPPS(1);
        let color = &mut h264.h264VUIParameters;
        color.videoSignalTypePresentFlag = 1;
        color.videoFullRangeFlag = 0;
        color.colourDescriptionPresentFlag = 1;
        color.colourPrimaries = NV_ENC_VUI_COLOR_PRIMARIES::NV_ENC_VUI_COLOR_PRIMARIES_BT709;
        color.transferCharacteristics =
            NV_ENC_VUI_TRANSFER_CHARACTERISTIC::NV_ENC_VUI_TRANSFER_CHARACTERISTIC_BT709;
        color.colourMatrix = NV_ENC_VUI_MATRIX_COEFFS::NV_ENC_VUI_MATRIX_COEFFS_BT709;

        let (width, height) = settings.size;
        self.parameters = NV_ENC_INITIALIZE_PARAMS {
            version: NV_ENC_INITIALIZE_PARAMS_VER,
            encodeGUID: codec,
            presetGUID: preset,
            tuningInfo: tuning,
            encodeWidth: width,
            encodeHeight: height,
            darWidth: width,
            darHeight: height,
            maxEncodeWidth: width,
            maxEncodeHeight: height,
            frameRateNum: settings.fps,
            frameRateDen: 1,
            enablePTD: 1,
            encodeConfig: &raw mut *self.config,
            ..Default::default()
        };
        let mut buffer = NV_ENC_CREATE_BITSTREAM_BUFFER {
            version: NV_ENC_CREATE_BITSTREAM_BUFFER_VER,
            ..Default::default()
        };
        // SAFETY: as estruturas vivem durante as chamadas, e a configuração tanto quanto `self`.
        unsafe {
            call!(self, "iniciar", nvEncInitializeEncoder(&raw mut self.parameters))?;
            call!(self, "criar saída", nvEncCreateBitstreamBuffer(&raw mut buffer))?;
        }
        self.output = buffer.bitstreamBuffer;
        Ok(())
    }

    /// Codifica um quadro NV12 e espera o resultado.
    pub fn encode(&mut self, texture: &ID3D11Texture2D) -> Result<Packet> {
        self.encode_raw(texture.as_raw(), Some(texture))
    }

    fn encode_raw(
        &mut self,
        texture: *mut c_void,
        keep: Option<&ID3D11Texture2D>,
    ) -> Result<Packet> {
        let registered = self.register(texture, keep)?;
        let mut input = NV_ENC_MAP_INPUT_RESOURCE {
            version: NV_ENC_MAP_INPUT_RESOURCE_VER,
            registeredResource: registered,
            ..Default::default()
        };
        // SAFETY: `input` vive durante a chamada e o recurso foi registrado nesta sessão.
        unsafe { call!(self, "ligar quadro", nvEncMapInputResource(&raw mut input))? };
        let result = self.encode_mapped(&input);
        // SAFETY: desfaz a ligação acima. A codificação já terminou ou falhou.
        let released =
            unsafe { call!(self, "soltar quadro", nvEncUnmapInputResource(input.mappedResource)) };
        let packet = result?;
        released?;
        Ok(packet)
    }

    fn encode_mapped(&mut self, input: &NV_ENC_MAP_INPUT_RESOURCE) -> Result<Packet> {
        let flags = if std::mem::take(&mut self.needs_keyframe) {
            NV_ENC_PIC_FLAGS::NV_ENC_PIC_FLAG_FORCEIDR.0
        } else {
            0
        };
        let mut picture = NV_ENC_PIC_PARAMS {
            version: NV_ENC_PIC_PARAMS_VER,
            inputWidth: self.parameters.encodeWidth,
            inputHeight: self.parameters.encodeHeight,
            encodePicFlags: flags,
            frameIdx: self.sent,
            inputTimeStamp: self.sent.into(),
            inputBuffer: input.mappedResource,
            outputBitstream: self.output,
            bufferFmt: input.mappedBufferFmt,
            pictureStruct: NV_ENC_PIC_STRUCT::NV_ENC_PIC_STRUCT_FRAME,
            ..Default::default()
        };
        self.sent = self.sent.wrapping_add(1);
        let mut packet = NV_ENC_LOCK_BITSTREAM {
            version: NV_ENC_LOCK_BITSTREAM_VER,
            outputBitstream: self.output,
            ..Default::default()
        };
        // SAFETY: as estruturas vivem durante as chamadas. O driver garante o endereço e o
        // tamanho do pacote até `nvEncUnlockBitstream`, e a cópia termina antes.
        unsafe {
            call!(self, "codificar", nvEncEncodePicture(&raw mut picture))?;
            call!(self, "ler pacote", nvEncLockBitstream(&raw mut packet))?;
            let len = packet.bitstreamSizeInBytes as usize;
            let data = if packet.bitstreamBufferPtr.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(packet.bitstreamBufferPtr.cast::<u8>(), len).to_vec()
            };
            call!(self, "soltar pacote", nvEncUnlockBitstream(self.output))?;
            Ok((data, packet.pictureType == NV_ENC_PIC_TYPE::NV_ENC_PIC_TYPE_IDR))
        }
    }

    /// Apresenta a textura ao driver uma única vez.
    fn register(
        &mut self,
        texture: *mut c_void,
        keep: Option<&ID3D11Texture2D>,
    ) -> Result<NV_ENC_REGISTERED_PTR> {
        if let Some((_, registered, _)) = self.known.iter().find(|(known, ..)| *known == texture) {
            return Ok(*registered);
        }
        let mut resource = NV_ENC_REGISTER_RESOURCE {
            version: NV_ENC_REGISTER_RESOURCE_VER,
            resourceType: NV_ENC_INPUT_RESOURCE_TYPE::NV_ENC_INPUT_RESOURCE_TYPE_DIRECTX,
            width: self.parameters.encodeWidth,
            height: self.parameters.encodeHeight,
            resourceToRegister: texture,
            bufferFormat: NV_ENC_BUFFER_FORMAT::NV_ENC_BUFFER_FORMAT_NV12,
            bufferUsage: NV_ENC_BUFFER_USAGE::NV_ENC_INPUT_IMAGE,
            ..Default::default()
        };
        // SAFETY: `resource` vive durante a chamada. A textura fica viva em `known`.
        unsafe { call!(self, "registrar textura", nvEncRegisterResource(&raw mut resource))? };
        self.known.push((texture, resource.registeredResource, keep.cloned()));
        Ok(resource.registeredResource)
    }

    pub fn request_keyframe(&mut self) {
        self.needs_keyframe = true;
    }

    /// Troca a banda sem reiniciar o vídeo.
    pub fn set_bitrate(&mut self, bitrate: u32) -> Result<()> {
        set_bitrate(&mut self.config, bitrate);
        let mut change = NV_ENC_RECONFIGURE_PARAMS {
            version: NV_ENC_RECONFIGURE_PARAMS_VER,
            reInitEncodeParams: self.parameters,
            ..Default::default()
        };
        // SAFETY: `change` vive durante a chamada e aponta para a configuração de `self`.
        unsafe { call!(self, "mudar banda", nvEncReconfigureEncoder(&raw mut change)) }
    }

    fn explain(
        &self,
        error: Box<dyn std::error::Error + Send + Sync>,
    ) -> Box<dyn std::error::Error + Send + Sync> {
        let Some(function) = self.driver.functions.nvEncGetLastErrorString else { return error };
        // SAFETY: a sessão está aberta. O texto é do driver e é copiado na hora.
        let text = unsafe {
            let text = function(self.session);
            if text.is_null() {
                return error;
            }
            CStr::from_ptr(text).to_string_lossy().into_owned()
        };
        if text.is_empty() { error } else { format!("{error} ({text})").into() }
    }
}

/// A reserva de um décimo de segundo limita o tamanho dos quadros grandes.
fn set_bitrate(config: &mut NV_ENC_CONFIG, bitrate: u32) {
    config.rcParams.averageBitRate = bitrate;
    config.rcParams.maxBitRate = bitrate;
    config.rcParams.vbvBufferSize = bitrate / 10;
    config.rcParams.vbvInitialDelay = bitrate / 10;
}

impl Drop for Nvenc {
    fn drop(&mut self) {
        if self.session.is_null() {
            return;
        }
        let functions = &self.driver.functions;
        // SAFETY: tudo foi criado nesta sessão e nada está em uso: cada quadro termina antes de
        // `encode` voltar. A sessão é a última a fechar.
        unsafe {
            if let Some(unregister) = functions.nvEncUnregisterResource {
                for (_, registered, _) in &self.known {
                    let _ = unregister(self.session, *registered);
                }
            }
            if let Some(destroy) = functions.nvEncDestroyBitstreamBuffer
                && !self.output.is_null()
            {
                let _ = destroy(self.session, self.output);
            }
            if let Some(destroy) = functions.nvEncDestroyEncoder {
                let _ = destroy(self.session);
            }
        }
    }
}

/// Driver de mentira: confere a ordem e o conteúdo das chamadas sem uma placa NVIDIA.
#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::ffi::c_char;

    use super::*;
    use crate::Codec;
    use crate::encoder::Tuning;

    thread_local! {
        static CALLS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
        static FAIL_AT: RefCell<&'static str> = const { RefCell::new("") };
    }

    const SESSION: *mut c_void = 0x10 as *mut c_void;
    const DEVICE: *mut c_void = 0x20 as *mut c_void;
    static PACKET: [u8; 5] = [0, 0, 0, 1, 0x65];

    fn note(name: &'static str, detail: String) -> NVENCSTATUS {
        CALLS.with_borrow_mut(|calls| calls.push(format!("{name}{detail}")));
        if FAIL_AT.with_borrow(|at| *at == name) {
            NVENCSTATUS::NV_ENC_ERR_INVALID_PARAM
        } else {
            NVENCSTATUS::NV_ENC_SUCCESS
        }
    }

    unsafe extern "C" fn open(
        p: *mut NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS,
        s: *mut *mut c_void,
    ) -> NVENCSTATUS {
        unsafe {
            assert_eq!((*p).version, NV_ENC_OPEN_ENCODE_SESSION_EX_PARAMS_VER);
            assert_eq!((*p).device, DEVICE);
            assert_eq!((*p).apiVersion, 12 | 1 << 24);
            *s = SESSION;
        }
        note("abrir", String::new())
    }
    unsafe extern "C" fn preset(
        s: *mut c_void,
        _: GUID,
        _: GUID,
        t: NV_ENC_TUNING_INFO,
        p: *mut NV_ENC_PRESET_CONFIG,
    ) -> NVENCSTATUS {
        assert_eq!((s, t.0), (SESSION, 3));
        unsafe {
            assert_eq!((*p).version, NV_ENC_PRESET_CONFIG_VER);
            assert_eq!((*p).presetCfg.version, NV_ENC_CONFIG_VER);
            // O driver pode sugerir adiantar quadros. O programa precisa desligar.
            (*p).presetCfg.rcParams.set_enableLookahead(1);
            (*p).presetCfg.frameIntervalP = 3;
        }
        note("ajuste", String::new())
    }
    unsafe extern "C" fn init(_: *mut c_void, p: *mut NV_ENC_INITIALIZE_PARAMS) -> NVENCSTATUS {
        let (p, config) = unsafe { (&*p, &*(*p).encodeConfig) };
        assert_eq!((p.version, config.version), (NV_ENC_INITIALIZE_PARAMS_VER, NV_ENC_CONFIG_VER));
        assert_eq!((p.enablePTD, p.enableEncodeAsync, p.frameRateNum), (1, 0, 60));
        assert_eq!((config.frameIntervalP, config.rcParams.enableLookahead()), (1, 0));
        note(
            "iniciar",
            format!(" {}x{} {}", p.encodeWidth, p.encodeHeight, config.rcParams.averageBitRate),
        )
    }
    unsafe extern "C" fn create(
        _: *mut c_void,
        p: *mut NV_ENC_CREATE_BITSTREAM_BUFFER,
    ) -> NVENCSTATUS {
        unsafe { (*p).bitstreamBuffer = 0x30 as *mut c_void };
        note("saída", String::new())
    }
    unsafe extern "C" fn register(_: *mut c_void, p: *mut NV_ENC_REGISTER_RESOURCE) -> NVENCSTATUS {
        unsafe {
            assert_eq!((*p).version, NV_ENC_REGISTER_RESOURCE_VER);
            (*p).registeredResource = (*p).resourceToRegister.wrapping_byte_add(1);
        }
        note("registrar", String::new())
    }
    unsafe extern "C" fn map(_: *mut c_void, p: *mut NV_ENC_MAP_INPUT_RESOURCE) -> NVENCSTATUS {
        unsafe {
            (*p).mappedResource = (*p).registeredResource.wrapping_byte_add(1);
            (*p).mappedBufferFmt = NV_ENC_BUFFER_FORMAT::NV_ENC_BUFFER_FORMAT_NV12;
        }
        note("ligar", String::new())
    }
    unsafe extern "C" fn unmap(_: *mut c_void, p: NV_ENC_INPUT_PTR) -> NVENCSTATUS {
        note("desligar", format!(" {p:?}"))
    }
    unsafe extern "C" fn encode(_: *mut c_void, p: *mut NV_ENC_PIC_PARAMS) -> NVENCSTATUS {
        let p = unsafe { &*p };
        assert_eq!((p.version, p.pictureStruct.0), (NV_ENC_PIC_PARAMS_VER, 1));
        assert_eq!(p.outputBitstream, 0x30 as *mut c_void);
        note("codificar", format!(" {} {}", p.frameIdx, p.encodePicFlags))
    }
    unsafe extern "C" fn lock(_: *mut c_void, p: *mut NV_ENC_LOCK_BITSTREAM) -> NVENCSTATUS {
        unsafe {
            (*p).bitstreamBufferPtr = PACKET.as_ptr().cast_mut().cast();
            (*p).bitstreamSizeInBytes = 5;
            (*p).pictureType = NV_ENC_PIC_TYPE::NV_ENC_PIC_TYPE_IDR;
        }
        note("ler", String::new())
    }
    unsafe extern "C" fn unlock(_: *mut c_void, _: NV_ENC_OUTPUT_PTR) -> NVENCSTATUS {
        note("soltar", String::new())
    }
    unsafe extern "C" fn change(_: *mut c_void, p: *mut NV_ENC_RECONFIGURE_PARAMS) -> NVENCSTATUS {
        let p = unsafe { &*p };
        assert_eq!(p.version, NV_ENC_RECONFIGURE_PARAMS_VER);
        assert_eq!((p.resetEncoder(), p.forceIDR()), (0, 0));
        note(
            "banda",
            format!(" {}", unsafe { (*p.reInitEncodeParams.encodeConfig).rcParams.maxBitRate }),
        )
    }
    unsafe extern "C" fn unregister(_: *mut c_void, _: NV_ENC_REGISTERED_PTR) -> NVENCSTATUS {
        note("esquecer", String::new())
    }
    unsafe extern "C" fn destroy_output(_: *mut c_void, _: NV_ENC_OUTPUT_PTR) -> NVENCSTATUS {
        note("fim da saída", String::new())
    }
    unsafe extern "C" fn destroy(_: *mut c_void) -> NVENCSTATUS {
        note("fechar", String::new())
    }
    unsafe extern "C" fn why(_: *mut c_void) -> *const c_char {
        c"motivo do driver".as_ptr()
    }

    fn driver() -> Driver {
        let functions = Functions {
            nvEncOpenEncodeSessionEx: Some(open),
            nvEncGetEncodePresetConfigEx: Some(preset),
            nvEncInitializeEncoder: Some(init),
            nvEncCreateBitstreamBuffer: Some(create),
            nvEncRegisterResource: Some(register),
            nvEncMapInputResource: Some(map),
            nvEncUnmapInputResource: Some(unmap),
            nvEncEncodePicture: Some(encode),
            nvEncLockBitstream: Some(lock),
            nvEncUnlockBitstream: Some(unlock),
            nvEncReconfigureEncoder: Some(change),
            nvEncUnregisterResource: Some(unregister),
            nvEncDestroyBitstreamBuffer: Some(destroy_output),
            nvEncDestroyEncoder: Some(destroy),
            nvEncGetLastErrorString: Some(why),
            ..Functions::default()
        };
        Driver { functions, _library: None }
    }

    fn settings() -> Settings {
        let tuning = Tuning::default();
        Settings { codec: Codec::H264, size: (1920, 1080), fps: 60, mbps: 6, tuning }
    }

    fn calls() -> Vec<String> {
        CALLS.with_borrow_mut(std::mem::take)
    }

    #[test]
    fn whole_life_follows_the_driver_rules() {
        let mut encoder = Nvenc::open(driver(), DEVICE, &settings()).unwrap();
        assert_eq!(calls(), ["abrir", "ajuste", "iniciar 1920x1080 6000000", "saída"]);
        let texture = 0x100 as *mut c_void;
        let (data, is_keyframe) = encoder.encode_raw(texture, None).unwrap();
        assert_eq!((data.as_slice(), is_keyframe), (&PACKET[..], true));
        let first = ["registrar", "ligar", "codificar 0 0", "ler", "soltar", "desligar 0x102"];
        assert_eq!(calls(), first);
        encoder.request_keyframe();
        encoder.set_bitrate(3_000_000).unwrap();
        encoder.encode_raw(texture, None).unwrap();
        encoder.encode_raw(texture, None).unwrap();
        let again = ["ligar", "codificar 1 2", "ler", "soltar", "desligar 0x102"];
        let calls_now = calls();
        assert_eq!(calls_now[0], "banda 3000000");
        assert_eq!(calls_now[1..6], again);
        assert_eq!(calls_now[7], "codificar 2 0");
        drop(encoder);
        assert_eq!(calls(), ["esquecer", "fim da saída", "fechar"]);
    }

    #[test]
    fn every_failure_is_explained_and_cleaned_up() {
        for step in ["abrir", "ajuste", "iniciar", "saída"] {
            FAIL_AT.set(step);
            let error = Nvenc::open(driver(), DEVICE, &settings()).err().unwrap().to_string();
            assert!(error.contains("erro 8"), "{error}");
            assert_eq!(error.contains("motivo do driver"), step != "abrir", "{error}");
            assert_eq!(calls().last().unwrap(), "fechar", "{step}");
        }
        FAIL_AT.set("codificar");
        let mut encoder = Nvenc::open(driver(), DEVICE, &settings()).unwrap();
        calls();
        assert!(encoder.encode_raw(0x100 as *mut c_void, None).is_err());
        assert_eq!(calls(), ["registrar", "ligar", "codificar 0 0", "desligar 0x102"]);
        FAIL_AT.set("");
    }

    #[test]
    fn missing_driver_is_an_error_not_a_crash() {
        if let Err(error) = Driver::load() {
            assert!(error.to_string().contains("NVIDIA"), "{error}");
        }
    }
}
