//! O decodificador de som do lado de fora: outra cópia do programa, sem permissão para nada.
//!
//! O Opus é escrito em C e lê o que qualquer pessoa da chamada mandar. Aqui, um pacote que explorasse
//! uma falha nele só alcançaria um processo sem arquivos, sem rede e sem tela.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

use bandolargo_cage::{Cage, confine};
use opus::{Channels, Decoder};

use crate::block::{Block, MAX_SAMPLES, SAMPLE_RATE};

/// A palavra com que a cópia presa começa.
pub const WORD: &str = "--ouvido";

const DECODE: u8 = 1;
const CONCEAL: u8 = 2;
const FORGET: u8 = 3;
/// Uma resposta que não é som.
const SORRY: u16 = u16::MAX;
/// Travada por este tempo, ela é trocada por outra.
const PATIENCE: Duration = Duration::from_millis(500);
/// Quem a derruba tantas vezes não é mais ouvido.
const MOST_FALLS: u32 = 3;
/// Uma cópia não guarda decodificadores sem fim.
const MOST_STREAMS: usize = 512;

/// O que o som de uma pessoa passa por ela.
pub struct Stream {
    number: u32,
    channels: u8,
    falls: u32,
}

struct Link {
    /// Descartada, encerra o processo.
    cage: Option<Cage>,
    to: File,
    answers: Receiver<Vec<u8>>,
}

enum State {
    /// Este programa não usa: os testes, por exemplo.
    Off,
    Starting,
    Ready(Link),
    /// O sistema não deixou. O som é aberto aqui mesmo, como antes.
    Broken,
}

static STATE: Mutex<State> = Mutex::new(State::Off);
static NEXT: AtomicU32 = AtomicU32::new(1);

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Passa a abrir o som do lado de fora. Volta na hora: a cópia começa por trás.
pub fn enable() {
    *state() = State::Starting;
    thread::spawn(restart);
}

/// Falso enquanto ela não está pronta, ou se o sistema não deixou.
pub fn is_ready() -> bool {
    matches!(*state(), State::Ready(_))
}

/// Para testes: a cópia cai com a voz de alguém na mão.
#[doc(hidden)]
pub fn crash() {
    if let State::Ready(link) = &mut *state() {
        link.cage = None;
    }
}

fn restart() {
    let link = Link::open();
    *state() = link.map_or(State::Broken, State::Ready);
}

impl Link {
    fn open() -> io::Result<Self> {
        let mut cage = Cage::start(WORD)?;
        let (to, mut from) = cage.pipes().ok_or(ErrorKind::BrokenPipe)?;
        let (sender, answers) = channel();
        thread::spawn(move || {
            while let Ok(answer) = read_answer(&mut from) {
                if sender.send(answer).is_err() {
                    return;
                }
            }
        });
        let mut link = Self { cage: Some(cage), to, answers };
        // Só vale depois de responder uma vez, já sem as permissões.
        link.ask(CONCEAL, (0, 1), 480, &[], Duration::from_secs(5)).ok_or(ErrorKind::TimedOut)?;
        Ok(link)
    }

    fn write(
        &mut self,
        kind: u8,
        (number, channels): (u32, u8),
        len: u16,
        packet: &[u8],
    ) -> io::Result<()> {
        let mut message = Vec::with_capacity(8 + packet.len());
        message.extend([kind, channels]);
        message.extend(len.to_le_bytes());
        message.extend(number.to_le_bytes());
        message.extend(packet);
        self.to.write_all(&message)
    }

    /// `None` quando ela caiu ou travou.
    fn ask(
        &mut self,
        kind: u8,
        stream: (u32, u8),
        len: u16,
        packet: &[u8],
        patience: Duration,
    ) -> Option<Vec<u8>> {
        self.write(kind, stream, len, packet).ok()?;
        self.answers.recv_timeout(patience).ok()
    }
}

/// O tamanho, em amostras, e elas. Vazio quando o pacote não era som.
fn read_answer(from: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut len = [0; 2];
    from.read_exact(&mut len)?;
    let len = u16::from_le_bytes(len);
    if len == SORRY {
        return Ok(Vec::new());
    }
    // Ela pode estar tomada: nem o tamanho que diz é confiável.
    if usize::from(len) > MAX_SAMPLES {
        return Err(ErrorKind::InvalidData.into());
    }
    let mut samples = vec![0; usize::from(len) * 4];
    from.read_exact(&mut samples)?;
    Ok(samples)
}

/// O que fazer com um pacote.
#[allow(clippy::large_enum_variant)] // Vai direto para a fila de som, sem alocar.
pub enum Heard {
    Sound(Block),
    /// Não era som, ou ela está voltando.
    Nothing,
    /// Aqui não há uma: quem chama abre o pacote.
    Inside,
}

impl Stream {
    /// `None` quando o som se abre aqui mesmo.
    pub fn new(channels: usize) -> Option<Self> {
        let is_used = !matches!(*state(), State::Off | State::Broken);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        is_used.then(|| Self { number, channels: if channels == 2 { 2 } else { 1 }, falls: 0 })
    }

    pub fn decode(&mut self, packet: &[u8], captured_at: u64) -> Heard {
        match u16::try_from(packet.len()) {
            Ok(len) if len < SORRY => self.ask(DECODE, len, packet, captured_at),
            _ => Heard::Nothing,
        }
    }

    /// `len` é por canal.
    pub fn conceal(&mut self, len: usize, captured_at: u64) -> Heard {
        let len = u16::try_from(len.min(MAX_SAMPLES)).unwrap_or(0);
        self.ask(CONCEAL, len, &[], captured_at)
    }

    fn ask(&mut self, kind: u8, len: u16, packet: &[u8], captured_at: u64) -> Heard {
        if self.falls >= MOST_FALLS {
            return Heard::Nothing;
        }
        let mut state = state();
        let link = match &mut *state {
            State::Ready(link) => link,
            State::Starting => return Heard::Nothing,
            State::Off | State::Broken => return Heard::Inside,
        };
        let stream = (self.number, self.channels);
        let Some(answer) = link.ask(kind, stream, len, packet, PATIENCE) else {
            // Caiu com este pacote na mão. Outra toma o lugar, sem parar as outras vozes por muito tempo.
            self.falls += 1;
            *state = State::Starting;
            thread::spawn(restart);
            return Heard::Nothing;
        };
        if answer.is_empty() {
            return Heard::Nothing;
        }
        let mut block = Block { captured_at, ..Block::empty() };
        for (sample, bytes) in block.samples.iter_mut().zip(answer.as_chunks::<4>().0) {
            *sample = f32::from_le_bytes(*bytes);
        }
        block.len = answer.len() / 4;
        Heard::Sound(block)
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        if let State::Ready(link) = &mut *state() {
            let _ = link.write(FORGET, (self.number, self.channels), 0, &[]);
        }
    }
}

/// A vida da cópia presa: lê um pedido, responde, e repete até o programa fechar. Nunca volta com
/// permissões.
pub fn serve() {
    // Antes de tirar as permissões: o Opus prepara as tabelas dele na primeira vez.
    let _ = Decoder::new(SAMPLE_RATE, Channels::Stereo);
    let (mut input, mut output) = (io::stdin().lock(), io::stdout().lock());
    if !confine() {
        return;
    }
    let mut decoders: HashMap<u32, (Decoder, usize)> = HashMap::new();
    let mut packet = vec![0; usize::from(u16::MAX)];
    loop {
        let mut head = [0; 8];
        if input.read_exact(&mut head).is_err() {
            return;
        }
        let len = usize::from(u16::from_le_bytes([head[2], head[3]]));
        let number = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
        let channels = usize::from(head[1].clamp(1, 2));
        if head[0] == FORGET {
            decoders.remove(&number);
            continue;
        }
        let is_sound = head[0] == DECODE;
        if is_sound && input.read_exact(&mut packet[..len]).is_err() {
            return;
        }
        if decoders.len() >= MOST_STREAMS && !decoders.contains_key(&number) {
            decoders.clear();
        }
        let kind = if channels == 2 { Channels::Stereo } else { Channels::Mono };
        let decoder = match decoders.entry(number) {
            std::collections::hash_map::Entry::Occupied(known) => Some(known.into_mut()),
            std::collections::hash_map::Entry::Vacant(place) => {
                Decoder::new(SAMPLE_RATE, kind).ok().map(|it| place.insert((it, channels)))
            }
        };
        let mut samples = [0.0; MAX_SAMPLES];
        let made = decoder.and_then(|(decoder, channels)| {
            let (packet, room) = if is_sound {
                (&packet[..len], MAX_SAMPLES)
            } else {
                (&[][..], (len * *channels).min(MAX_SAMPLES))
            };
            let len = decoder.decode_float(packet, &mut samples[..room], false).ok()?;
            Some(len * *channels)
        });
        let mut answer = Vec::with_capacity(2 + 4 * MAX_SAMPLES);
        match made.filter(|len| *len > 0).and_then(|len| u16::try_from(len).ok()) {
            Some(len) => {
                answer.extend(len.to_le_bytes());
                answer.extend(samples[..usize::from(len)].iter().flat_map(|it| it.to_le_bytes()));
            }
            None => answer.extend(SORRY.to_le_bytes()),
        }
        if output.write_all(&answer).and_then(|()| output.flush()).is_err() {
            return;
        }
    }
}
