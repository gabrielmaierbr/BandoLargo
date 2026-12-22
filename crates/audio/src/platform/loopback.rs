//! Som que o computador já está tocando, de um programa ou de todos menos um.
//!
//! Existe a partir do Windows 10 2004. O Windows entrega pacotes o tempo todo, mesmo em silêncio.
#![allow(unsafe_code)]

use std::mem::ManuallyDrop;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use windows::Win32::Foundation::HANDLE;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::BLOB;
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Threading::CreateEventW;
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{HRESULT, Interface, PCWSTR, Ref, implement};

use super::windows::{CONVERTED_CHANNELS, Open, Stream, capture, common_format, launch};
use super::{Heard, OnInput};
use crate::Result;
use crate::block::SAMPLE_RATE;

/// O Windows costuma responder em milissegundos.
const ANSWER_LIMIT: Duration = Duration::from_secs(3);

/// Aviso de que o Windows terminou de preparar a captura.
#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Ready(Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Ready_Impl {
    fn ActivateCompleted(
        &self,
        _: Ref<'_, IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

pub fn listen(heard: Heard, on_input: OnInput) -> Result<Stream> {
    launch(move || activate(heard), move |device, running| capture(device, on_input, running))
}

fn activate(heard: Heard) -> Result<Open> {
    let (process, mode) = match heard {
        Heard::Only(process) => (process, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE),
        Heard::AllBut(process) => (process, PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE),
    };
    let mut parameters = Box::new(AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: process,
                ProcessLoopbackMode: mode,
            },
        },
    });
    let blob = BLOB {
        cbSize: u32::try_from(size_of_val(&*parameters))?,
        pBlobData: (&raw mut *parameters).cast(),
    };
    // Aponta para `parameters`, que é nosso: `ManuallyDrop` impede o Windows de liberá-lo.
    let property = Box::new(ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: PROPVARIANT_0_0_0 { blob },
            }),
        },
    }));
    let (ready, answered) = channel();
    let handler: IActivateAudioInterfaceCompletionHandler = Ready(ready).into();
    // SAFETY: COM está ligado nesta thread. Parâmetros, formato e evento vivem até o fim do
    // bloco, e a resposta só é lida depois do aviso.
    unsafe {
        let operation = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&raw const **property),
            &handler,
        )?;
        if answered.recv_timeout(ANSWER_LIMIT).is_err() {
            // O Windows ainda pode ler os parâmetros: melhor perdê-los que apagá-los.
            std::mem::forget((operation, parameters, property));
            return Err("o Windows não respondeu ao pedido de som".into());
        }
        let (mut result, mut found) = (HRESULT(0), None);
        operation.GetActivateResult(&raw mut result, &raw mut found)?;
        result.ok()?;
        let client: IAudioClient = found.ok_or("o Windows não abriu o som")?.cast()?;
        let format = common_format();
        let flags = AUDCLNT_STREAMFLAGS_LOOPBACK
            | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 0, 0, &raw const format, None)?;
        let event = super::windows::owned(CreateEventW(None, false, false, PCWSTR::null())?);
        client.SetEventHandle(HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&event)))?;
        let period = SAMPLE_RATE / 100;
        Ok(Open { id: String::new(), client, channels: CONVERTED_CHANNELS, period, event })
    }
}
