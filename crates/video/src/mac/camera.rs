//! Webcam, pelo AVFoundation.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use nekoyobu_clock as clock;
use nekoyobu_mac::{Image, Lens, Trouble, eyes};

use super::cast::raw;
use super::picture::{Ring, Scaler};
use super::publisher::Intake;
use crate::codec::{CameraInfo, CameraTrouble};
use crate::{Frame, Quality, Screen};

/// Sem imagem por este tempo, a câmera parou.
const TIMEOUT: Duration = Duration::from_secs(4);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// O que a câmera divide com quem a usa.
#[derive(Default)]
pub struct Shared {
    closed: AtomicBool,
    /// Tamanho da imagem, depois de aberta.
    size: Mutex<Option<(u32, u32)>>,
    trouble: Mutex<Option<CameraTrouble>>,
    intake: Mutex<Option<Intake>>,
    seen: Mutex<Option<Instant>>,
}

impl Shared {
    /// Passa a mandar as imagens também para o codificador, no lugar do anterior.
    pub fn connect(&self, intake: Intake) {
        *lock(&self.intake) = Some(intake);
    }
}

/// Câmera ligada. Descartar a desliga.
pub struct Camera {
    pub(crate) shared: Arc<Shared>,
    pub(crate) quality: Quality,
}

pub fn cameras() -> Vec<CameraInfo> {
    eyes().into_iter().map(|eye| CameraInfo { id: eye.id, name: eye.name }).collect()
}

impl Camera {
    /// Liga a câmera e mostra a imagem em `screen`. `id` vem de [`cameras`].
    pub fn open(id: String, quality: Quality, screen: Arc<Screen>) -> Self {
        let shared = Arc::new(Shared::default());
        let mine = shared.clone();
        thread::spawn(move || {
            if let Err(trouble) = run(&id, quality, &mine, &screen)
                && !mine.closed.load(Ordering::Relaxed)
            {
                *lock(&mine.trouble) = Some(trouble);
            }
            *lock(&mine.intake) = None;
        });
        Self { shared, quality }
    }

    /// Tamanho do vídeo a enviar. `None` enquanto a câmera não abriu.
    pub fn output(&self) -> Option<(u32, u32)> {
        lock(&self.shared.size).map(|size| {
            let (width, height) = self.quality.output(size);
            // Os codificadores trabalham em blocos. Fora disto, sobraria uma faixa na borda.
            (width & !7, height & !7)
        })
    }

    /// Por que a câmera parou ou não abriu.
    pub fn trouble(&self) -> Option<CameraTrouble> {
        lock(&self.shared.trouble).clone()
    }
}

impl Drop for Camera {
    fn drop(&mut self) {
        // A thread percebe em seguida e desliga o aparelho.
        self.shared.closed.store(true, Ordering::Relaxed);
    }
}

fn run(
    id: &str,
    quality: Quality,
    shared: &Arc<Shared>,
    screen: &Arc<Screen>,
) -> Result<(), CameraTrouble> {
    let (mine, screen) = (shared.clone(), screen.clone());
    let (mut ring, mut scaler) = (Ring::new(), Scaler::default());
    let on_image = move |image: Image<'_>| {
        let (raw, captured_at) = (raw(image), clock::now());
        if !raw.is_whole() {
            return;
        }
        *lock(&mine.seen) = Some(Instant::now());
        *lock(&mine.size) = Some(raw.size);
        if let Some(intake) = &mut *lock(&mine.intake) {
            intake.push(raw);
        }
        let size = raw.size;
        // A janela ainda usa todas: esta fica para trás.
        let drawn = ring.write(size, |target| scaler.copy(raw, None, size, target));
        if let Ok(Some(texture)) = drawn {
            let delay = Duration::from_nanos(clock::now().saturating_sub(captured_at));
            screen.publish(Frame { size, texture, captured_at }, delay);
        }
    };
    let wanted = (quality.height.unwrap_or(1080), quality.fps);
    let lens = Lens::open(id, wanted, on_image).map_err(|trouble| match trouble {
        Trouble::Blocked => CameraTrouble::Blocked,
        Trouble::Gone => CameraTrouble::Gone,
        Trouble::Failed(reason) => CameraTrouble::Failed(reason),
    })?;
    let opened = Instant::now();
    while !shared.closed.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(50));
        let last = lock(&shared.seen).unwrap_or(opened);
        if last.elapsed() > TIMEOUT || !lens.is_there() {
            return Err(CameraTrouble::Gone);
        }
    }
    Ok(())
}
