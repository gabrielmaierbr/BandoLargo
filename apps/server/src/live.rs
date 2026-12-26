//! O som ao vivo de um bot: o ffmpeg ouve uma rádio, ou o que o programa do bot mandar, e daqui sai um
//! pedaço a cada meio segundo.

use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use nekoyobu_hub::{Music, Piece};
use ogg::Arriving;
use serde::Deserialize;

/// Quanto vai na frente do que está tocando, para quem ouve juntar antes de começar.
const AHEAD: Duration = Duration::from_millis(1500);
/// Um atraso maior que isto não se recupera: segue de onde está.
const LATE: Duration = Duration::from_secs(3);
const EACH: Duration = Duration::from_millis(10 * Piece::PACKETS as u64);
/// Pedaços prontos à espera. Cheia, a fila segura o ffmpeg.
const QUEUE: usize = 4;

/// De onde vem o som.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Source {
    /// O endereço de uma rádio, com `http://` ou `https://`.
    Address(String),
    /// A entrada do ffmpeg, como ele a pede: `["-f", "pulse", "-i", "default"]`.
    Input(Vec<String>),
}

impl Source {
    fn arguments(&self) -> Result<Vec<String>, String> {
        match self {
            Self::Address(address) => {
                let lower = address.to_ascii_lowercase();
                if !lower.starts_with("http://") && !lower.starts_with("https://") {
                    return Err("o endereço precisa começar com http:// ou https://".into());
                }
                // Uma lista de músicas de fora não abre arquivos deste computador.
                let mut all: Vec<_> =
                    ["-protocol_whitelist", "http,https,httpproxy,tcp,tls,crypto"]
                        .into_iter()
                        .chain(["-rw_timeout", "15000000", "-reconnect", "1"])
                        .chain(["-reconnect_streamed", "1", "-reconnect_delay_max", "10", "-i"])
                        .map(str::to_owned)
                        .collect();
                all.push(address.clone());
                Ok(all)
            }
            Self::Input(all) if all.iter().any(|it| it == "-i") => Ok(all.clone()),
            Self::Input(_) => Err("falta o -i na entrada do ffmpeg".into()),
        }
    }

    /// O nome, se o programa do bot não der um.
    pub fn title(&self) -> String {
        match self {
            Self::Address(address) => {
                let rest = address.split_once("://").map_or(address.as_str(), |it| it.1);
                let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
                // Antes do @ pode haver uma senha.
                host.rsplit('@').next().unwrap_or(host).to_owned()
            }
            Self::Input(_) => "Ao vivo".to_owned(),
        }
    }
}

/// O que há para fazer agora com o som de um canal.
pub enum Step {
    Send(Piece),
    Wait,
    /// Acabou. Com o motivo, se algo deu errado.
    Over(Option<String>),
}

/// O som de um canal, do começo ao fim. Descartar fecha o ffmpeg.
pub struct Live {
    pub music: Music,
    /// Quando contei ao servidor, nesta ligação, que ele toca.
    pub told: Option<Instant>,
    /// E já o vi na lista do que toca.
    pub is_seen: bool,
    child: Child,
    pieces: Receiver<Piece>,
    why: Arc<Mutex<String>>,
    /// O fim do que já foi mandado, na hora em que tocaria.
    until: Option<Instant>,
}

impl Drop for Live {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Separa o que o ffmpeg escreve em pedaços iguais. Volta quando ele acaba, ou ninguém mais quer.
fn cut(mut from: impl Read, pieces: &SyncSender<Piece>) {
    let (mut arriving, mut packets) = (Arriving::default(), Vec::new());
    let mut buffer = [0; 8 * 1024];
    while let Ok(len @ 1..) = from.read(&mut buffer) {
        let Some(more) = arriving.push(&buffer[..len]) else { return };
        packets.extend(more);
        while packets.len() >= Piece::PACKETS {
            let rest = packets.split_off(Piece::PACKETS);
            if pieces.send(Piece(std::mem::replace(&mut packets, rest))).is_err() {
                return;
            }
        }
    }
    if !packets.is_empty() {
        let _ = pieces.send(Piece(packets));
    }
}

impl Live {
    pub fn start(source: &Source, music: Music) -> Result<Self, String> {
        let mut ffmpeg = Command::new("ffmpeg");
        ffmpeg.args(["-nostdin", "-v", "error"]).args(source.arguments()?);
        ffmpeg.args(["-vn", "-map_metadata", "-1", "-ac", "2", "-ar", "48000", "-c:a", "libopus"]);
        ffmpeg.args(["-b:a", "128k", "-frame_duration", "10", "-page_duration", "100000"]);
        ffmpeg.args(["-flush_packets", "1", "-f", "ogg", "pipe:1"]);
        ffmpeg.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let child = ffmpeg.spawn();
        let mut child = child.map_err(|_| "ffmpeg não encontrado: instale-o para tocar ao vivo")?;
        let (sound, words) = (child.stdout.take(), child.stderr.take());
        let (send, pieces) = sync_channel(QUEUE);
        let why = Arc::new(Mutex::new(String::new()));
        let last = why.clone();
        // Sem ninguém lendo, as queixas encheriam a saída e o ffmpeg pararia.
        let complaints = thread::spawn(move || {
            for line in words.into_iter().flat_map(|it| BufReader::new(it).lines()) {
                let Ok(line) = line else { break };
                *last.lock().unwrap_or_else(PoisonError::into_inner) = line;
            }
        });
        thread::spawn(move || {
            if let Some(sound) = sound {
                cut(sound, &send);
            }
            // O motivo chega antes do fim.
            let _ = complaints.join();
        });
        Ok(Self { music, told: None, is_seen: false, child, pieces, why, until: None })
    }

    /// `is_open`: a ligação está de pé. Sem ela, o que é ao vivo se perde, e continua depois.
    pub fn step(&mut self, now: Instant, is_open: bool) -> Step {
        if self.until.is_some_and(|until| until > now + AHEAD) {
            return Step::Wait;
        }
        match self.pieces.try_recv() {
            Ok(piece) => {
                let start = self.until.filter(|until| *until + LATE > now).unwrap_or(now);
                self.until = Some(start + EACH);
                if is_open { Step::Send(piece) } else { Step::Wait }
            }
            Err(TryRecvError::Empty) => Step::Wait,
            // Espera tocar o que já foi mandado.
            Err(TryRecvError::Disconnected) if self.until.is_some_and(|until| until > now) => {
                Step::Wait
            }
            Err(TryRecvError::Disconnected) => {
                let why = self.why.lock().unwrap_or_else(PoisonError::into_inner).clone();
                // Uma rádio que cai no meio também deixa uma queixa, mas ela tocou.
                let is_bad = self.until.is_none();
                let why = if why.is_empty() { "não veio nenhum som".to_owned() } else { why };
                Step::Over(is_bad.then(|| format!("ffmpeg: {why}")))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_web_is_an_address() {
        let of = |it: &str| Source::Address(it.into());
        for wrong in ["C:/Musicas/a.mp3", "file:///etc/passwd", "concat:a|b", "-i"] {
            assert!(of(wrong).arguments().is_err(), "{wrong}");
        }
        let all = of("https://ana:segredo@radio.exemplo:8000/ao-vivo?x=1").arguments().unwrap();
        assert_eq!(all[0], "-protocol_whitelist");
        assert_eq!(
            of("https://ana:segredo@radio.exemplo:8000/ao-vivo?x=1").title(),
            "radio.exemplo:8000"
        );
        assert!(Source::Input(vec!["-f".into()]).arguments().is_err());
        let read = |it: &str| serde_json::from_str::<Source>(it).unwrap();
        assert_eq!(read(r#""http://a""#), of("http://a"));
        assert_eq!(read(r#"["-i","a"]"#), Source::Input(vec!["-i".into(), "a".into()]));
    }
}
