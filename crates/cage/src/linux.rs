//! O processo tira as próprias permissões antes de ler o primeiro pacote, e não tem como tê-las de
//! volta: `seccomp` só deixa passar ler, escrever e pedir memória.

use std::fs::File;
use std::os::fd::OwnedFd;
use std::process::{Child, Command, Stdio};
use std::{io, mem};

const MEMORY: u64 = 1 << 30;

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
        // O próprio arquivo já aberto: dentro de um AppImage, o caminho dele pode sumir.
        let child = Command::new("/proc/self/exe")
            .arg(word)
            .env_clear()
            // As bibliotecas de dentro do AppImage.
            .envs(std::env::var_os("LD_LIBRARY_PATH").map(|it| ("LD_LIBRARY_PATH", it)))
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

/// O que ainda dá para pedir ao sistema: conversar pelos canos já abertos, e memória.
const ALLOWED: [libc::c_long; 19] = [
    libc::SYS_read,
    libc::SYS_write,
    libc::SYS_readv,
    libc::SYS_writev,
    libc::SYS_mmap,
    libc::SYS_munmap,
    libc::SYS_mremap,
    libc::SYS_madvise,
    libc::SYS_brk,
    libc::SYS_futex,
    libc::SYS_clock_gettime,
    libc::SYS_getrandom,
    libc::SYS_rt_sigreturn,
    libc::SYS_rt_sigprocmask,
    libc::SYS_sigaltstack,
    libc::SYS_sched_yield,
    libc::SYS_restart_syscall,
    libc::SYS_exit,
    libc::SYS_exit_group,
];

#[cfg(target_arch = "x86_64")]
const MACHINE: u32 = 0xC000_003E;
#[cfg(target_arch = "aarch64")]
const MACHINE: u32 = 0xC000_00B7;

const fn rule(code: u32, yes: u8, no: u8, value: u32) -> libc::sock_filter {
    libc::sock_filter { code: code as u16, jt: yes, jf: no, k: value }
}

/// Lê o número do pedido e o compara com cada um dos permitidos. Qualquer outro encerra o processo.
fn filter() -> Vec<libc::sock_filter> {
    let load = libc::BPF_LD | libc::BPF_W | libc::BPF_ABS;
    let equal = libc::BPF_JMP | libc::BPF_JEQ | libc::BPF_K;
    let answer = libc::BPF_RET | libc::BPF_K;
    let count = ALLOWED.len() as u8;
    let mut all = vec![
        // De outra arquitetura, os números querem dizer outra coisa.
        rule(load, 0, 0, mem::offset_of!(libc::seccomp_data, arch) as u32),
        rule(equal, 1, 0, MACHINE),
        rule(answer, 0, 0, libc::SECCOMP_RET_KILL_PROCESS),
        rule(load, 0, 0, mem::offset_of!(libc::seccomp_data, nr) as u32),
    ];
    for (at, number) in (0_u8..).zip(ALLOWED) {
        all.push(rule(equal, count - at, 0, number as u32));
    }
    all.push(rule(answer, 0, 0, libc::SECCOMP_RET_KILL_PROCESS));
    all.push(rule(answer, 0, 0, libc::SECCOMP_RET_ALLOW));
    all
}

/// Quando o programa acaba, a entrada dela se fecha, e ela termina sozinha. `PR_SET_PDEATHSIG` não
/// serve: ele olha a linha de execução que a criou, que acaba logo.
///
/// Tira as permissões deste processo, para sempre. Falso se o sistema não deixou: nada de fora deve
/// ser aberto aqui.
pub fn confine() -> bool {
    let limit = |kind, most| {
        let limit = libc::rlimit { rlim_cur: most, rlim_max: most };
        // SAFETY: a estrutura vive durante a chamada.
        unsafe { libc::setrlimit(kind, &raw const limit) == 0 }
    };
    let has_limits = limit(libc::RLIMIT_CORE, 0)
        && limit(libc::RLIMIT_FSIZE, 0)
        && limit(libc::RLIMIT_NOFILE, 3)
        && limit(libc::RLIMIT_AS, MEMORY);
    let mut rules = filter();
    let program = libc::sock_fprog { len: rules.len() as u16, filter: rules.as_mut_ptr() };
    // SAFETY: a regra vive durante as chamadas, e o sistema fica com uma cópia. Só este processo muda.
    unsafe {
        // Nada do que o programa tenha aberto fica ao alcance dela.
        for file in 3..256 {
            libc::close(file);
        }
        has_limits
            && libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) == 0
            && libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0
            && libc::prctl(
                libc::PR_SET_SECCOMP,
                libc::SECCOMP_MODE_FILTER,
                &raw const program,
                0,
                0,
            ) == 0
    }
}
