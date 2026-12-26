//! Telas, janelas e o som dos programas.

use std::ptr::null_mut;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchRetained};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AnyThread, DefinedClass, define_class, msg_send};
use objc2_core_audio_types::{AudioBuffer, AudioBufferList};
use objc2_core_graphics::{
    CGDisplayCopyDisplayMode, CGDisplayMode, CGMainDisplayID, CGPreflightScreenCaptureAccess,
    CGRequestScreenCaptureAccess,
};
use objc2_core_media::{CMSampleBuffer, CMTime};
use objc2_core_video::kCVPixelFormatType_32BGRA;
use objc2_foundation::{NSArray, NSError, NSObject, NSObjectProtocol};
use objc2_screen_capture_kit::{
    SCContentFilter, SCDisplay, SCRunningApplication, SCShareableContent, SCStream,
    SCStreamConfiguration, SCStreamDelegate, SCStreamOutput, SCStreamOutputType, SCWindow,
};

use crate::{Image, with_image};

/// Espera pelo sistema.
const TIMEOUT: Duration = Duration::from_secs(5);
/// De quanto em quanto tempo ver se a janela mudou de tamanho.
const LOOK_EVERY: Duration = Duration::from_millis(1500);
/// Janelas menores que isto são pedaços de outras.
const SMALLEST: f64 = 80.0;

/// O que mostrar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Display(u32),
    Window(u32),
}

/// Uma tela, ou uma janela aberta.
#[derive(Debug, Clone)]
pub struct Shown {
    pub target: Target,
    pub name: String,
    /// Em pontos da tela, e não nos do sistema.
    pub size: (u32, u32),
    pub hertz: u32,
    pub process: Option<u32>,
    pub is_primary: bool,
}

type OnImage = Box<dyn FnMut(Image<'_>) + Send>;
/// Amostras intercaladas, em dois canais.
type OnSound = Box<dyn FnMut(&[f32]) + Send>;

/// A pessoa já deixou gravar a tela. Se não, o sistema pergunta, uma vez só: depois, é nos Ajustes.
pub fn can_capture() -> bool {
    CGPreflightScreenCaptureAccess() || CGRequestScreenCaptureAccess()
}

/// Passa algo do sistema de uma thread para outra. O sistema só o lê.
struct Carried<T>(T);
// SAFETY: a lista do ScreenCaptureKit não muda depois de pronta, e pode ser lida de qualquer thread.
unsafe impl<T> Send for Carried<T> {}

fn content() -> Option<Retained<SCShareableContent>> {
    let (sender, answer) = channel();
    let done = RcBlock::new(move |content: *mut SCShareableContent, _: *mut NSError| {
        // SAFETY: o sistema entrega um objeto válido, ou nada.
        let _ = sender.send(Carried(unsafe { Retained::retain(content) }));
    });
    // SAFETY: o bloco vive até ser chamado.
    unsafe {
        SCShareableContent::getShareableContentExcludingDesktopWindows_onScreenWindowsOnly_completionHandler(
            true, true, &done,
        );
    }
    answer.recv_timeout(TIMEOUT).ok()?.0
}

fn whole(size: f64) -> u32 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let size = size.max(0.0).round() as u32;
    size
}

/// O tamanho de uma tela, quantos pontos dela cabem em um do sistema, e o ritmo.
fn mode(display: u32) -> ((u32, u32), f64, u32) {
    let mode = CGDisplayCopyDisplayMode(display);
    let mode = mode.as_deref();
    let size = (CGDisplayMode::pixel_width(mode), CGDisplayMode::pixel_height(mode));
    let points = CGDisplayMode::width(mode).max(1);
    #[allow(clippy::cast_precision_loss)]
    let scale = (size.0 as f64 / points as f64).max(1.0);
    let side = |side: usize| u32::try_from(side).unwrap_or(0);
    ((side(size.0), side(size.1)), scale, whole(CGDisplayMode::refresh_rate(mode)))
}

/// Telas primeiro, e depois as janelas à vista. Demora um instante: chame fora da janela.
pub fn shown() -> Vec<Shown> {
    if !can_capture() {
        return Vec::new();
    }
    let Some(content) = content() else { return Vec::new() };
    let mut all = Vec::new();
    // SAFETY: só leituras de objetos prontos.
    unsafe {
        let main = CGMainDisplayID();
        let (_, scale, _) = mode(main);
        for display in &content.displays() {
            let id = display.displayID();
            let (size, _, hertz) = mode(id);
            all.push(Shown {
                target: Target::Display(id),
                name: String::new(),
                size,
                hertz,
                process: None,
                is_primary: id == main,
            });
        }
        let mine = std::process::id();
        for window in &content.windows() {
            let Some(app) = window.owningApplication() else { continue };
            let process = u32::try_from(app.processID()).ok();
            let title = window.title().map(|title| title.to_string()).unwrap_or_default();
            let frame = window.frame().size;
            let is_real = window.windowLayer() == 0
                && process != Some(mine)
                && !title.trim().is_empty()
                && frame.width >= SMALLEST
                && frame.height >= SMALLEST;
            if is_real {
                all.push(Shown {
                    target: Target::Window(window.windowID()),
                    name: title,
                    size: (whole(frame.width * scale), whole(frame.height * scale)),
                    hertz: 0,
                    process,
                    is_primary: false,
                });
            }
        }
    }
    all
}

struct Ears {
    on_image: Mutex<Option<OnImage>>,
    on_sound: Mutex<Option<OnSound>>,
    /// Avisa que o sistema encerrou.
    ended: Sender<()>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "NekoyobuCaptura"]
    #[ivars = Ears]
    struct Taker;

    unsafe impl NSObjectProtocol for Taker {}

    unsafe impl SCStreamOutput for Taker {
        #[unsafe(method(stream:didOutputSampleBuffer:ofType:))]
        unsafe fn took(&self, _: &SCStream, sample: &CMSampleBuffer, kind: SCStreamOutputType) {
            let ears = self.ivars();
            if kind == SCStreamOutputType::Screen {
                if let Some(see) = &mut *lock(&ears.on_image) {
                    with_image(sample, see);
                }
            } else if kind == SCStreamOutputType::Audio
                && let Some(hear) = &mut *lock(&ears.on_sound)
            {
                with_sound(sample, hear);
            }
        }
    }

    unsafe impl SCStreamDelegate for Taker {
        #[unsafe(method(stream:didStopWithError:))]
        unsafe fn stopped(&self, _: &SCStream, _: &NSError) {
            let _ = self.ivars().ended.send(());
        }
    }
);

impl Taker {
    fn new(ears: Ears) -> Retained<Self> {
        let this = Self::alloc().set_ivars(ears);
        // SAFETY: o começo comum de um objeto.
        unsafe { msg_send![super(this), init] }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// O sistema entrega um canal por vez. Aqui eles vão intercalados.
fn with_sound(sample: &CMSampleBuffer, hear: &mut dyn FnMut(&[f32])) {
    /// O cabeçalho com o lugar de um segundo canal.
    #[repr(C)]
    struct Pair {
        list: AudioBufferList,
        second: AudioBuffer,
    }
    // SAFETY: só números e ponteiros, que podem começar zerados. O tamanho informado é o real, e o
    // bloco com as amostras é solto no fim.
    unsafe {
        let mut pair: Pair = std::mem::zeroed();
        let mut block = null_mut();
        let size = size_of::<Pair>();
        let status = sample.audio_buffer_list_with_retained_block_buffer(
            null_mut(),
            (&raw mut pair).cast(),
            size,
            None,
            None,
            0,
            &raw mut block,
        );
        if status != 0 {
            return;
        }
        let _block = std::ptr::NonNull::new(block)
            .map(|block| objc2_core_foundation::CFRetained::from_raw(block));
        let read = |buffer: &AudioBuffer| {
            let count = buffer.mDataByteSize as usize / size_of::<f32>();
            let data = buffer.mData.cast::<f32>().cast_const();
            if data.is_null() { &[][..] } else { std::slice::from_raw_parts(data, count) }
        };
        let first = read(&pair.list.mBuffers[0]);
        let mixed: Vec<f32> =
            match (pair.list.mNumberBuffers, pair.list.mBuffers[0].mNumberChannels) {
                (2, _) => {
                    first.iter().zip(read(&pair.second)).flat_map(|(a, b)| [*a, *b]).collect()
                }
                (1, 2) => first.to_vec(),
                (1, 1) => first.iter().flat_map(|a| [*a, *a]).collect(),
                _ => return,
            };
        hear(&mixed);
    }
}

/// O que captar.
#[derive(Clone, Copy)]
enum Wanted {
    Image(Target, u32),
    /// O som de um programa, ou de todos menos este.
    Sound(Option<u32>),
}

fn find_window(content: &SCShareableContent, id: u32) -> Option<Retained<SCWindow>> {
    // SAFETY: só leituras de objetos prontos.
    unsafe { content.windows().iter().find(|window| window.windowID() == id) }
}

fn find_display(content: &SCShareableContent, id: u32) -> Option<Retained<SCDisplay>> {
    // SAFETY: só leituras de objetos prontos.
    unsafe { content.displays().iter().find(|display| display.displayID() == id) }
}

fn window_size(window: &SCWindow) -> (u32, u32) {
    // SAFETY: só leituras de objetos prontos.
    let frame = unsafe { window.frame().size };
    let (_, scale, _) = mode(CGMainDisplayID());
    (whole(frame.width * scale), whole(frame.height * scale))
}

/// O filtro e a configuração de uma captura, e o tamanho da imagem.
type Plan = (Retained<SCContentFilter>, Retained<SCStreamConfiguration>, (u32, u32));

fn plan(wanted: Wanted) -> Option<Plan> {
    let content = content()?;
    let none = NSArray::<SCWindow>::new();
    // SAFETY: objetos novos, usados só por esta thread até a captura começar.
    unsafe {
        let setup = SCStreamConfiguration::new();
        setup.setQueueDepth(4);
        match wanted {
            Wanted::Image(target, fps) => {
                let (filter, size) = match target {
                    Target::Display(id) => {
                        let display = find_display(&content, id)?;
                        let filter = SCContentFilter::initWithDisplay_excludingWindows(
                            SCContentFilter::alloc(),
                            &display,
                            &none,
                        );
                        (filter, mode(id).0)
                    }
                    Target::Window(id) => {
                        let window = find_window(&content, id)?;
                        let filter = SCContentFilter::initWithDesktopIndependentWindow(
                            SCContentFilter::alloc(),
                            &window,
                        );
                        (filter, window_size(&window))
                    }
                };
                shape(&setup, size);
                setup.setPixelFormat(kCVPixelFormatType_32BGRA);
                let pace = i32::try_from(fps).unwrap_or(60).max(1);
                setup.setMinimumFrameInterval(CMTime::new(1, pace));
                setup.setShowsCursor(true);
                Some((filter, setup, size))
            }
            Wanted::Sound(only) => {
                let display = find_display(&content, CGMainDisplayID())
                    .or_else(|| content.displays().firstObject())?;
                let filter = match only {
                    Some(process) => {
                        let apps = content.applications();
                        let apps: Vec<_> = apps
                            .iter()
                            .filter(|app| u32::try_from(app.processID()) == Ok(process))
                            .collect();
                        let apps = NSArray::<SCRunningApplication>::from_retained_slice(&apps);
                        SCContentFilter::initWithDisplay_includingApplications_exceptingWindows(
                            SCContentFilter::alloc(),
                            &display,
                            &apps,
                            &none,
                        )
                    }
                    None => SCContentFilter::initWithDisplay_excludingWindows(
                        SCContentFilter::alloc(),
                        &display,
                        &none,
                    ),
                };
                setup.setCapturesAudio(true);
                setup.setExcludesCurrentProcessAudio(true);
                setup.setSampleRate(48_000);
                setup.setChannelCount(2);
                // A imagem vem junto de qualquer jeito: a menor, uma vez por segundo.
                shape(&setup, (16, 16));
                setup.setMinimumFrameInterval(CMTime::new(1, 1));
                Some((filter, setup, (16, 16)))
            }
        }
    }
}

fn shape(setup: &SCStreamConfiguration, size: (u32, u32)) {
    // SAFETY: só guarda dois números.
    unsafe {
        setup.setWidth(size.0.max(2) as usize);
        setup.setHeight(size.1.max(2) as usize);
    }
}

fn run(
    wanted: Wanted,
    (on_image, on_sound): (Option<OnImage>, Option<OnSound>),
    (ended, ending): (Sender<()>, &Receiver<()>),
    started: &Sender<Result<(), String>>,
) {
    let Some((filter, setup, mut size)) = plan(wanted) else {
        let _ = started.send(Err("o sistema não mostra mais esta fonte".into()));
        return;
    };
    let ears = Ears { on_image: Mutex::new(on_image), on_sound: Mutex::new(on_sound), ended };
    let taker = Taker::new(ears);
    let queue: DispatchRetained<DispatchQueue> = DispatchQueue::new("nekoyobu.captura", None);
    // SAFETY: os objetos vivem até a captura parar, no fim desta função.
    unsafe {
        let stream = SCStream::initWithFilter_configuration_delegate(
            SCStream::alloc(),
            &filter,
            &setup,
            Some(ProtocolObject::from_ref(&*taker)),
        );
        let kind = match wanted {
            Wanted::Image(..) => SCStreamOutputType::Screen,
            Wanted::Sound(_) => SCStreamOutputType::Audio,
        };
        let added = stream.addStreamOutput_type_sampleHandlerQueue_error(
            ProtocolObject::from_ref(&*taker),
            kind,
            Some(&queue),
        );
        if let Err(error) = added {
            let _ = started.send(Err(error.localizedDescription().to_string()));
            return;
        }
        let (sender, answer) = channel();
        let done = RcBlock::new(move |error: *mut NSError| {
            let trouble = error.as_ref().map(|error| error.localizedDescription().to_string());
            let _ = sender.send(trouble);
        });
        stream.startCaptureWithCompletionHandler(Some(&done));
        let trouble = answer
            .recv_timeout(TIMEOUT)
            .unwrap_or_else(|_| Some("o sistema não respondeu".to_owned()));
        let mut is_running = trouble.is_none();
        let _ = started.send(trouble.map_or(Ok(()), Err));
        while is_running {
            match ending.recv_timeout(LOOK_EVERY) {
                Ok(()) | Err(RecvTimeoutError::Disconnected) => is_running = false,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if !is_running {
                continue;
            }
            // Uma janela muda de tamanho. O sistema a espremeria na imagem de antes.
            let Wanted::Image(Target::Window(id), _) = wanted else { continue };
            let Some(content) = content() else { continue };
            let Some(window) = find_window(&content, id) else { continue };
            let now = window_size(&window);
            if now != size && now.0 > 1 && now.1 > 1 {
                size = now;
                shape(&setup, size);
                stream.updateConfiguration_completionHandler(&setup, None);
            }
        }
        // Quem recebe as imagens sabe por aqui que elas acabaram.
        lock(&taker.ivars().on_image).take();
        lock(&taker.ivars().on_sound).take();
        let (sender, answer) = channel::<()>();
        let done = RcBlock::new(move |_: *mut NSError| {
            let _ = sender.send(());
        });
        stream.stopCaptureWithCompletionHandler(Some(&done));
        let _ = answer.recv_timeout(Duration::from_secs(1));
    }
}

fn start(
    wanted: Wanted,
    to: (Option<OnImage>, Option<OnSound>),
) -> (Sender<()>, Receiver<Result<(), String>>) {
    let ((stop, ending), (sender, started)) = (channel(), channel());
    let ended = stop.clone();
    thread::spawn(move || run(wanted, to, (ended, &ending), &sender));
    (stop, started)
}

/// Captura em andamento. Descartar encerra.
pub struct Capture(Sender<()>);

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

impl Capture {
    /// `on_image` roda em uma thread do sistema, e precisa ser breve. Ele é descartado quando a
    /// captura acaba, por pedido, porque a janela fechou ou por uma falha.
    pub fn start(
        target: Target,
        fps: u32,
        on_image: impl FnMut(Image<'_>) + Send + 'static,
    ) -> Self {
        let (stop, _) = start(Wanted::Image(target, fps), (Some(Box::new(on_image)), None));
        Self(stop)
    }
}

/// O som dos programas. Descartar encerra.
pub struct Listening(Sender<()>);

impl Drop for Listening {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

impl Listening {
    /// O som de um programa ou, sem `only`, de todos menos este. 48 kHz, em dois canais.
    ///
    /// # Errors
    /// Quando a pessoa não deixou, ou o sistema recusa.
    pub fn start(
        only: Option<u32>,
        on_sound: impl FnMut(&[f32]) + Send + 'static,
    ) -> Result<Self, String> {
        if !can_capture() {
            return Err("sem permissão para gravar a tela e o som".into());
        }
        let (stop, started) = start(Wanted::Sound(only), (None, Some(Box::new(on_sound))));
        started.recv_timeout(TIMEOUT * 3).map_err(|_| "o sistema não respondeu".to_owned())??;
        Ok(Self(stop))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    /// Precisa da permissão de gravar a tela, que os computadores do GitHub dão ao terminal.
    #[test]
    #[ignore = "usa a tela deste computador"]
    fn a_screen_and_a_window_are_seen() {
        let all = shown();
        for one in &all {
            println!("{one:?}");
        }
        let screen = all.iter().find(|one| one.is_primary).expect("nenhuma tela");
        assert!(screen.size.0 >= 640 && matches!(screen.target, Target::Display(_)));
        let window = all.iter().find(|one| matches!(one.target, Target::Window(_)));
        for one in [Some(screen), window].into_iter().flatten() {
            let (count, size) = (Arc::new(AtomicU32::new(0)), Arc::new(Mutex::new((0, 0))));
            let (seen, last) = (count.clone(), size.clone());
            let capture = Capture::start(one.target, 30, move |image| {
                assert!(image.data.len() >= image.pitch * (image.size.1 as usize - 1));
                seen.fetch_add(1, Ordering::Relaxed);
                *lock(&last) = image.size;
            });
            thread::sleep(Duration::from_secs(3));
            println!(
                "{:?}: {} imagens de {:?}",
                one.target,
                count.load(Ordering::Relaxed),
                lock(&size)
            );
            assert!(count.load(Ordering::Relaxed) > 0, "nenhuma imagem");
            assert_eq!(*lock(&size), one.size);
            drop(capture);
        }
    }

    #[test]
    #[ignore = "usa o som deste computador"]
    fn the_sound_of_programs_arrives() {
        let count = Arc::new(AtomicU32::new(0));
        let heard = count.clone();
        let listening = Listening::start(None, move |samples| {
            heard.fetch_add(u32::try_from(samples.len() / 2).unwrap_or(0), Ordering::Relaxed);
        });
        let listening = listening.unwrap();
        thread::sleep(Duration::from_secs(3));
        drop(listening);
        println!("{} amostras em 3 s", count.load(Ordering::Relaxed));
        // Sem nada tocando, o sistema manda silêncio no mesmo ritmo.
        assert!(count.load(Ordering::Relaxed) > 90_000);
    }
}
