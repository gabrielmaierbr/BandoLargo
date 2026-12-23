//! Sons do programa, tocados só no fone de quem usa. Nunca entram na voz enviada.

use std::sync::{Arc, OnceLock};

use rtrb::{Consumer, Producer, RingBuffer};

use crate::backend::{Health, OnOutput, Result, Streams};

macro_rules! cues {
    ($($name:ident => $file:literal),+ $(,)?) => {
        /// Um evento com som. Os arquivos são conferidos nos testes.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum Cue { $($name),+ }

        impl Cue {
            pub const ALL: &[Self] = &[$(Self::$name),+];

            const fn file(self) -> &'static [u8] {
                match self {
                    $(Self::$name => include_bytes!(concat!("../../../assets/sounds/", $file, ".wav"))),+
                }
            }
        }
    };
}

cues! {
    CallJoinSelf => "call_join_self",
    CallJoinPeer => "call_join_peer",
    CallLeaveSelf => "call_leave_self",
    CallLeavePeer => "call_leave_peer",
    CallEnded => "call_ended",
    FriendCall => "friend_call",
    JoinRequest => "join_request",
    FriendRequest => "friend_request",
    MicOn => "mic_on",
    MicOff => "mic_off",
    DeafenOn => "deafen_on",
    DeafenOff => "deafen_off",
    CameraOnSelf => "camera_on_self",
    CameraOffSelf => "camera_off_self",
    CameraOnPeer => "camera_on_peer",
    CameraOffPeer => "camera_off_peer",
    ScreenStopSelf => "screen_stop_self",
    ScreenStartPeer => "screen_start_peer",
    ScreenStopPeer => "screen_stop_peer",
    ScreenAudioOnSelf => "screen_audio_on_self",
    ScreenAudioOffSelf => "screen_audio_off_self",
    MessageGroup => "message_group",
    MessagePrivate => "message_private",
    FileOffer => "file_offer",
    FileComplete => "file_complete",
}

impl Cue {
    /// Amostras mono em 48 kHz. Um arquivo fora do formato vira silêncio, não erro.
    fn samples(self) -> &'static [f32] {
        static SAMPLES: OnceLock<Vec<Vec<f32>>> = OnceLock::new();
        let all = SAMPLES.get_or_init(|| {
            Cue::ALL.iter().map(|cue| parse(cue.file()).unwrap_or_default()).collect()
        });
        &all[self as usize]
    }
}

/// Lê WAV PCM de 16 bits, mono, 48 kHz. `None` para qualquer outro formato.
fn parse(file: &[u8]) -> Option<Vec<f32>> {
    let mut rest = file.strip_prefix(b"RIFF")?.get(4..)?.strip_prefix(b"WAVE")?;
    let mut is_supported = false;
    loop {
        let (name, body) = (rest.get(..4)?, rest.get(8..)?);
        let len = u32::from_le_bytes(rest.get(4..8)?.try_into().ok()?) as usize;
        let chunk = body.get(..len)?;
        match name {
            b"fmt " => {
                let number =
                    |at: usize| Some(u16::from_le_bytes(chunk.get(at..at + 2)?.try_into().ok()?));
                let rate = u32::from_le_bytes(chunk.get(4..8)?.try_into().ok()?);
                is_supported =
                    number(0)? == 1 && number(2)? == 1 && rate == 48_000 && number(14)? == 16;
            }
            b"data" if is_supported => {
                let (samples, _) = chunk.as_chunks::<2>();
                let sample = |bytes: &[u8; 2]| f32::from(i16::from_le_bytes(*bytes)) / 32768.0;
                return Some(samples.iter().map(sample).collect());
            }
            _ => {}
        }
        rest = body.get(len + len % 2..)?;
    }
}

/// Sons tocando ao mesmo tempo. O mais antigo cede a vez.
const VOICES: usize = 4;

struct Mixer {
    requests: Consumer<Cue>,
    playing: [Option<(&'static [f32], usize)>; VOICES],
    next: usize,
    volume: f32,
}

impl Mixer {
    fn fill(&mut self, output: &mut [f32], channels: usize) {
        while let Ok(cue) = self.requests.pop() {
            self.playing[self.next] = Some((cue.samples(), 0));
            self.next = (self.next + 1) % VOICES;
        }
        for frame in output.chunks_exact_mut(channels) {
            let mut sum = 0.0;
            for slot in &mut self.playing {
                let Some((samples, position)) = slot else { continue };
                if let Some(sample) = samples.get(*position) {
                    sum += sample;
                    *position += 1;
                } else {
                    *slot = None;
                }
            }
            frame.fill((sum * self.volume).clamp(-1.0, 1.0));
        }
    }
}

/// Saída própria dos sons, que continua depois que a chamada fecha.
pub struct CuePlayer {
    requests: Producer<Cue>,
    _streams: Box<dyn Streams>,
}

impl CuePlayer {
    /// `volume` vai de 0 a 1.
    #[cfg(windows)]
    pub fn open(volume: f32) -> Result<Self> {
        let (requests, received) = RingBuffer::new(16);
        // Preparar os sons aqui evita trabalho na thread de áudio.
        let _ = Cue::ALL[0].samples();
        let mut mixer = Mixer { requests: received, playing: [None; VOICES], next: 0, volume };
        let on_output: OnOutput = Box::new(move |data, channels, _| mixer.fill(data, channels));
        let streams =
            crate::backend::wasapi::start_output(on_output, 2, &Arc::new(Health::default()))?;
        Ok(Self { requests, _streams: streams })
    }

    pub fn play(&mut self, cue: Cue) {
        // Fila cheia: melhor perder um aviso que acumular.
        let _ = self.requests.push(cue);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_is_valid_short_and_audible() {
        assert_eq!(Cue::ALL.len(), 25);
        for cue in Cue::ALL {
            let samples = parse(cue.file()).unwrap_or_else(|| panic!("{cue:?} fora do formato"));
            assert!((4_800..=48_000).contains(&samples.len()), "{cue:?}: {}", samples.len());
            let peak = samples.iter().fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
            assert!((0.05..1.0).contains(&peak), "{cue:?}: {peak}");
        }
    }

    #[test]
    fn broken_files_are_refused() {
        let good = Cue::MicOn.file();
        assert!(parse(&good[..100]).is_none());
        assert!(parse(b"").is_none());
        let mut stereo = good.to_vec();
        stereo[22] = 2;
        assert!(parse(&stereo).is_none());
    }

    #[test]
    fn mixes_overlapping_sounds_then_goes_silent() {
        let (mut requests, received) = RingBuffer::new(16);
        let mut mixer = Mixer { requests: received, playing: [None; VOICES], next: 0, volume: 0.5 };
        requests.push(Cue::MicOn).unwrap();
        requests.push(Cue::MicOff).unwrap();
        let mut output = vec![0.0; 960];
        mixer.fill(&mut output, 2);
        let expected = (Cue::MicOn.samples()[300] + Cue::MicOff.samples()[300]) * 0.5;
        assert!((output[600] - expected).abs() < 1e-6 && (output[601] - expected).abs() < 1e-6);
        for _ in 0..100 {
            mixer.fill(&mut output, 2);
        }
        assert_eq!(output, vec![0.0; 960]);
        assert!(mixer.playing.iter().all(Option::is_none));
    }
}
