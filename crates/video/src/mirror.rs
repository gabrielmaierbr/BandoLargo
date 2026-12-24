//! O que está sendo enviado, para a própria pessoa ver.
//!
//! O caminho curto não sai da placa que desenha a janela. Quando o vídeo é codificado em outra, ou
//! no processador, a imagem passa pela memória, menor e menos vezes: a prévia nunca fica parada.
#![allow(unsafe_code)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use bandolargo_clock as clock;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, ID3D11DeviceContext, ID3D11Texture2D,
};

use crate::camera::upload;
use crate::capture::Device;
use crate::codec::reduced;
use crate::encoder::{Picture, fault};
use crate::gpu::{Converter, card_of, create_device, create_picture, create_readable};
use crate::texture::{End, Marks, SharedTexture, TextureRing};
use crate::{Frame, Result, Screen};

/// Basta para reconhecer o que os outros veem, sem pesar na placa.
const LARGEST: (u32, u32) = (1280, 720);
/// Uns 30 por segundo, com folga para a variação da chegada.
const INTERVAL: Duration = Duration::from_millis(26);
/// Pela memória, quem trabalha é o processador, que já pode estar codificando.
const LARGEST_BY_MEMORY: (u32, u32) = (960, 540);
const INTERVAL_BY_MEMORY: Duration = Duration::from_millis(60);
/// Com um jogo ocupando a placa, cada uma demora vários quadros. Esperar a anterior para pedir a
/// seguinte deixava a prévia aos trancos, e pedir mais que isto tirava quadros de quem assiste.
const AT_ONCE: usize = 2;
/// Depois de uma falha, quanto esperar para tentar de novo.
const AGAIN: Duration = Duration::from_secs(2);

/// Entrega à janela cada imagem que a placa terminou.
struct Outlet {
    /// Quem espera a placa é outra thread: a captura não pode parar.
    ready: Sender<(Arc<SharedTexture>, End)>,
    /// Quantas a placa ainda não terminou.
    waiting: Arc<AtomicUsize>,
}

impl Outlet {
    fn new(size: (u32, u32), screen: Arc<Screen>) -> Self {
        let (ready, pictures) = channel::<(Arc<SharedTexture>, End)>();
        let waiting = Arc::new(AtomicUsize::new(0));
        let left = waiting.clone();
        thread::spawn(move || {
            for (texture, end) in pictures {
                if end.wait().is_ok() {
                    let frame = Frame { size, texture, captured_at: clock::now() };
                    screen.publish(frame, Duration::ZERO);
                }
                left.fetch_sub(1, Ordering::Relaxed);
            }
        });
        Self { ready, waiting }
    }

    fn is_full(&self) -> bool {
        self.waiting.load(Ordering::Relaxed) >= AT_ONCE
    }

    /// Sem textura livre, a janela ainda desenha as anteriores.
    fn send(&self, written: Option<(Arc<SharedTexture>, End)>) {
        if let Some(picture) = written {
            self.waiting.fetch_add(1, Ordering::Relaxed);
            let _ = self.ready.send(picture);
        }
    }
}

/// Dentro da placa que desenha a janela.
struct Direct {
    outlet: Outlet,
    ring: TextureRing,
    converter: Converter,
    size: (u32, u32),
}

impl Direct {
    fn new((device, context): &Device, sent: (u32, u32), screen: Arc<Screen>) -> Result<Self> {
        fault("prévia")?;
        if Screen::window_adapter() != Some(card_of(device)?) {
            return Err("a janela é desenhada por outra placa".into());
        }
        let size = reduced(sent, LARGEST);
        Ok(Self {
            outlet: Outlet::new(size, screen),
            ring: TextureRing::long(device, context)?,
            converter: Converter::to_smaller_rgb(device, context, sent, size)?,
            size,
        })
    }

    fn show(&mut self, sent: &ID3D11Texture2D) -> Result<()> {
        if !self.outlet.is_full() {
            let converter = &self.converter;
            self.outlet
                .send(self.ring.write_later(self.size, |to| converter.convert(sent, 0, to))?);
        }
        Ok(())
    }
}

/// Traz a imagem da outra placa, já menor.
struct Pickup {
    context: ID3D11DeviceContext,
    converter: Converter,
    small: ID3D11Texture2D,
    readable: ID3D11Texture2D,
}

impl Pickup {
    fn new((device, context): &Device, sent: (u32, u32), size: (u32, u32)) -> Result<Self> {
        Ok(Self {
            context: context.clone(),
            converter: Converter::to_smaller_rgb(device, context, sent, size)?,
            small: create_picture(device, size)?,
            readable: create_readable(device, size)?,
        })
    }

    /// Pede a imagem, sem esperar.
    fn ask(&self, sent: &ID3D11Texture2D) -> Result<()> {
        self.converter.convert(sent, 0, &self.small)?;
        // SAFETY: as duas têm o mesmo tamanho e formato.
        unsafe { self.context.CopyResource(&self.readable, &self.small) };
        Ok(())
    }

    /// Só chamar depois que a placa terminar, para não a segurar.
    fn read(&self, (width, height): (u32, u32)) -> Result<Vec<u8>> {
        let (line, lines) = (width as usize * 4, height as usize);
        let mut pixels = Vec::with_capacity(line * lines);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: a memória mapeada tem `lines` linhas de `RowPitch` bytes, e só é lida até
        // `Unmap`.
        unsafe {
            self.context.Map(&self.readable, 0, D3D11_MAP_READ, 0, Some(&raw mut mapped))?;
            for row in 0..lines {
                let start = mapped.pData.cast::<u8>().add(row * mapped.RowPitch as usize);
                pixels.extend_from_slice(std::slice::from_raw_parts(start, line));
            }
            self.context.Unmap(&self.readable, 0);
        }
        Ok(pixels)
    }
}

/// O que ainda falta para a imagem chegar à janela.
enum Load {
    /// A outra placa está terminando.
    Asked(Arc<Pickup>, End),
    Ready(Vec<u8>),
}

/// Pela memória, até a placa que desenha a janela. Ler e gravar ficam em outra thread: feito na da
/// captura, o envio caía de 30 para 12 quadros por segundo.
struct ByMemory {
    loads: Sender<Load>,
    is_busy: Arc<AtomicBool>,
    has_failed: Arc<AtomicBool>,
    /// `None` quando a imagem já vem na memória.
    pickup: Option<(Arc<Pickup>, Marks)>,
    size: (u32, u32),
    sent: (u32, u32),
}

impl ByMemory {
    fn new(device: Option<&Device>, sent: (u32, u32), screen: Arc<Screen>) -> Result<Self> {
        let adapter = Screen::window_adapter().ok_or("a janela não usa o Direct3D")?;
        let size = reduced(sent, LARGEST_BY_MEMORY);
        let pickup = match device {
            Some(device) => {
                let marks = Marks::new(&device.0, &device.1)?;
                Some((Arc::new(Pickup::new(device, sent, size)?), marks))
            }
            None => None,
        };
        let (window, context) = create_device(Some(adapter))?;
        let mut ring = TextureRing::new(&window, &context)?;
        let (loads, received) = channel::<Load>();
        let is_busy: Arc<AtomicBool> = Arc::default();
        let has_failed: Arc<AtomicBool> = Arc::default();
        let (busy, failed) = (is_busy.clone(), has_failed.clone());
        let mut carry = move |load| -> Result<()> {
            let pixels = match load {
                Load::Asked(pickup, end) => {
                    end.wait()?;
                    pickup.read(size)?
                }
                Load::Ready(pixels) => pixels,
            };
            let texture = ring.write(size, |to| {
                upload(&context, to, &pixels, size.0);
                Ok(())
            })?;
            // Sem textura livre, a janela ainda desenha as anteriores.
            if let Some(texture) = texture {
                let frame = Frame { size, texture, captured_at: clock::now() };
                screen.publish(frame, Duration::ZERO);
            }
            Ok(())
        };
        thread::spawn(move || {
            for load in received {
                if carry(load).is_err() {
                    failed.store(true, Ordering::Relaxed);
                }
                busy.store(false, Ordering::Relaxed);
            }
        });
        Ok(Self { loads, is_busy, has_failed, pickup, size, sent })
    }

    fn show(&mut self, sent: &Picture) -> Result<()> {
        if self.has_failed.load(Ordering::Relaxed) {
            return Err("a prévia não passou pela memória".into());
        }
        if self.is_busy.load(Ordering::Relaxed) {
            return Ok(());
        }
        let load = match (&mut self.pickup, sent) {
            (Some((pickup, marks)), Picture::Card(sent)) => {
                pickup.ask(sent)?;
                Load::Asked(pickup.clone(), marks.end()?)
            }
            (None, Picture::Memory(sent)) => {
                let small = shrink(sent, self.sent, self.size);
                Load::Ready(small.ok_or("a imagem veio incompleta")?)
            }
            _ => return Err("a imagem veio pelo caminho errado".into()),
        };
        self.is_busy.store(true, Ordering::Relaxed);
        let _ = self.loads.send(load);
        Ok(())
    }
}

/// De NV12 para BGRA, menor. Um ponto de cada lugar basta para uma prévia.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn shrink(nv12: &[u8], from: (u32, u32), to: (u32, u32)) -> Option<Vec<u8>> {
    let (width, height) = (from.0 as usize, from.1 as usize);
    let (small, tall) = (to.0 as usize, to.1 as usize);
    if nv12.len() < width * height * 3 / 2 {
        return None;
    }
    let (luma, chroma) = nv12.split_at(width * height);
    let mut bgra = Vec::with_capacity(small * tall * 4);
    for row in 0..tall {
        let y = row * height / tall;
        let (lights, colors) = (&luma[y * width..], &chroma[y / 2 * width..]);
        for column in 0..small {
            let x = column * width / small;
            // BT.709 em faixa de vídeo, com 10 casas.
            let light = 1192 * (i32::from(lights[x]) - 16) + 512;
            let (cb, cr) = (i32::from(colors[x & !1]) - 128, i32::from(colors[(x & !1) + 1]) - 128);
            let part = |value: i32| (value >> 10).clamp(0, 255) as u8;
            bgra.extend_from_slice(&[
                part(light + 2163 * cb),
                part(light - 218 * cb - 546 * cr),
                part(light + 1836 * cr),
                255,
            ]);
        }
    }
    Some(bgra)
}

enum Way {
    Direct(Box<Direct>),
    ByMemory(Box<ByMemory>),
    /// Nenhum funcionou. Tenta de novo mais tarde.
    Broken,
}

pub struct Mirror {
    /// Onde estão as imagens que vão ao codificador. `None` quando estão na memória.
    device: Option<Device>,
    sent: (u32, u32),
    screen: Arc<Screen>,
    way: Way,
    next: Instant,
}

impl Mirror {
    pub fn new(device: Option<Device>, sent: (u32, u32), screen: Arc<Screen>) -> Self {
        let mut mirror = Self { device, sent, screen, way: Way::Broken, next: Instant::now() };
        mirror.open(true);
        mirror
    }

    fn open(&mut self, may_be_direct: bool) {
        let (sent, screen) = (self.sent, &self.screen);
        let device = self.device.as_ref().filter(|_| may_be_direct);
        let direct = device.and_then(|device| Direct::new(device, sent, screen.clone()).ok());
        self.way = match direct {
            Some(direct) => Way::Direct(Box::new(direct)),
            None => ByMemory::new(self.device.as_ref(), sent, screen.clone())
                .map_or(Way::Broken, |way| Way::ByMemory(Box::new(way))),
        };
    }

    /// `sent` é o quadro que vai para o codificador. O que falhar aqui não chega à transmissão.
    pub fn show(&mut self, sent: &Picture) {
        let now = Instant::now();
        if now < self.next {
            return;
        }
        if matches!(self.way, Way::Broken) {
            self.open(true);
        }
        let (result, wait) = match (&mut self.way, sent) {
            (Way::Direct(way), Picture::Card(sent)) => (way.show(sent), INTERVAL),
            (Way::ByMemory(way), sent) => (way.show(sent), INTERVAL_BY_MEMORY),
            _ => (Err("sem caminho".into()), AGAIN),
        };
        self.next = now + wait;
        if result.is_err() {
            // Do caminho curto, vai para o outro. Do outro, recomeça mais tarde.
            if matches!(self.way, Way::Direct(_)) {
                self.open(false);
            } else {
                (self.way, self.next) = (Way::Broken, now + AGAIN);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::software::to_nv12;
    use crate::{Broadcast, Codec, Publisher, Quality};

    /// Abra antes `cargo run --release -p ensaios --example jogo_simulado 40 1920 1080
    /// 24000`, que ocupa a placa inteira. Uma janela de mentira segura cada imagem por um tempo.
    #[test]
    #[ignore = "ocupa a placa de vídeo"]
    fn my_preview_keeps_up_with_a_heavy_game() {
        Screen::set_window_adapter(card_of(&create_device(None).unwrap().0).unwrap());
        let sources = crate::list();
        let game = sources.into_iter().find(|it| it.name.contains("simulado"));
        let mirror = Arc::<Screen>::default();
        let wanted = Broadcast {
            source: game.expect("abra o jogo simulado antes"),
            region: None,
            quality: Quality { height: Some(1080), fps: 60 },
            codecs: vec![Codec::H264],
            bitrate: 10_000_000,
            device: crate::Device::default(),
            mirror: Some(mirror.clone()),
        };
        let publisher = Publisher::start(wanted, |_| {});
        let started = Instant::now();
        let mut held: VecDeque<(Instant, Arc<Frame>)> = VecDeque::new();
        let (mut shown, mut last, mut longest) = (0, started, Duration::ZERO);
        while started.elapsed() < Duration::from_secs(8) {
            thread::sleep(Duration::from_millis(2));
            held.retain(|(at, _)| at.elapsed() < Duration::from_millis(100));
            let Some(frame) = mirror.latest() else { continue };
            if held.back().is_some_and(|(_, old)| Arc::ptr_eq(old, &frame)) {
                continue;
            }
            held.push_back((Instant::now(), frame));
            // O começo não conta.
            if started.elapsed() > Duration::from_secs(2) {
                shown += 1;
                longest = longest.max(last.elapsed());
            }
            last = Instant::now();
        }
        println!("prévia: {:.1} por segundo, maior espera {longest:?}", f64::from(shown) / 6.0);
        println!("enviado: {:?}", publisher.stats());
        drop(publisher);
        crate::settle(Duration::from_secs(3));
        assert!(shown > 6 * 20, "{shown}");
    }

    #[test]
    fn colors_survive_the_way_through_memory() {
        // Cada quarto de uma cor.
        let (width, height) = (64_usize, 32_usize);
        let colors = [[0, 0, 255, 255], [0, 255, 0, 255], [255, 0, 0, 255], [240, 240, 240, 255]];
        let quarter = |x: usize, y: usize| usize::from(x >= 32) + 2 * usize::from(y >= 16);
        let picture: Vec<u8> =
            (0..width * height).flat_map(|at| colors[quarter(at % width, at / width)]).collect();
        let mut nv12 = Vec::new();
        to_nv12(&picture, width * 4, (64, 32), &mut nv12);
        let small = shrink(&nv12, (64, 32), (16, 8)).unwrap();
        assert_eq!(small.len(), 16 * 8 * 4);
        for (x, y) in [(2, 1), (13, 1), (2, 6), (13, 6)] {
            let (seen, wanted) = (&small[(y * 16 + x) * 4..][..4], colors[quarter(x * 4, y * 4)]);
            assert!(
                seen.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 4),
                "{seen:?} {wanted:?}"
            );
        }
        assert!(shrink(&nv12[..100], (64, 32), (16, 8)).is_none());
    }

    /// Com a placa inteira, sem o caminho curto, e sem nada da placa: a prévia anda nos três. Cada
    /// um precisa de um processo, pelo `BANDO_FAULT`: vazio, `prévia` ou `converter`.
    #[test]
    #[ignore = "captura a tela por alguns segundos"]
    fn my_preview_moves_whatever_the_way() {
        Screen::set_window_adapter(card_of(&create_device(None).unwrap().0).unwrap());
        let mirror = Arc::<Screen>::default();
        let wanted = Broadcast {
            source: crate::list().into_iter().next().unwrap(),
            region: None,
            quality: Quality { height: Some(720), fps: 30 },
            codecs: vec![Codec::H264],
            bitrate: 4_000_000,
            device: crate::Device::default(),
            mirror: Some(mirror.clone()),
        };
        let publisher = Publisher::start(wanted, |_| {});
        let started = Instant::now();
        let (mut seen, mut last): (Vec<Duration>, Option<Arc<Frame>>) = (Vec::new(), None);
        while started.elapsed() < Duration::from_secs(8) {
            thread::sleep(Duration::from_millis(5));
            let Some(frame) = mirror.latest() else { continue };
            if last.as_ref().is_none_or(|old| !Arc::ptr_eq(old, &frame)) {
                seen.push(started.elapsed());
                last = Some(frame);
            }
        }
        let late = seen.iter().filter(|at| at.as_secs() >= 5).count();
        let size = last.map(|frame| frame.size);
        println!("prévia: {} no total, {late} nos 3 s finais, {size:?}", seen.len());
        println!("enviado: {:?}, fim: {:?}", publisher.stats(), publisher.ended());
        drop(publisher);
        crate::settle(Duration::from_secs(3));
        assert!(late > 5, "parou: {seen:?}");
    }
}
