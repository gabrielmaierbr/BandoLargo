//! Mostra a tela do outro lado: decodifica na placa da janela e publica o quadro.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use prototipo_captura::frame::{Frame, Pixels, Shared};
use prototipo_captura::gpu::TextureRing;
use prototipo_video::decoder::{Decoded, Decoder};
use prototipo_video::gpu::{Converter, create_device};
use prototipo_video::{Codec, Result};
use windows::Win32::Graphics::Direct3D11::{ID3D11Device, ID3D11DeviceContext};

use crate::clock;
use crate::session::Command;
use crate::state::State;

/// Tempo para a janela dizer em qual placa desenha.
const ADAPTER_LIMIT: Duration = Duration::from_secs(5);
/// Intervalo mínimo entre pedidos de quadro completo.
const REPAIR_EVERY: Duration = Duration::from_millis(300);

/// Quadro recebido, ainda codificado.
pub struct Packet {
    pub codec: Codec,
    pub data: Arc<[u8]>,
    pub is_keyframe: bool,
    /// Se nada se perdeu desde o anterior.
    pub contiguous: bool,
    /// No relógio deste computador.
    pub captured_at: u64,
}

/// A thread termina quando o `Sender` devolvido for descartado.
pub fn start(shared: Arc<Shared>, commands: Sender<Command>, state: Arc<State>) -> Sender<Packet> {
    let (packets, received) = channel();
    thread::spawn(move || {
        if let Err(error) = run(&received, &shared, &commands, &state) {
            state.update(|details| details.screen_error = Some(error.to_string()));
        }
    });
    packets
}

fn run(
    packets: &Receiver<Packet>,
    shared: &Shared,
    commands: &Sender<Command>,
    state: &State,
) -> Result<()> {
    let Ok(mut packet) = packets.recv() else { return Ok(()) };
    let limit = Instant::now() + ADAPTER_LIMIT;
    while shared.adapter().is_none() && Instant::now() < limit {
        thread::sleep(Duration::from_millis(5));
    }
    let (device, context) = create_device(shared.adapter())?;
    let mut screen = Screen {
        ring: TextureRing::new(&device, &context)?,
        device,
        context,
        converter: None,
        shared,
    };
    let mut decoder: Option<(Codec, Decoder)> = None;
    let mut waiting_keyframe = true;
    let mut last_request: Option<Instant> = None;
    loop {
        waiting_keyframe |= !packet.contiguous;
        if packet.is_keyframe {
            waiting_keyframe = false;
            state.update(|details| details.received = Some(packet.codec));
        }
        if !waiting_keyframe {
            if decoder.as_ref().is_none_or(|(codec, _)| *codec != packet.codec) {
                decoder = Some((packet.codec, Decoder::new(&screen.device, packet.codec)?));
            }
            if let Some((_, open)) = &mut decoder {
                let time = i64::try_from(packet.captured_at / 100)?;
                let result = open.decode(&packet.data, time, &mut |frame| screen.show(&frame));
                if let Err(error) = result {
                    eprintln!("quadro não decodificado: {error}");
                    decoder = None;
                    waiting_keyframe = true;
                }
            }
        }
        if waiting_keyframe && last_request.is_none_or(|at| at.elapsed() > REPAIR_EVERY) {
            last_request = Some(Instant::now());
            if commands.send(Command::NeedKeyframe).is_err() {
                return Ok(());
            }
        }
        match packets.recv() {
            Ok(next) => packet = next,
            Err(_) => return Ok(()),
        }
    }
}

struct Screen<'a> {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    ring: TextureRing,
    converter: Option<(Sizes, Converter)>,
    shared: &'a Shared,
}

/// Tamanho da textura e tamanho visível.
type Sizes = ((u32, u32), (u32, u32));

impl Screen<'_> {
    fn show(&mut self, frame: &Decoded) -> Result<()> {
        let started = Instant::now();
        let sizes = (frame.coded, frame.visible);
        if self.converter.as_ref().is_none_or(|(old, _)| *old != sizes) {
            let converter =
                Converter::to_rgb(&self.device, &self.context, frame.coded, frame.visible)?;
            self.converter = Some((sizes, converter));
        }
        let Some((_, converter)) = &self.converter else { return Ok(()) };
        let texture = self.ring.write(frame.visible, |target| {
            converter.convert(&frame.texture, frame.slice, target)
        })?;
        // A janela ainda usa todas as texturas: este quadro fica para trás.
        let Some(texture) = texture else { return Ok(()) };
        let captured_at = u64::try_from(frame.time).unwrap_or(0) * 100;
        let age = Duration::from_nanos(clock::now().saturating_sub(captured_at));
        let now = Instant::now();
        self.shared.publish(
            Frame {
                width: frame.visible.0,
                height: frame.visible.1,
                pixels: Pixels::Gpu(texture),
                // O atraso medido na janela conta desde a captura no outro computador.
                arrived: now.checked_sub(age).unwrap_or(now),
            },
            started.elapsed(),
        );
        Ok(())
    }
}
