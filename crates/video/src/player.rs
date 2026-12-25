//! Toca um vídeo do chat na janela, com o som junto, mesmo antes de ele chegar inteiro.
//!
//! O som dá o ritmo: a imagem espera por ele, ou pula quadros para alcançá-lo.
#![allow(unsafe_code)]

use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use bandolargo_clock as clock;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_TEXTURE2D_DESC, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::IStream;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::core::{GUID, HSTRING, Interface};

use crate::Result;
use crate::arriving::{Arriving, Gate};
use crate::camera::{attributes, copy_pixels, pair, upload};
use crate::codec::reduced;
use crate::encoder::start_media_foundation;
use crate::frame::{Frame, Screen};
use crate::gpu::create_device;
use crate::playback::{Film, Playback, Sound};
use crate::texture::TextureRing;
use crate::timer::PreciseTimer;

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0.cast_unsigned();
const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0.cast_unsigned();
/// Basta para a janela, e poupa memória com vídeos em 4K.
const LARGEST: (u32, u32) = (2560, 1440);
const RATE: u64 = 48_000;
/// Som sempre pronto à frente, em amostras: um quarto de segundo.
const AHEAD: usize = 24_000;
/// Atraso em que um quadro já não vale a pena.
const LATE: Duration = Duration::from_millis(60);
/// Diferença entre o relógio e o som que o ouvido ainda não nota.
const DRIFT: Duration = Duration::from_millis(25);
/// Uma leitura mais longa que isto esperou o arquivo chegar.
const STALL: Duration = Duration::from_millis(150);
/// Tempo para a janela dizer em qual placa desenha.
const ADAPTER_LIMIT: Duration = Duration::from_secs(2);

enum Order {
    Pause(bool),
    Seek(Duration),
}

/// Vídeo aberto. Descartar o fecha.
pub struct Player {
    pub screen: Arc<Screen>,
    orders: Sender<Order>,
    gate: Arc<Gate>,
    state: Arc<Mutex<Playback>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Player {
    pub fn open(film: Film, sound: Box<dyn Sound>) -> Self {
        let (orders, received) = channel();
        let screen: Arc<Screen> = Arc::default();
        let gate: Arc<Gate> = Arc::default();
        let state: Arc<Mutex<Playback>> = Arc::default();
        let (shown, door, status) = (screen.clone(), gate.clone(), state.clone());
        thread::spawn(move || {
            let result = Showing::open(film, sound, door.clone(), shown, status.clone())
                .and_then(|mut showing| showing.run(&received));
            if let Err(error) = result
                && !door.closed.load(Ordering::Relaxed)
            {
                lock(&status).trouble = Some(error.to_string());
            }
        });
        Self { screen, orders, gate, state }
    }

    pub fn state(&self) -> Playback {
        let waiting = self.gate.waiting.load(Ordering::Relaxed);
        Playback { waiting, ..lock(&self.state).clone() }
    }

    pub fn pause(&self, on: bool) {
        // Quem perguntar em seguida já vê a mudança.
        lock(&self.state).paused = on;
        let _ = self.orders.send(Order::Pause(on));
    }

    pub fn seek(&self, to: Duration) {
        let _ = self.orders.send(Order::Seek(to));
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.gate.closed.store(true, Ordering::Relaxed);
    }
}

/// Onde o vídeo está. Parado enquanto `since` for `None`.
#[derive(Debug, Clone, Copy, Default)]
struct Clock {
    at: Duration,
    since: Option<Instant>,
}

impl Clock {
    fn now(&self) -> Duration {
        self.at + self.since.map_or(Duration::ZERO, |since| since.elapsed())
    }

    fn set(&mut self, at: Duration) {
        self.at = at;
        self.since = self.since.map(|_| Instant::now());
    }

    fn hold(&mut self, on: bool) {
        let at = self.now();
        *self = Self { at, since: (!on).then(Instant::now) };
    }
}

/// O som na saída, e a que ponto do vídeo ele corresponde.
struct Track {
    sound: Box<dyn Sound>,
    /// Lido e ainda não entregue.
    spare: Vec<f32>,
    ended: bool,
    /// Ponto do vídeo da primeira amostra depois de uma limpeza, e quantas já tinham tocado.
    start: Option<(Duration, u64)>,
    seen: u64,
}

impl Track {
    /// Que ponto está tocando, se o som andou desde a última vez.
    fn heard(&mut self) -> Option<Duration> {
        let (from, before) = self.start?;
        let played = self.sound.played();
        if played == self.seen {
            return None;
        }
        self.seen = played;
        let pairs = played.saturating_sub(before);
        Some(from + Duration::from_nanos(pairs * 1_000_000_000 / RATE))
    }

    fn clear(&mut self) {
        self.sound.clear();
        self.spare.clear();
        (self.ended, self.start, self.seen) = (false, None, self.sound.played());
    }
}

struct Showing {
    reader: IMFSourceReader,
    /// O leitor usa o gerente enquanto existir.
    _manager: IMFDXGIDeviceManager,
    context: ID3D11DeviceContext,
    ring: TextureRing,
    size: (u32, u32),
    stride: i32,
    pixels: Vec<u8>,
    screen: Arc<Screen>,
    gate: Arc<Gate>,
    state: Arc<Mutex<Playback>>,
    clock: Clock,
    track: Option<Track>,
    /// Próximo quadro, e quando ele aparece.
    next: Option<(Duration, IMFSample)>,
    has_ended: bool,
    /// Depois de pular: o que vier antes disto não aparece nem toca.
    from: Duration,
    /// Mostrar o próximo quadro mesmo em pausa.
    is_due: bool,
}

fn units(time: i64) -> Duration {
    Duration::from_nanos(u64::try_from(time).unwrap_or(0) * 100)
}

impl Showing {
    fn open(
        film: Film,
        sound: Box<dyn Sound>,
        gate: Arc<Gate>,
        screen: Arc<Screen>,
        state: Arc<Mutex<Playback>>,
    ) -> Result<Self> {
        start_media_foundation()?;
        let started = Instant::now();
        while Screen::window_adapter().is_none() && started.elapsed() < ADAPTER_LIMIT {
            thread::sleep(Duration::from_millis(10));
        }
        let (device, context) = create_device(Screen::window_adapter())?;
        let stream: IStream = Arriving::new(film.file, film.size, gate.clone()).into();
        // SAFETY: os objetos vivem durante cada chamada e os resultados são conferidos.
        let (manager, reader) = unsafe {
            let (mut token, mut manager) = (0, None);
            MFCreateDXGIDeviceManager(&raw mut token, &raw mut manager)?;
            let manager = manager.ok_or("o Windows não criou o gerente de dispositivo")?;
            manager.ResetDevice(&device, token)?;
            let options = attributes(3)?;
            options.SetUnknown(&MF_SOURCE_READER_D3D_MANAGER, &manager)?;
            options.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
            options.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
            let bytes = MFCreateMFByteStreamOnStream(&stream)?;
            // O nome ajuda o Windows a escolher como abrir. O conteúdo é conferido por ele.
            if let Ok(about) = bytes.cast::<IMFAttributes>() {
                about
                    .SetString(&MF_BYTESTREAM_ORIGIN_NAME, &HSTRING::from(film.name.as_os_str()))?;
            }
            (manager, MFCreateSourceReaderFromByteStream(&bytes, &options)?)
        };
        let ring = TextureRing::new(&device, &context)?;
        let mut showing = Self {
            reader,
            _manager: manager,
            context,
            ring,
            size: (0, 0),
            stride: 0,
            pixels: Vec::new(),
            screen,
            gate,
            state,
            clock: Clock::default(),
            track: None,
            next: None,
            has_ended: false,
            from: Duration::ZERO,
            is_due: true,
        };
        showing.choose_picture()?;
        if showing.choose_sound().is_ok() {
            let seen = sound.played();
            let track = Track { sound, spare: Vec::new(), ended: false, start: None, seen };
            showing.track = Some(track);
        }
        let mut state = lock(&showing.state);
        (state.size, state.length) = (Some(showing.size), showing.length());
        drop(state);
        Ok(showing)
    }

    fn choose_picture(&mut self) -> Result<()> {
        // SAFETY: consultas e escolha de tipos do próprio leitor.
        unsafe {
            self.reader
                .SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0.cast_unsigned(), false)?;
            self.reader.SetStreamSelection(VIDEO, true)?;
            let native = self.reader.GetNativeMediaType(VIDEO, 0)?;
            let whole = pair(native.GetUINT64(&MF_MT_FRAME_SIZE)?);
            // Vídeos de celular dizem para que lado ficam, e o Windows os gira.
            let turn = native.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0);
            let whole = if turn % 180 == 90 { (whole.1, whole.0) } else { whole };
            let (width, height) = reduced(whole, LARGEST);
            let rgb = MFCreateMediaType()?;
            rgb.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            rgb.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_ARGB32)?;
            rgb.SetUINT64(&MF_MT_FRAME_SIZE, u64::from(width) << 32 | u64::from(height))?;
            self.reader.SetCurrentMediaType(VIDEO, None, &rgb)?;
            self.keep_every_picture();
        }
        self.measure()
    }

    /// O Windows entende o ritmo de alguns arquivos pela metade, e o conversor dele jogaria fora um
    /// quadro a cada dois para segui-lo.
    fn keep_every_picture(&self) {
        let Ok(reader) = self.reader.cast::<IMFSourceReaderEx>() else { return };
        for index in 0.. {
            let mut step = None;
            // SAFETY: o destino vive durante a chamada.
            let found = unsafe { reader.GetTransformForStream(VIDEO, index, None, &raw mut step) };
            let (Ok(()), Some(step)) = (found, step) else { return };
            // SAFETY: quem não conhece a opção a ignora.
            unsafe {
                if let Ok(options) = step.GetAttributes() {
                    let _ = options.SetUINT32(&MF_XVP_DISABLE_FRC, 1);
                }
            }
        }
    }

    fn measure(&mut self) -> Result<()> {
        // SAFETY: só consulta o formato atual.
        unsafe {
            let kind = self.reader.GetCurrentMediaType(VIDEO)?;
            self.size = pair(kind.GetUINT64(&MF_MT_FRAME_SIZE)?);
            let stride = kind.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(u32::cast_signed);
            self.stride = stride.unwrap_or_else(|_| self.size.0.cast_signed() * 4);
        }
        Ok(())
    }

    /// Dois canais em 48 kHz, seja como for o do arquivo.
    fn choose_sound(&self) -> Result<()> {
        // SAFETY: escolha de tipos do próprio leitor.
        unsafe {
            self.reader.SetStreamSelection(AUDIO, true)?;
            let kind = MFCreateMediaType()?;
            kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
            kind.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
            kind.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            kind.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, RATE as u32)?;
            kind.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 32)?;
            kind.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 8)?;
            kind.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, RATE as u32 * 8)?;
            let chosen = self.reader.SetCurrentMediaType(AUDIO, None, &kind);
            if chosen.is_err() {
                self.reader.SetStreamSelection(AUDIO, false)?;
            }
            Ok(chosen?)
        }
    }

    fn length(&self) -> Duration {
        let source = MF_SOURCE_READER_MEDIASOURCE.0.cast_unsigned();
        // SAFETY: consulta ao próprio leitor.
        let length = unsafe { self.reader.GetPresentationAttribute(source, &MF_PD_DURATION) };
        let length = length.ok().and_then(|length| u64::try_from(&length).ok());
        Duration::from_nanos(length.unwrap_or(0) * 100)
    }

    /// Próxima amostra. `None` quando acabou.
    fn read(&mut self, stream: u32) -> Result<Option<(Duration, IMFSample)>> {
        let started = Instant::now();
        loop {
            let (mut flags, mut time, mut sample) = (0, 0, None);
            // SAFETY: as variáveis vivem durante a chamada.
            unsafe {
                let (flags, time) = (Some(&raw mut flags), Some(&raw mut time));
                self.reader.ReadSample(stream, 0, None, flags, time, Some(&raw mut sample))?;
            }
            let has = |flag: MF_SOURCE_READER_FLAG| flags & flag.0.cast_unsigned() != 0;
            if has(MF_SOURCE_READERF_ERROR) {
                return Err("o arquivo parou no meio".into());
            }
            if stream == VIDEO && has(MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED) {
                self.measure()?;
            }
            let stalled = started.elapsed();
            if stalled > STALL && self.clock.since.is_some() {
                // Esperou o arquivo: o vídeo continua de onde parou.
                self.clock.at = self.clock.at.saturating_sub(stalled);
            }
            if let Some(sample) = sample {
                return Ok(Some((units(time), sample)));
            }
            if has(MF_SOURCE_READERF_ENDOFSTREAM) {
                return Ok(None);
            }
        }
    }

    fn run(&mut self, orders: &Receiver<Order>) -> Result<()> {
        let _timer = PreciseTimer::start();
        while !self.gate.closed.load(Ordering::Relaxed) {
            while let Ok(order) = orders.try_recv() {
                self.obey(order)?;
            }
            self.feed_sound()?;
            if self.next.is_none() && !self.has_ended {
                self.next = self.read(VIDEO)?;
                self.has_ended = self.next.is_none();
            }
            let is_paused = lock(&self.state).paused;
            // Só anda quando já há o que mostrar.
            if self.clock.since.is_none() && !is_paused {
                self.clock.hold(false);
                self.hold_sound(false);
            }
            if let Some(heard) = self.track.as_mut().and_then(Track::heard)
                && heard.abs_diff(self.clock.now()) > DRIFT
            {
                self.clock.set(heard);
            }
            let wait = self.show()?;
            self.report(is_paused);
            if is_paused && !self.is_due || self.has_ended && self.next.is_none() {
                match orders.recv_timeout(Duration::from_millis(50)) {
                    Ok(order) => self.obey(order)?,
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return Ok(()),
                }
            } else {
                thread::sleep(wait);
            }
        }
        Ok(())
    }

    fn report(&mut self, is_paused: bool) {
        let mut state = lock(&self.state);
        let now = self.clock.now();
        state.position = if state.length > Duration::ZERO { now.min(state.length) } else { now };
        let is_quiet =
            self.track.as_ref().is_none_or(|track| track.ended && track.spare.is_empty());
        let is_over = self.has_ended && self.next.is_none() && is_quiet;
        if is_over && !is_paused && now >= state.length {
            (state.ended, state.paused, state.position) = (true, true, state.length);
            drop(state);
            self.clock.hold(true);
            self.hold_sound(true);
        }
    }

    fn hold_sound(&mut self, on: bool) {
        if let Some(track) = &mut self.track {
            track.sound.hold(on);
        }
    }

    fn obey(&mut self, order: Order) -> Result<()> {
        match order {
            Order::Pause(on) => {
                let ended = lock(&self.state).ended;
                if ended && !on {
                    self.go_to(Duration::ZERO)?;
                }
                lock(&self.state).paused = on;
                if on {
                    self.clock.hold(true);
                    self.hold_sound(true);
                }
            }
            Order::Seek(to) => self.go_to(to)?,
        }
        Ok(())
    }

    fn go_to(&mut self, to: Duration) -> Result<()> {
        let length = lock(&self.state).length;
        let to = if length > Duration::ZERO { to.min(length) } else { to };
        let time = i64::try_from(to.as_nanos() / 100)?;
        // SAFETY: o valor vive durante a chamada.
        unsafe { self.reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(time))? };
        if let Some(track) = &mut self.track {
            track.clear();
        }
        (self.next, self.has_ended, self.from, self.is_due) = (None, false, to, true);
        // Volta a andar quando o quadro certo aparecer.
        self.clock = Clock { at: to, since: None };
        lock(&self.state).ended = false;
        Ok(())
    }

    fn feed_sound(&mut self) -> Result<()> {
        loop {
            let Some(track) = &mut self.track else { return Ok(()) };
            let sent = track.sound.push(&track.spare);
            track.spare.drain(..sent);
            // O que cabe menos o que falta tocar: basta manter um pouco à frente.
            if track.ended || !track.spare.is_empty() || track.sound.free() < AHEAD {
                return Ok(());
            }
            let Some((time, sample)) = self.read(AUDIO)? else {
                if let Some(track) = &mut self.track {
                    track.ended = true;
                }
                return Ok(());
            };
            let samples = samples_of(&sample)?;
            let Some(track) = &mut self.track else { return Ok(()) };
            // Antes do ponto escolhido, só passa o que sobra depois dele.
            let early = self.from.saturating_sub(time);
            let skip = usize::try_from(early.as_nanos() * u128::from(RATE) / 1_000_000_000)?;
            let skip = (skip * 2).min(samples.len());
            if skip < samples.len() && track.start.is_none() {
                track.start = Some((time.max(self.from), track.sound.played()));
            }
            track.spare.extend_from_slice(&samples[skip..]);
        }
    }

    /// Mostra o quadro da vez e diz quanto falta para o próximo.
    fn show(&mut self) -> Result<Duration> {
        let now = self.clock.now();
        let Some((time, _)) = &self.next else { return Ok(Duration::from_millis(5)) };
        let time = *time;
        if time + Duration::from_millis(1) < self.from {
            // Entre a imagem completa anterior e o ponto escolhido.
            self.next = None;
            return Ok(Duration::ZERO);
        }
        if !self.is_due && time > now {
            return Ok((time - now).min(Duration::from_millis(5)));
        }
        let Some((_, sample)) = self.next.take() else { return Ok(Duration::ZERO) };
        let is_late = !self.is_due && time + LATE < now;
        if !is_late {
            self.paint(&sample)?;
        }
        if std::mem::take(&mut self.is_due) && self.clock.since.is_none() {
            self.clock.at = time.max(self.from);
        }
        Ok(Duration::ZERO)
    }

    fn paint(&mut self, sample: &IMFSample) -> Result<()> {
        let size = self.size;
        // SAFETY: consultas à amostra. `GetResource` devolve uma referência nova, tomada por
        // `from_raw`. A área cabe nas duas texturas: a de origem é conferida.
        let texture = unsafe {
            let buffer = sample.GetBufferByIndex(0)?;
            match buffer.cast::<IMFDXGIBuffer>() {
                Ok(buffer) => {
                    let mut raw = std::ptr::null_mut();
                    buffer.GetResource(&ID3D11Texture2D::IID, &raw mut raw)?;
                    let texture = ID3D11Texture2D::from_raw(raw);
                    let mut about = D3D11_TEXTURE2D_DESC::default();
                    texture.GetDesc(&raw mut about);
                    if about.Width < size.0 || about.Height < size.1 {
                        return Err("o vídeo mudou de tamanho no meio".into());
                    }
                    Some((texture, buffer.GetSubresourceIndex()?))
                }
                Err(_) => None,
            }
        };
        if texture.is_none() {
            copy_pixels(sample, size, self.stride, &mut self.pixels)?;
        }
        let (context, pixels) = (&self.context, &self.pixels);
        let written = self.ring.write(size, |target| {
            match &texture {
                Some((texture, index)) => {
                    let area =
                        D3D11_BOX { right: size.0, bottom: size.1, back: 1, ..Default::default() };
                    let area = Some(&raw const area);
                    // SAFETY: a área cabe nas duas texturas, como conferido acima.
                    unsafe {
                        context.CopySubresourceRegion(target, 0, 0, 0, 0, texture, *index, area);
                    }
                }
                None => upload(context, target, pixels, size.0),
            }
            Ok(())
        })?;
        // A janela ainda usa todas as texturas: este quadro fica para trás.
        let Some(texture) = written else { return Ok(()) };
        let frame = Frame { size, texture, captured_at: clock::now() };
        self.screen.publish(frame, Duration::ZERO);
        Ok(())
    }
}

fn samples_of(sample: &IMFSample) -> Result<Vec<f32>> {
    // SAFETY: a memória só é lida entre `Lock` e `Unlock`, dentro do tamanho informado.
    unsafe {
        let buffer = sample.ConvertToContiguousBuffer()?;
        let (mut start, mut len) = (std::ptr::null_mut(), 0);
        buffer.Lock(&raw mut start, None, Some(&raw mut len))?;
        let bytes = std::slice::from_raw_parts(start, len as usize);
        let samples = bytes.as_chunks::<4>().0.iter().map(|bytes| f32::from_le_bytes(*bytes));
        let samples = samples.collect();
        buffer.Unlock()?;
        Ok(samples)
    }
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::{Read, Write};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicU64};

    use super::*;

    /// Um fone de mentira, que toca no ritmo certo e guarda o que ouviu.
    #[derive(Default)]
    struct Ear {
        since: Mutex<Option<Instant>>,
        before: AtomicU64,
        pushed: AtomicU64,
        peak: Mutex<f32>,
    }

    impl Ear {
        fn played(&self) -> u64 {
            let running =
                lock(&self.since).map_or(0, |at| at.elapsed().as_micros() as u64 * 48 / 1000);
            let pushed = self.pushed.load(Ordering::Relaxed);
            (self.before.load(Ordering::Relaxed) + running).min(pushed)
        }
    }

    struct Heard(Arc<Ear>);

    impl Sound for Heard {
        fn free(&self) -> usize {
            let waiting = self.0.pushed.load(Ordering::Relaxed) - self.0.played();
            48_000 - (waiting as usize * 2).min(48_000)
        }

        fn push(&mut self, samples: &[f32]) -> usize {
            let len = samples.len().min(self.free()) / 2 * 2;
            self.0.pushed.fetch_add(len as u64 / 2, Ordering::Relaxed);
            let mut peak = lock(&self.0.peak);
            *peak = samples[..len].iter().fold(*peak, |peak, one| peak.max(one.abs()));
            len
        }

        fn played(&self) -> u64 {
            self.0.played()
        }

        fn clear(&mut self) {
            let played = self.0.played();
            self.0.pushed.store(played, Ordering::Relaxed);
            self.0.before.store(played, Ordering::Relaxed);
            let mut since = lock(&self.0.since);
            *since = since.map(|_| Instant::now());
        }

        fn hold(&mut self, on: bool) {
            let played = self.0.played();
            self.0.before.store(played, Ordering::Relaxed);
            *lock(&self.0.since) = (!on).then(Instant::now);
        }
    }

    fn sample(name: &str) -> (PathBuf, u64) {
        let path =
            PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/filmes/")).join(name);
        let size = std::fs::metadata(&path).expect("rode tools/film-test.ps1").len();
        (path, size)
    }

    fn film((path, size): &(PathBuf, u64)) -> Film {
        Film::open(path, *size).unwrap()
    }

    fn wait(player: &Player, what: &str, is_it: impl Fn(&Playback) -> bool) -> Duration {
        let started = Instant::now();
        loop {
            let state = player.state();
            if is_it(&state) {
                return started.elapsed();
            }
            assert!(state.trouble.is_none() || what == "problema", "{what}: {state:?}");
            assert!(started.elapsed() < Duration::from_secs(12), "{what}: {state:?}");
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// O que se salva da tela de alguém também abre no que o Windows usa, com som.
    #[test]
    #[ignore = "precisa dos clipes que `cargo test -p moment -- --ignored` faz"]
    fn saved_moments_play() {
        let (device, _) = create_device(None).unwrap();
        Screen::set_window_adapter(crate::gpu::card_of(&device).unwrap());
        for name in ["clipe-h264.mp4", "clipe-av1.mp4"] {
            let ear = Arc::new(Ear::default());
            let player = Player::open(film(&sample(name)), Box::new(Heard(ear.clone())));
            wait(&player, "abrir", |now| now.size.is_some());
            wait(&player, "andar", |now| now.position > Duration::from_millis(600));
            player.seek(Duration::from_secs(20));
            wait(&player, "pular", |now| now.position > Duration::from_millis(20_300));
            let state = player.state();
            let peak = *lock(&ear.peak);
            println!("{name}: {:?} de {:?}, som {peak:.2}", state.size, state.length);
            assert_eq!(state.size, Some((640, 360)), "{name}");
            assert!(state.length.abs_diff(Duration::from_secs(30)) < Duration::from_millis(300));
            assert!(peak > 0.05, "{name}: sem som");
        }
    }

    #[test]
    #[ignore = "precisa dos vídeos de tools/film-test.ps1"]
    fn every_format_plays_in_time_and_jumps() {
        let (device, _) = create_device(None).unwrap();
        Screen::set_window_adapter(crate::gpu::card_of(&device).unwrap());
        thread::scope(|all| {
            for name in [
                "h264.mp4",
                "fim.mp4",
                "celular.mov",
                "av1.mkv",
                "vp9.webm",
                "mudo.mp4",
                "grande.mp4",
            ] {
                if std::env::var("FILME").is_ok_and(|only| only != name) {
                    continue;
                }
                all.spawn(move || {
                    let ear = Arc::new(Ear::default());
                    let player = Player::open(film(&sample(name)), Box::new(Heard(ear.clone())));
                    let opened = wait(&player, "abrir", |now| now.size.is_some());
                    wait(&player, "andar", |now| now.position > Duration::from_millis(100));
                    let (from, at) = (player.state().position, Instant::now());
                    thread::sleep(Duration::from_secs(2));
                    let state = player.state();
                    let pace = (state.position - from).as_secs_f32() / at.elapsed().as_secs_f32();
                    let fps = player.screen.stats().fps;
                    player.seek(Duration::from_secs(5));
                    let jumped = wait(&player, "pular", |now| now.position > Duration::from_millis(5100));
                    player.pause(true);
                    wait(&player, "pausar", |now| now.paused);
                    thread::sleep(Duration::from_millis(60));
                    let held = player.state().position;
                    thread::sleep(Duration::from_millis(200));
                    assert_eq!(player.state().position, held, "{name}");
                    player.pause(false);
                    player.seek(Duration::from_millis(7500));
                    wait(&player, "acabar", |now| now.ended);
                    player.pause(false);
                    wait(&player, "recomeçar", |now| !now.ended && now.position < Duration::from_secs(1));
                    let peak = *lock(&ear.peak);
                    println!("{name}: {:?} de {:?}, aberto em {opened:?}, ritmo {pace:.3}, {fps:.0} FPS, pulo em {jumped:?}, som {peak:.2}", state.size, state.length);
                    assert!((0.97..1.03).contains(&pace), "{name}: {pace}");
                    assert!(fps > 27.0, "{name}: {fps}");
                    assert_eq!(peak > 0.05, name != "mudo.mp4", "{name}");
                });
            }
        });
    }

    #[test]
    #[ignore = "precisa dos vídeos de tools/film-test.ps1"]
    fn plays_while_the_file_still_arrives() {
        let (whole, size) = sample("h264.mp4");
        let path = whole.with_file_name("chegando.mp4.0.parcial");
        let mut from = File::open(&whole).unwrap();
        let mut to = File::create(&path).unwrap();
        let arriving = film(&(path.clone(), size));
        let done = Arc::new(AtomicBool::new(false));
        let ended = done.clone();
        // Chega inteiro em uns 6 segundos. O vídeo tem 8.
        let part = size.div_ceil(60) as usize;
        let writer = thread::spawn(move || {
            let mut block = vec![0; part];
            while let Ok(len @ 1..) = from.read(&mut block) {
                to.write_all(&block[..len]).unwrap();
                thread::sleep(Duration::from_millis(100));
            }
            ended.store(true, Ordering::Relaxed);
        });
        let player = Player::open(arriving, Box::new(Heard(Arc::default())));
        let first = wait(&player, "começar", |now| now.position > Duration::from_millis(500));
        assert!(!done.load(Ordering::Relaxed), "só começou depois de chegar: {first:?}");
        wait(&player, "acabar", |now| now.ended);
        writer.join().unwrap();
        // O nome provisório troca pelo definitivo com o vídeo aberto.
        std::fs::rename(&path, path.with_file_name("chegou.mp4")).unwrap();
        println!("começou em {first:?}");
    }

    #[test]
    #[ignore = "precisa dos vídeos de tools/film-test.ps1"]
    fn closing_never_hangs_and_junk_is_refused() {
        let path = sample("h264.mp4").0.with_file_name("lixo.mp4");
        std::fs::write(&path, vec![7; 100_000]).unwrap();
        let junk = Player::open(film(&(path.clone(), 100_000)), Box::new(Heard(Arc::default())));
        wait(&junk, "problema", |now| now.trouble.is_some());
        // Falta quase tudo, e ninguém mais manda.
        let half = Player::open(film(&(path, 1 << 30)), Box::new(Heard(Arc::default())));
        let state = half.state.clone();
        thread::sleep(Duration::from_millis(300));
        drop(half);
        let started = Instant::now();
        while Arc::strong_count(&state) > 1 {
            assert!(started.elapsed() < Duration::from_secs(5), "a leitura ficou presa");
            thread::sleep(Duration::from_millis(5));
        }
    }
}
