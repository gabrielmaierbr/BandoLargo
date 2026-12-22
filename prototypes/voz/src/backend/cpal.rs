//! Caminho comum aos sistemas, com a fila padrão de cada um.

use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{
    BufferSize, ErrorKind, SampleFormat, Stream, StreamConfig, StreamInstant, SupportedStreamConfig,
};

use super::{Health, OnInput, OnOutput, Result, Streams, Timing};
use crate::block::SAMPLE_RATE;

struct CpalStreams(#[allow(dead_code)] [Stream; 2]);

impl Streams for CpalStreams {}

pub fn describe_devices() -> Result<String> {
    let host = cpal::default_host();
    let input = host.default_input_device().ok_or("nenhum microfone encontrado")?;
    let output = host.default_output_device().ok_or("nenhuma saída de áudio encontrada")?;
    Ok(format!(
        "microfone: {input} ({})\nsaída: {output} ({})",
        describe(&input.default_input_config()?),
        describe(&output.default_output_config()?)
    ))
}

pub fn start(
    mut on_input: OnInput,
    mut on_output: OnOutput,
    health: &Arc<Health>,
) -> Result<Box<dyn Streams>> {
    let host = cpal::default_host();
    let input = host.default_input_device().ok_or("nenhum microfone encontrado")?;
    let output = host.default_output_device().ok_or("nenhuma saída de áudio encontrada")?;
    let input_config = input.default_input_config()?;
    let output_config = output.default_output_config()?;
    if input_config.sample_rate() != SAMPLE_RATE
        || input_config.sample_format() != SampleFormat::F32
    {
        return Err("o protótipo só aceita microfone em 48 kHz e ponto flutuante".into());
    }

    let channels = usize::from(input_config.channels());
    let microphone = input.build_input_stream(
        stream_config(&input_config),
        move |data: &[f32], info| {
            let time = info.timestamp();
            on_input(data, channels, Timing { now: nanos(time.callback), at: nanos(time.capture) });
        },
        on_error(health.clone()),
        None,
    )?;
    let channels = usize::from(output_config.channels());
    let headphones = output.build_output_stream(
        stream_config(&output_config),
        move |data: &mut [f32], info| {
            let time = info.timestamp();
            on_output(
                data,
                channels,
                Timing { now: nanos(time.callback), at: nanos(time.playback) },
            );
        },
        on_error(health.clone()),
        None,
    )?;
    headphones.play()?;
    microphone.play()?;
    Ok(Box::new(CpalStreams([microphone, headphones])))
}

fn on_error(health: Arc<Health>) -> impl FnMut(cpal::Error) + Send + 'static {
    move |error| {
        if is_transient(error.kind()) {
            health.glitch();
        } else {
            health.fail(&error);
        }
    }
}

/// O áudio continua depois destes avisos. Encerrar a chamada seria pior que o estalo.
const fn is_transient(kind: ErrorKind) -> bool {
    matches!(kind, ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied)
}

fn describe(config: &SupportedStreamConfig) -> String {
    format!("{} Hz, {} canais, {}", config.sample_rate(), config.channels(), config.sample_format())
}

fn stream_config(supported: &SupportedStreamConfig) -> StreamConfig {
    StreamConfig {
        channels: supported.channels(),
        sample_rate: SAMPLE_RATE,
        buffer_size: BufferSize::Default,
    }
}

fn nanos(instant: StreamInstant) -> u64 {
    u64::try_from(instant.as_nanos()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glitch_does_not_end_the_call() {
        assert!(is_transient(ErrorKind::Xrun));
        assert!(!is_transient(ErrorKind::DeviceNotAvailable));
        assert!(!is_transient(ErrorKind::StreamInvalidated));
    }
}
