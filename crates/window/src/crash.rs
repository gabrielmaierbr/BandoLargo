//! Falhas que o Rust não vê, como um defeito no driver de vídeo, e por onde o programa passava.
#![allow(unsafe_code)] // Só o sistema avisa, e em um programa que já não vai bem.

use std::sync::OnceLock;

/// O que fazer com a descrição da falha. Depois, o programa fecha.
type Report = fn(&str);

static REPORT: OnceLock<Report> = OnceLock::new();

#[cfg(windows)]
mod system {
    use std::ffi::c_void;
    use std::fmt::Write;
    use std::sync::atomic::{AtomicBool, Ordering};

    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::Diagnostics::Debug::{
        EXCEPTION_POINTERS, RtlCaptureStackBackTrace, SetUnhandledExceptionFilter,
    };
    use windows::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        GetModuleFileNameW, GetModuleHandleExW,
    };
    use windows::core::PCWSTR;

    const EXCEPTION_EXECUTE_HANDLER: i32 = 1;
    const MOST: usize = 48;

    /// A peça em que o endereço está, e a distância até o começo dela. É igual em todo computador.
    fn place(address: *const c_void) -> String {
        let mut module = HMODULE::default();
        let mut name = [0_u16; 260];
        // SAFETY: o endereço só é comparado com os das peças carregadas, e o nome cabe no espaço dado.
        let len = unsafe {
            let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS
                | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
            if GetModuleHandleExW(flags, PCWSTR(address.cast()), &raw mut module).is_err() {
                return format!("{address:p}");
            }
            GetModuleFileNameW(Some(module), &mut name) as usize
        };
        let path = String::from_utf16_lossy(&name[..len]);
        let file = path.rsplit('\\').next().unwrap_or_default();
        format!("{file}+0x{:x}", address as usize - module.0 as usize)
    }

    pub fn frames() -> String {
        let mut found = [std::ptr::null_mut::<c_void>(); MOST];
        // SAFETY: escreve no máximo o que cabe em `found`.
        let count = unsafe { RtlCaptureStackBackTrace(1, &mut found, None) };
        found[..usize::from(count)].iter().fold(String::new(), |mut all, address| {
            let _ = writeln!(all, "  {}", place(*address));
            all
        })
    }

    pub fn arm() {
        // SAFETY: a função existe enquanto o programa existir.
        unsafe { SetUnhandledExceptionFilter(Some(failed)) };
    }

    unsafe extern "system" fn failed(pointers: *const EXCEPTION_POINTERS) -> i32 {
        static ONCE: AtomicBool = AtomicBool::new(false);
        if !ONCE.swap(true, Ordering::SeqCst) {
            // SAFETY: o Windows entrega ponteiros válidos durante a chamada.
            let record = unsafe { pointers.as_ref().and_then(|it| it.ExceptionRecord.as_ref()) };
            let words = record.map_or_else(String::new, |record| {
                let code = record.ExceptionCode.0;
                let name = match code.cast_unsigned() {
                    0xC000_0005 => "acesso inválido à memória",
                    0xC000_001D => "instrução inválida",
                    0xC000_0094 => "divisão por zero",
                    0xC000_00FD => "pilha cheia",
                    0xC000_0374 => "memória corrompida",
                    _ => "exceção do sistema",
                };
                format!("{name} (0x{code:08X}) em {}", place(record.ExceptionAddress))
            });
            if let Some(report) = super::REPORT.get() {
                report(&words);
            }
        }
        EXCEPTION_EXECUTE_HANDLER
    }
}

#[cfg(not(windows))]
mod system {
    use std::sync::atomic::{AtomicBool, Ordering};

    const SIGNALS: [libc::c_int; 5] =
        [libc::SIGSEGV, libc::SIGBUS, libc::SIGILL, libc::SIGFPE, libc::SIGABRT];

    pub fn frames() -> String {
        std::backtrace::Backtrace::force_capture().to_string()
    }

    pub fn arm() {
        for signal in SIGNALS {
            // SAFETY: a estrutura começa zerada, como o sistema pede, e a função existe enquanto o
            // programa existir. Roda na pilha reservada, para valer também com a normal cheia.
            unsafe {
                let mut action: libc::sigaction = std::mem::zeroed();
                action.sa_sigaction = failed as *const () as usize;
                action.sa_flags = libc::SA_SIGINFO | libc::SA_ONSTACK;
                libc::sigaction(signal, &raw const action, std::ptr::null_mut());
            }
        }
    }

    extern "C" fn failed(signal: libc::c_int, info: *mut libc::siginfo_t, _: *mut libc::c_void) {
        static ONCE: AtomicBool = AtomicBool::new(false);
        // Se contar a falha também falhar, o sistema encerra o programa.
        // SAFETY: funções próprias para este momento, e o ponteiro vem do sistema.
        let address = unsafe {
            libc::signal(signal, libc::SIG_DFL);
            libc::alarm(5);
            info.as_ref().map_or(0, |info| info.si_addr() as usize)
        };
        if !ONCE.swap(true, Ordering::SeqCst)
            && let Some(report) = super::REPORT.get()
        {
            let name = match signal {
                libc::SIGSEGV | libc::SIGBUS => "acesso inválido à memória",
                libc::SIGILL => "instrução inválida",
                libc::SIGFPE => "conta inválida",
                _ => "encerrado por uma peça do sistema",
            };
            report(&format!("{name} (sinal {signal}) em 0x{address:x}"));
        }
        // SAFETY: com o padrão de volta, o mesmo sinal encerra o programa.
        unsafe { libc::raise(signal) };
    }
}

/// Por onde o programa passava, do mais recente ao mais antigo.
pub fn frames() -> String {
    system::frames()
}

/// Chama `report` quando o programa for derrubado por algo de fora do Rust.
pub fn watch(report: Report) {
    if REPORT.set(report).is_ok() {
        system::arm();
    }
}

/// Derruba o programa como um driver com defeito faria. Só para provar que a janela aparece.
#[doc(hidden)]
pub fn fail() {
    // SAFETY: não é segura, e é esse o motivo de existir: o sistema recusa a escrita no endereço 8.
    unsafe { std::ptr::write_volatile(std::ptr::without_provenance_mut::<u8>(8), 1) };
}
