//! Os sons do grupo: curtos, escolhidos por quem é dono do servidor, e tocados por todos.
//!
//! O arquivo da pessoa só é aberto no computador dela. Para os outros vai um formato nosso, com
//! pacotes Opus de tamanho limitado, que se abrem no processo isolado, como a voz.

use std::fs::File;
use std::path::Path;
use std::sync::Arc;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_NULL, DecoderOptions};
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use crate::block::{Block, SAMPLE_RATE};
use crate::codec::{VoiceDecoder, VoiceEncoder};

const MARK: &[u8] = b"BandoLargo som 1\0";
/// Em bits por segundo, em um canal.
const BITRATE: i32 = 96_000;
/// 20 ms.
const FRAME: usize = 960;
const RATE: usize = SAMPLE_RATE as usize;
/// O que passa disto é cortado, com o fim suave.
pub const LONGEST: usize = 10;
const LEAST: usize = RATE / 20;
const FADE: usize = RATE / 20;
/// Força média e pico a que todos são levados: nenhum grita mais que a conversa.
const LOUDNESS: f32 = 0.09;
const PEAK: f32 = 0.7;

/// Por que um arquivo não serviu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    /// Não é um som que se saiba abrir.
    Unknown,
    /// Não tem som nenhum, ou quase nada.
    Empty,
}

/// O arquivo da pessoa, pronto para mandar.
///
/// # Errors
/// Quando não dá para abri-lo.
pub fn pack(path: &Path) -> Result<Vec<u8>, Trouble> {
    let mut samples = read(path).ok_or(Trouble::Unknown)?;
    level(&mut samples)?;
    let mut encoder = VoiceEncoder::new(BITRATE).map_err(|_| Trouble::Unknown)?;
    let mut all = MARK.to_vec();
    for piece in samples.chunks(FRAME) {
        let mut block = Block::empty();
        block.samples[..piece.len()].copy_from_slice(piece);
        block.len = FRAME;
        let packet = encoder.encode(&block).map_err(|_| Trouble::Unknown)?;
        let len = u16::try_from(packet.len()).map_err(|_| Trouble::Unknown)?;
        all.extend(len.to_le_bytes());
        all.extend(packet);
    }
    Ok(all)
}

/// O que veio do servidor, pronto para tocar em 48 kHz. `None` se estiver estragado.
pub fn unpack(data: &[u8]) -> Option<Arc<[f32]>> {
    let mut rest = data.strip_prefix(MARK)?;
    let mut decoder = VoiceDecoder::new(1).ok()?;
    let mut all = Vec::new();
    while !rest.is_empty() && all.len() < LONGEST * RATE {
        let (len, after) = rest.split_first_chunk::<2>()?;
        let (packet, after) = after.split_at_checked(u16::from_le_bytes(*len).into())?;
        all.extend_from_slice(decoder.decode(packet, 0).ok()?.samples());
        rest = after;
    }
    // Quem o mandou pode não ter passado por aqui: o volume é conferido de novo.
    level(&mut all).ok()?;
    Some(all.into())
}

/// Um canal, em 48 kHz, com até [`LONGEST`] segundos.
fn read(path: &Path) -> Option<Vec<f32>> {
    let source = Box::new(File::open(path).ok()?);
    let stream = MediaSourceStream::new(source, MediaSourceStreamOptions::default());
    let mut hint = Hint::new();
    if let Some(kind) = path.extension().and_then(|kind| kind.to_str()) {
        hint.with_extension(kind);
    }
    let options = (FormatOptions::default(), MetadataOptions::default());
    let probe = symphonia::default::get_probe();
    let mut format = probe.format(&hint, stream, &options.0, &options.1).ok()?.format;
    let track = format.tracks().iter().find(|it| it.codec_params.codec != CODEC_TYPE_NULL)?;
    let id = track.id;
    let codecs = symphonia::default::get_codecs();
    let mut decoder = codecs.make(&track.codec_params, &DecoderOptions::default()).ok()?;
    let (mut mono, mut rate) = (Vec::new(), RATE);
    while let Ok(packet) = format.next_packet() {
        if packet.track_id() != id {
            continue;
        }
        // Um pedaço estragado não perde o resto.
        let Ok(sound) = decoder.decode(&packet) else { continue };
        let spec = *sound.spec();
        rate = usize::try_from(spec.rate).ok().filter(|rate| (8_000..=384_000).contains(rate))?;
        let mut buffer = SampleBuffer::<f32>::new(sound.capacity() as u64, spec);
        buffer.copy_interleaved_ref(sound);
        let channels = spec.channels.count().max(1);
        #[allow(clippy::cast_precision_loss)]
        let mix = |frame: &[f32]| frame.iter().sum::<f32>() / channels as f32;
        mono.extend(buffer.samples().chunks(channels).map(mix));
        if mono.len() > LONGEST * rate {
            break;
        }
    }
    (!mono.is_empty()).then(|| to_usual_rate(&mono, rate))
}

/// Passa para 48 kHz, com uma curva entre as amostras vizinhas.
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn to_usual_rate(samples: &[f32], rate: usize) -> Vec<f32> {
    if rate == RATE {
        return samples.to_vec();
    }
    let len = samples.len() * RATE / rate;
    let at = |index: usize| samples[index.min(samples.len() - 1)];
    let one = |index: usize| {
        let place = index as f64 * rate as f64 / RATE as f64;
        let (whole, part) = (index * rate / RATE, (place.fract()) as f32);
        let [a, b, c, d] = [at(whole.saturating_sub(1)), at(whole), at(whole + 1), at(whole + 2)];
        let (first, second) = (c - a, 2.0 * a - 5.0 * b + 4.0 * c - d);
        let third = 3.0 * (b - c) + d - a;
        b + 0.5 * part * (first + part * (second + part * third))
    };
    (0..len).map(one).collect()
}

/// Tira o silêncio das pontas, corta o que passa do tempo e nivela o volume.
fn level(samples: &mut Vec<f32>) -> Result<(), Trouble> {
    const QUIET: f32 = 0.003;
    if samples.iter().any(|it| !it.is_finite()) {
        return Err(Trouble::Unknown);
    }
    let first = samples.iter().position(|it| it.abs() > QUIET).ok_or(Trouble::Empty)?;
    let last = samples.iter().rposition(|it| it.abs() > QUIET).unwrap_or(first);
    samples.truncate(last + 1);
    samples.drain(..first);
    if samples.len() < LEAST {
        return Err(Trouble::Empty);
    }
    if samples.len() > LONGEST * RATE {
        samples.truncate(LONGEST * RATE);
        let start = samples.len() - FADE;
        #[allow(clippy::cast_precision_loss)]
        for (at, sample) in samples[start..].iter_mut().enumerate() {
            *sample *= 1.0 - at as f32 / FADE as f32;
        }
    }
    let peak = samples.iter().fold(0.0_f32, |peak, it| peak.max(it.abs()));
    #[allow(clippy::cast_precision_loss)]
    let mean = (samples.iter().map(|it| it * it).sum::<f32>() / samples.len() as f32).sqrt();
    let gain = (LOUDNESS / mean).min(PEAK / peak);
    samples.iter_mut().for_each(|it| *it *= gain);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Com outra palavra aqui, os sons já escolhidos não abririam.
    #[test]
    fn words_inside_the_math_never_change() {
        assert_eq!(brand::print(&[MARK]), 0xce65_36c8_5f51_db5e);
    }

    /// WAV de 16 bits com um tom, em quantos canais e na taxa que se quiser.
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    fn wav(seconds: f32, rate: u32, channels: u16, strength: f32) -> Vec<u8> {
        let count = (seconds * rate as f32) as u32;
        let tone = |at: u32| (at as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin();
        let mut data = Vec::new();
        for at in 0..count {
            let sample = (tone(at) * strength * 32_000.0) as i16;
            (0..channels).for_each(|_| data.extend(sample.to_le_bytes()));
        }
        let size = data.len() as u32;
        let mut all = b"RIFF".to_vec();
        all.extend((36 + size).to_le_bytes());
        all.extend(b"WAVEfmt \x10\0\0\0\x01\0");
        all.extend(channels.to_le_bytes());
        all.extend(rate.to_le_bytes());
        all.extend((rate * u32::from(channels) * 2).to_le_bytes());
        all.extend((channels * 2).to_le_bytes());
        all.extend(b"\x10\0data");
        all.extend(size.to_le_bytes());
        all.extend(data);
        all
    }

    fn packed(name: &str, content: &[u8]) -> Result<Vec<u8>, Trouble> {
        let path = std::env::temp_dir().join(format!("bando-som-{}-{name}", std::process::id()));
        std::fs::write(&path, content).unwrap();
        let packed = pack(&path);
        std::fs::remove_file(path).unwrap();
        packed
    }

    #[allow(clippy::cast_precision_loss)]
    fn strength(samples: &[f32]) -> f32 {
        (samples.iter().map(|it| it * it).sum::<f32>() / samples.len() as f32).sqrt()
    }

    #[test]
    fn any_volume_and_rate_comes_out_the_same() {
        for (name, rate, channels, volume) in [
            ("alto.wav", 44_100, 2, 1.0),
            ("baixo.wav", 22_050, 1, 0.05),
            ("usual.wav", 48_000, 2, 0.4),
        ] {
            let data = packed(name, &wav(1.0, rate, channels, volume)).unwrap();
            assert!(data.len() < 16_000, "{} bytes", data.len());
            let sound = unpack(&data).unwrap();
            assert!((47_000..=49_000).contains(&sound.len()), "{name}: {}", sound.len());
            assert!((strength(&sound) - LOUDNESS).abs() < 0.005, "{name}: {}", strength(&sound));
            // O tom continua o mesmo: 440 vezes por segundo.
            let turns = sound.windows(2).filter(|it| it[0] < 0.0 && it[1] >= 0.0).count();
            assert!((430..=450).contains(&turns), "{name}: {turns}");
        }
    }

    #[test]
    fn a_long_one_is_cut_and_nonsense_is_refused() {
        let data = packed("longo.wav", &wav(30.0, 48_000, 1, 0.5)).unwrap();
        assert!(data.len() < 256 * 1024, "{}", data.len());
        assert!(unpack(&data).unwrap().len() <= LONGEST * RATE);
        assert_eq!(packed("mudo.wav", &wav(1.0, 48_000, 1, 0.0)), Err(Trouble::Empty));
        assert_eq!(packed("texto.mp3", b"isto nao e um som"), Err(Trouble::Unknown));
        assert!(unpack(b"").is_none() && unpack(&data[1..]).is_none());
        assert!(unpack(&data[..data.len() - 3]).is_none(), "cortado no meio");
    }
}
