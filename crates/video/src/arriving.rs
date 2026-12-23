//! Arquivo lido enquanto ainda chega: quem lê adiante do que já veio espera.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::fs::File;
use std::os::windows::fs::FileExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{E_ABORT, E_FAIL, E_NOTIMPL, S_FALSE, S_OK};
use windows::Win32::System::Com::{
    ISequentialStream_Impl, IStream, IStream_Impl, LOCKTYPE, STATFLAG, STATSTG, STGC, STGTY_STREAM,
    STREAM_SEEK, STREAM_SEEK_CUR, STREAM_SEEK_SET,
};
use windows::core::{Error, HRESULT, Ref, Result, implement};

/// Intervalo entre as conferências do que chegou.
const CHECK: Duration = Duration::from_millis(15);

#[derive(Default)]
pub struct Gate {
    /// Quem assiste desistiu. Uma leitura à espera termina.
    pub closed: AtomicBool,
    /// Há uma leitura à espera.
    pub waiting: AtomicBool,
}

#[implement(IStream)]
pub struct Arriving {
    file: File,
    size: u64,
    at: Mutex<u64>,
    gate: Arc<Gate>,
}

impl Arriving {
    pub const fn new(file: File, size: u64, gate: Arc<Gate>) -> Self {
        Self { file, size, at: Mutex::new(0), gate }
    }

    /// Espera até `end` chegar.
    fn wait(&self, end: u64) -> bool {
        let has = || self.file.metadata().is_ok_and(|now| now.len() >= end);
        let mut is_here = has();
        while !is_here && !self.gate.closed.load(Ordering::Relaxed) {
            self.gate.waiting.store(true, Ordering::Relaxed);
            thread::sleep(CHECK);
            is_here = has();
        }
        self.gate.waiting.store(false, Ordering::Relaxed);
        is_here
    }
}

impl ISequentialStream_Impl for Arriving_Impl {
    fn Read(&self, target: *mut c_void, len: u32, read: *mut u32) -> HRESULT {
        let mut at = self.at.lock().unwrap_or_else(PoisonError::into_inner);
        let wanted = u64::from(len).min(self.size.saturating_sub(*at));
        if !self.wait(*at + wanted) {
            return E_ABORT;
        }
        // SAFETY: quem chama garante `len` bytes em `target`.
        let target = unsafe {
            target.cast::<u8>().write_bytes(0, len as usize);
            std::slice::from_raw_parts_mut(target.cast::<u8>(), wanted as usize)
        };
        let mut done = 0;
        while done < target.len() {
            match self.file.seek_read(&mut target[done..], *at) {
                Ok(0) => break,
                Ok(count) => {
                    done += count;
                    *at += count as u64;
                }
                Err(_) => return E_FAIL,
            }
        }
        if !read.is_null() {
            // SAFETY: não é nulo, e quem chama garante o destino.
            unsafe { *read = done as u32 };
        }
        if done == len as usize { S_OK } else { S_FALSE }
    }

    fn Write(&self, _: *const c_void, _: u32, _: *mut u32) -> HRESULT {
        E_NOTIMPL
    }
}

impl IStream_Impl for Arriving_Impl {
    fn Seek(&self, by: i64, from: STREAM_SEEK, new: *mut u64) -> Result<()> {
        let mut at = self.at.lock().unwrap_or_else(PoisonError::into_inner);
        let start = match from {
            STREAM_SEEK_SET => 0,
            STREAM_SEEK_CUR => *at,
            _ => self.size,
        };
        *at = start.checked_add_signed(by).ok_or_else(|| Error::from(E_FAIL))?;
        if !new.is_null() {
            // SAFETY: não é nulo, e quem chama garante o destino.
            unsafe { *new = *at };
        }
        Ok(())
    }

    fn SetSize(&self, _: u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn CopyTo(&self, _: Ref<'_, IStream>, _: u64, _: *mut u64, _: *mut u64) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Commit(&self, _: &STGC) -> Result<()> {
        Ok(())
    }

    fn Revert(&self) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn LockRegion(&self, _: u64, _: u64, _: &LOCKTYPE) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Stat(&self, target: *mut STATSTG, _: &STATFLAG) -> Result<()> {
        if target.is_null() {
            return Err(E_FAIL.into());
        }
        let about =
            STATSTG { r#type: STGTY_STREAM.0 as u32, cbSize: self.size, ..STATSTG::default() };
        // SAFETY: não é nulo, e quem chama garante o destino.
        unsafe { target.write(about) };
        Ok(())
    }

    fn Clone(&self) -> Result<IStream> {
        Err(E_NOTIMPL.into())
    }
}
