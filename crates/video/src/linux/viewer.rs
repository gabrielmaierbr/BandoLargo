//! Quem assiste: recebe quadros codificados e publica imagens para a janela.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use bandolargo_clock as clock;
use openh264::OpenH264API;
use openh264::decoder::{DecodedYUV, Decoder, DecoderConfig, Flush};
use openh264::formats::YUVSource;
use yuv::YuvPlanarImage;

use super::picture::{Ring, to_rgba};
use crate::{Codec, Frame, Packet, Result, Screen};

/// Intervalo mínimo entre pedidos de imagem completa.
const REPAIR_EVERY: Duration = Duration::from_millis(300);
/// Fila maior que isto quer dizer que o processador não acompanha.
const MAX_QUEUE: usize = 30;
/// O vídeo das placas só sai do decodificador quando o quadro seguinte entra. Sem nenhum por
/// este tempo, a tela parou, e o último é pedido.
const IDLE: Duration = Duration::from_millis(60);

/// Recebe os quadros de uma tela. Descartar encerra.
#[derive(Clone)]
pub struct Viewer(Sender<Packet>);

impl Viewer {
    /// `ask` pede uma imagem completa a quem transmite.
    pub fn start(screen: Arc<Screen>, ask: impl Fn() + Send + 'static) -> Self {
        let (packets, received) = channel();
        thread::spawn(move || run(&received, &screen, &ask));
        Self(packets)
    }

    pub fn push(&self, packet: Packet) {
        let _ = self.0.send(packet);
    }
}

fn run(packets: &Receiver<Packet>, screen: &Screen, ask: &impl Fn()) {
    let mut player = Player {
        decoder: None,
        inside: VecDeque::new(),
        ring: Ring::new(),
        is_lost: true,
        asked: None,
    };
    loop {
        let first = if player.inside.is_empty() {
            packets.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            packets.recv_timeout(IDLE)
        };
        let first = match first {
            Ok(first) => first,
            Err(RecvTimeoutError::Timeout) => {
                player.finish(screen);
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let mut late = vec![first];
        late.extend(packets.try_iter());
        // Atrasado demais: recomeça da imagem completa mais nova, ou pede uma.
        let start = if late.len() > MAX_QUEUE {
            player.is_lost = true;
            late.iter().rposition(|packet| packet.is_keyframe).unwrap_or(late.len() - 1)
        } else {
            0
        };
        for packet in &late[start..] {
            player.play(packet, screen, ask);
        }
    }
}

struct Player {
    decoder: Option<Decoder>,
    /// Quando foram captados os quadros que ainda não saíram do decodificador.
    inside: VecDeque<u64>,
    ring: Ring,
    /// Falta uma imagem completa para voltar a mostrar.
    is_lost: bool,
    asked: Option<Instant>,
}

impl Player {
    fn play(&mut self, packet: &Packet, screen: &Screen, ask: &impl Fn()) {
        self.is_lost = !packet.is_keyframe && (self.is_lost || !packet.contiguous);
        if !self.is_lost
            && let Err(error) = self.show(packet, screen)
        {
            screen.fail(error.to_string());
            self.forget();
        }
        if self.is_lost && self.asked.is_none_or(|at| at.elapsed() > REPAIR_EVERY) {
            self.asked = Some(Instant::now());
            ask();
        }
    }

    fn show(&mut self, packet: &Packet, screen: &Screen) -> Result<()> {
        if packet.codec != Codec::H264 {
            return Err("formato que este sistema não mostra".into());
        }
        let decoder = match &mut self.decoder {
            Some(decoder) => decoder,
            None => {
                // Forçar a saída a cada quadro faz a biblioteca se perder no vídeo das placas.
                let config = DecoderConfig::new().flush_after_decode(Flush::NoFlush);
                self.decoder.insert(Decoder::with_api_config(OpenH264API::from_source(), config)?)
            }
        };
        self.inside.push_back(packet.captured_at);
        match decoder.decode(&packet.data)? {
            Some(picture) => publish(&picture, &mut self.ring, &mut self.inside, screen),
            None => Ok(()),
        }
    }

    /// A tela parou: mostra o que ainda estava dentro do decodificador.
    fn finish(&mut self, screen: &Screen) {
        let pictures = self.decoder.as_mut().map(Decoder::flush_remaining);
        if let Some(Ok(pictures)) = pictures
            && let Some(last) = pictures.last()
        {
            let _ = publish(last, &mut self.ring, &mut self.inside, screen);
        }
        self.inside.clear();
    }

    fn forget(&mut self) {
        self.decoder = None;
        self.inside.clear();
        self.is_lost = true;
    }
}

fn publish(
    picture: &DecodedYUV<'_>,
    ring: &mut Ring,
    inside: &mut VecDeque<u64>,
    screen: &Screen,
) -> Result<()> {
    let captured_at = inside.pop_front().unwrap_or_else(clock::now);
    let (width, height) = picture.dimensions();
    let size = (u32::try_from(width)?, u32::try_from(height)?);
    // A janela ainda usa todas as imagens: esta fica para trás.
    let Some(texture) = ring.write(size, |pixels| draw(picture, pixels))? else {
        return Ok(());
    };
    let delay = Duration::from_nanos(clock::now().saturating_sub(captured_at));
    screen.publish(Frame { size, texture, captured_at }, delay);
    Ok(())
}

pub fn draw(picture: &DecodedYUV<'_>, pixels: &mut [u8]) -> Result<()> {
    let ((width, height), (y, u, v)) = (picture.dimensions(), picture.strides());
    let planes = YuvPlanarImage {
        y_plane: picture.y(),
        y_stride: u32::try_from(y)?,
        u_plane: picture.u(),
        u_stride: u32::try_from(u)?,
        v_plane: picture.v(),
        v_stride: u32::try_from(v)?,
        width: u32::try_from(width)?,
        height: u32::try_from(height)?,
    };
    to_rgba(&planes, pixels)
}
