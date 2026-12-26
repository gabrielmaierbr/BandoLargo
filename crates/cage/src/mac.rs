//! O processo tira as próprias permissões antes de ler o primeiro pacote, e não tem como tê-las de
//! volta: a caixa de areia do sistema nega tudo o que ele ainda não tem aberto.

use std::ffi::{CStr, c_char, c_int};
use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;
use std::process::{Child, Command, Stdio};

/// O processo preso. Descartar o encerra.
#[derive(Debug)]
pub struct Cage(Child);

impl Drop for Cage {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Cage {
    /// Começa outra cópia deste programa com `word`, e nada mais.
    ///
    /// # Errors
    /// Quando o processo não começa.
    pub fn start(word: &str) -> io::Result<Self> {
        let child = Command::new(std::env::current_exe()?)
            .arg(word)
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        Ok(Self(child))
    }

    /// Por onde se fala com ele, e por onde ele responde. Só na primeira vez.
    pub fn pipes(&mut self) -> Option<(File, File)> {
        let (to, from) = self.0.stdin.take().zip(self.0.stdout.take())?;
        Some((File::from(OwnedFd::from(to)), File::from(OwnedFd::from(from))))
    }
}

unsafe extern "C" {
    // Antiga, mas é a que os navegadores usam: a nova só vale para o programa inteiro.
    fn sandbox_init(profile: *const c_char, flags: u64, error: *mut *mut c_char) -> c_int;
}

/// Nada é permitido. O que já está aberto, os dois canos, continua valendo.
const RULES: &CStr = c"(version 1)(deny default)";

/// Tira as permissões deste processo, para sempre. Falso se o sistema não deixou: nada de fora deve
/// ser aberto aqui.
pub fn confine() -> bool {
    let limit = |kind, most| {
        let limit = libc::rlimit { rlim_cur: most, rlim_max: most };
        // SAFETY: a estrutura vive durante a chamada.
        unsafe { libc::setrlimit(kind, &raw const limit) == 0 }
    };
    let has_limits = limit(libc::RLIMIT_CORE, 0) && limit(libc::RLIMIT_FSIZE, 0);
    // SAFETY: as regras vivem durante a chamada. Só este processo muda.
    unsafe {
        for file in 3..256 {
            libc::close(file);
        }
        has_limits && sandbox_init(RULES.as_ptr(), 0, std::ptr::null_mut()) == 0
    }
}
