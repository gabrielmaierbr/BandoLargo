//! Microfones, fones e caixas, pelo Core Audio.
//!
//! As filas de som do sistema convertem o ritmo sozinhas: um fone sem fio, que capta em 16 ou 24 kHz,
//! chega aqui em 48 kHz como os outros.
#![allow(non_snake_case)] // Os nomes são os da Apple.

use std::ffi::c_void;
use std::ptr::{NonNull, null, null_mut};

use objc2_core_foundation::{CFRetained, CFString};

const RATE: f64 = 48_000.0;
const SYSTEM: u32 = 1;

const fn code(name: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*name)
}

#[repr(C)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

#[repr(C)]
struct Format {
    rate: f64,
    id: u32,
    flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels: u32,
    bits: u32,
    reserved: u32,
}

#[repr(C)]
struct Buffer {
    capacity: u32,
    data: *mut c_void,
    size: u32,
    // O resto só interessa ao sistema.
}

type Queue = *mut c_void;
type OnInput = extern "C" fn(*mut c_void, Queue, *mut Buffer, *const c_void, u32, *const c_void);
type OnOutput = extern "C" fn(*mut c_void, Queue, *mut Buffer);

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyDataSize(
        object: u32,
        address: *const Address,
        size: u32,
        qualifier: *const c_void,
        out: *mut u32,
    ) -> i32;
    fn AudioObjectGetPropertyData(
        object: u32,
        address: *const Address,
        size: u32,
        qualifier: *const c_void,
        length: *mut u32,
        out: *mut c_void,
    ) -> i32;
}

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C" {
    fn AudioQueueNewInput(
        format: *const Format,
        call: OnInput,
        user: *mut c_void,
        run_loop: *const c_void,
        mode: *const c_void,
        flags: u32,
        queue: *mut Queue,
    ) -> i32;
    fn AudioQueueNewOutput(
        format: *const Format,
        call: OnOutput,
        user: *mut c_void,
        run_loop: *const c_void,
        mode: *const c_void,
        flags: u32,
        queue: *mut Queue,
    ) -> i32;
    fn AudioQueueAllocateBuffer(queue: Queue, size: u32, buffer: *mut *mut Buffer) -> i32;
    fn AudioQueueEnqueueBuffer(
        queue: Queue,
        buffer: *mut Buffer,
        packets: u32,
        about: *const c_void,
    ) -> i32;
    fn AudioQueueSetProperty(queue: Queue, id: u32, data: *const c_void, size: u32) -> i32;
    fn AudioQueueStart(queue: Queue, at: *const c_void) -> i32;
    fn AudioQueueStop(queue: Queue, now: u8) -> i32;
    fn AudioQueueDispose(queue: Queue, now: u8) -> i32;
}

/// Um aparelho. `id` não muda ao desligar e ligar de novo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plug {
    pub id: String,
    pub name: String,
}

fn numbers(object: u32, selector: &[u8; 4], scope: &[u8; 4]) -> Vec<u32> {
    let address = Address { selector: code(selector), scope: code(scope), element: 0 };
    let mut size = 0;
    // SAFETY: o tamanho lido é o que cabe na lista, e volta com quanto foi escrito.
    unsafe {
        if AudioObjectGetPropertyDataSize(object, &raw const address, 0, null(), &raw mut size) != 0
        {
            return Vec::new();
        }
        let mut all = vec![0_u32; size as usize / 4];
        let to = all.as_mut_ptr().cast();
        let status =
            AudioObjectGetPropertyData(object, &raw const address, 0, null(), &raw mut size, to);
        if status != 0 {
            return Vec::new();
        }
        all.truncate(size as usize / 4);
        all
    }
}

fn words(object: u32, selector: &[u8; 4]) -> Option<String> {
    let address = Address { selector: code(selector), scope: code(b"glob"), element: 0 };
    let mut text: *mut CFString = null_mut();
    let mut size = u32::try_from(size_of_val(&text)).ok()?;
    // SAFETY: o sistema escreve um texto que passa a ser nosso, e que se solta no fim.
    unsafe {
        let to = (&raw mut text).cast();
        let status =
            AudioObjectGetPropertyData(object, &raw const address, 0, null(), &raw mut size, to);
        let text = NonNull::new(text).filter(|_| status == 0)?;
        Some(CFRetained::from_raw(text).to_string())
    }
}

const fn side(is_input: bool) -> &'static [u8; 4] {
    if is_input { b"inpt" } else { b"outp" }
}

/// Os que captam, ou os que tocam.
pub fn plugs(is_input: bool) -> Vec<Plug> {
    let all = numbers(SYSTEM, b"dev#", b"glob").into_iter();
    all.filter(|device| !numbers(*device, b"stm#", side(is_input)).is_empty())
        .filter_map(|device| {
            Some(Plug { id: words(device, b"uid ")?, name: words(device, b"lnam")? })
        })
        .collect()
}

/// O que o sistema usa agora.
pub fn usual(is_input: bool) -> Option<String> {
    let selector = if is_input { b"dIn " } else { b"dOut" };
    let device = *numbers(SYSTEM, selector, b"glob").first()?;
    words(device, b"uid ")
}

pub fn is_there(id: &str) -> bool {
    let all = numbers(SYSTEM, b"dev#", b"glob");
    all.into_iter().any(|device| words(device, b"uid ").as_deref() == Some(id))
}

type Taker = Box<dyn FnMut(&[f32]) + Send>;
type Filler = Box<dyn FnMut(&mut [f32]) + Send>;

/// Recebe ou preenche amostras intercaladas.
enum Work {
    Take(Taker),
    Fill(Filler),
}

extern "C" fn take(
    user: *mut c_void,
    queue: Queue,
    buffer: *mut Buffer,
    _: *const c_void,
    _: u32,
    _: *const c_void,
) {
    // SAFETY: `user` é o trabalho desta fila, que só some depois de ela parar. O sistema chama daqui
    // uma vez de cada vez, e o tamanho informado é o das amostras que ele escreveu.
    unsafe {
        let (work, about) = (&mut *user.cast::<Work>(), &*buffer);
        if let Work::Take(work) = work {
            let count = about.size as usize / size_of::<f32>();
            work(std::slice::from_raw_parts(about.data.cast::<f32>(), count));
        }
        AudioQueueEnqueueBuffer(queue, buffer, 0, null());
    }
}

extern "C" fn fill(user: *mut c_void, queue: Queue, buffer: *mut Buffer) {
    // SAFETY: o mesmo de `take`. O espaço é o que foi pedido ao abrir.
    unsafe {
        let (work, about) = (&mut *user.cast::<Work>(), &mut *buffer);
        if let Work::Fill(work) = work {
            let count = about.capacity as usize / size_of::<f32>();
            work(std::slice::from_raw_parts_mut(about.data.cast::<f32>(), count));
        }
        about.size = about.capacity;
        AudioQueueEnqueueBuffer(queue, buffer, 0, null());
    }
}

/// Um aparelho aberto. Descartar o fecha.
pub struct Line {
    queue: Queue,
    work: *mut Work,
}

// SAFETY: a fila pode ser parada de qualquer thread, e o trabalho só é solto depois disso.
unsafe impl Send for Line {}

impl Drop for Line {
    fn drop(&mut self) {
        // SAFETY: parar agora espera o que estiver rodando. Depois, ninguém mais usa o trabalho.
        unsafe {
            AudioQueueStop(self.queue, 1);
            AudioQueueDispose(self.queue, 1);
            drop(Box::from_raw(self.work));
        }
    }
}

impl Line {
    /// Capta em um canal. `device` vem de [`plugs`]. Cada volta tem `frames` amostras.
    ///
    /// # Errors
    /// Quando o aparelho não abre.
    pub fn take(
        device: Option<&str>,
        (frames, count): (usize, usize),
        work: impl FnMut(&[f32]) + Send + 'static,
    ) -> Result<Self, String> {
        Self::open(device, 1, (frames, count), Work::Take(Box::new(work)))
    }

    /// Toca em dois canais, com `count` voltas na fila.
    ///
    /// # Errors
    /// Quando o aparelho não abre.
    pub fn fill(
        device: Option<&str>,
        (frames, count): (usize, usize),
        work: impl FnMut(&mut [f32]) + Send + 'static,
    ) -> Result<Self, String> {
        Self::open(device, 2, (frames, count), Work::Fill(Box::new(work)))
    }

    fn open(
        device: Option<&str>,
        channels: u32,
        (frames, count): (usize, usize),
        work: Work,
    ) -> Result<Self, String> {
        // Números quebrados, colados.
        let format = Format {
            rate: RATE,
            id: code(b"lpcm"),
            flags: 1 | 8,
            bytes_per_packet: 4 * channels,
            frames_per_packet: 1,
            bytes_per_frame: 4 * channels,
            channels,
            bits: 32,
            reserved: 0,
        };
        let is_input = matches!(work, Work::Take(_));
        let work = Box::into_raw(Box::new(work));
        let mut queue = null_mut();
        let check = |status: i32, what: &str| {
            if status == 0 { Ok(()) } else { Err(format!("{what}: {status}")) }
        };
        // SAFETY: o formato vive durante a chamada, e `work` até a fila acabar, em `drop`.
        unsafe {
            let (user, format) = (work.cast(), &raw const format);
            let status = if is_input {
                AudioQueueNewInput(format, take, user, null(), null(), 0, &raw mut queue)
            } else {
                AudioQueueNewOutput(format, fill, user, null(), null(), 0, &raw mut queue)
            };
            if status != 0 {
                drop(Box::from_raw(work));
                return Err(format!("som: {status}"));
            }
            let line = Self { queue, work };
            if let Some(device) = device {
                let name = CFString::from_str(device);
                let name: *const CFString = &raw const *name;
                let size = u32::try_from(size_of_val(&name)).unwrap_or(8);
                let status =
                    AudioQueueSetProperty(queue, code(b"aqcd"), (&raw const name).cast(), size);
                check(status, "aparelho")?;
            }
            let size = u32::try_from(frames * 4).unwrap_or(1920) * channels;
            for _ in 0..count {
                let mut buffer = null_mut();
                check(AudioQueueAllocateBuffer(queue, size, &raw mut buffer), "memória")?;
                if is_input {
                    check(AudioQueueEnqueueBuffer(queue, buffer, 0, null()), "fila")?;
                } else {
                    fill(user, queue, buffer);
                }
            }
            check(AudioQueueStart(queue, null()), "começar")?;
            Ok(line)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use super::*;

    #[test]
    fn devices_have_names_and_the_usual_one_is_among_them() {
        for is_input in [true, false] {
            let all = plugs(is_input);
            println!("{all:?}, em uso {:?}", usual(is_input));
            assert!(all.iter().all(|plug| is_there(&plug.id) && !plug.name.is_empty()));
            // Um computador de testes pode não ter nenhum.
            if let Some(usual) = usual(is_input).filter(|_| !all.is_empty()) {
                assert!(all.iter().any(|plug| plug.id == usual));
            }
        }
        assert!(!is_there("nenhum"));
    }

    #[test]
    fn a_speaker_asks_for_sound_at_the_right_pace() {
        if plugs(false).is_empty() {
            return;
        }
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let line = Line::fill(None, (480, 3), move |samples| {
            samples.fill(0.0);
            count.fetch_add(samples.len() / 2, Ordering::Relaxed);
        });
        let line = line.unwrap();
        std::thread::sleep(Duration::from_secs(1));
        drop(line);
        let asked = asked.load(Ordering::Relaxed);
        println!("{asked} amostras em um segundo");
        assert!((36_000..64_000).contains(&asked), "{asked}");
    }
}
