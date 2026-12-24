//! Um `AppContainer` sem nenhuma permissão, dentro de um trabalho que morre com o programa.

use std::fs::File;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::{io, ptr};

use windows::Win32::Foundation::{CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows::Win32::Security::{FreeSid, PSID, SECURITY_ATTRIBUTES, SECURITY_CAPABILITIES};
use windows::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_OBJECT_LIMIT_PROCESS_MEMORY, JOB_OBJECT_UILIMIT, JOBOBJECT_BASIC_UI_RESTRICTIONS,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicUIRestrictions,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DETACHED_PROCESS,
    DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROC_THREAD_ATTRIBUTE_JOB_LIST,
    PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
    PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW, STARTUPINFOW, TerminateProcess,
    UpdateProcThreadAttribute,
};
use windows::core::{PCWSTR, PWSTR, w};

const MEMORY: usize = 256 * 1024 * 1024;
/// Todas as restrições de tela, área de transferência e sessão.
const NO_SCREEN: u32 = 0xFF;
/// `PROCESS_CREATION_MITIGATION_POLICY_…`, de `winbase.h`: encerra com a memória estragada, endereços
/// sorteados, identificadores conferidos, nada de extensões alheias, de código criado na hora, de
/// fontes de fora nem de bibliotecas da rede ou de lugares sem confiança.
const HARDENED: u64 = 1 << 12
    | 1 << 16
    | 1 << 20
    | 1 << 24
    | 1 << 32
    | 1 << 36
    | 1 << 48
    | 1 << 52
    | 1 << 56
    | 1 << 60;
/// `PROCESS_CREATION_CHILD_PROCESS_RESTRICTED`.
const NO_CHILDREN: u32 = 1;

/// O processo preso. Descartar o encerra.
#[derive(Debug)]
pub struct Cage {
    process: OwnedHandle,
    /// Fechado, mata o que estiver dentro, mesmo que este programa caia.
    _job: OwnedHandle,
    pipes: Option<(File, File)>,
}

impl Drop for Cage {
    fn drop(&mut self) {
        // SAFETY: o identificador é nosso, e vale até o fim desta função.
        let _ = unsafe { TerminateProcess(HANDLE(self.process.as_raw_handle()), 0) };
    }
}

fn owned(handle: HANDLE) -> OwnedHandle {
    // SAFETY: só recebe identificadores recém-criados, que ninguém mais fecha.
    unsafe { OwnedHandle::from_raw_handle(handle.0) }
}

/// Uma ponta passa para o processo novo, e a outra fica aqui.
fn pipe(theirs_reads: bool) -> io::Result<(OwnedHandle, OwnedHandle)> {
    let inherited = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        bInheritHandle: true.into(),
        ..SECURITY_ATTRIBUTES::default()
    };
    let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
    // SAFETY: os ponteiros são de variáveis vivas durante as chamadas.
    unsafe {
        CreatePipe(&raw mut read, &raw mut write, Some(&raw const inherited), 64 * 1024)?;
    }
    let (theirs, ours) = if theirs_reads { (read, write) } else { (write, read) };
    let (theirs, ours) = (owned(theirs), owned(ours));
    // SAFETY: `ours` está aberto.
    unsafe {
        SetHandleInformation(
            HANDLE(ours.as_raw_handle()),
            HANDLE_FLAG_INHERIT.0,
            windows::Win32::Foundation::HANDLE_FLAGS(0),
        )?;
    }
    Ok((theirs, ours))
}

fn job() -> io::Result<OwnedHandle> {
    // SAFETY: as estruturas vivem durante as chamadas, e os tamanhos são os delas.
    unsafe {
        let job = owned(CreateJobObjectW(None, PCWSTR::null())?);
        let handle = HANDLE(job.as_raw_handle());
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT(
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE.0
                | JOB_OBJECT_LIMIT_ACTIVE_PROCESS.0
                | JOB_OBJECT_LIMIT_PROCESS_MEMORY.0
                | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION.0,
        );
        limits.BasicLimitInformation.ActiveProcessLimit = 1;
        limits.ProcessMemoryLimit = MEMORY;
        SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        )?;
        let screen =
            JOBOBJECT_BASIC_UI_RESTRICTIONS { UIRestrictionsClass: JOB_OBJECT_UILIMIT(NO_SCREEN) };
        SetInformationJobObject(
            handle,
            JobObjectBasicUIRestrictions,
            (&raw const screen).cast(),
            size_of_val(&screen) as u32,
        )?;
        Ok(job)
    }
}

/// A lista de exigências para o processo novo.
struct Demands {
    /// Alinhado como um ponteiro. O sistema escreve nele.
    memory: Vec<usize>,
}

impl Demands {
    fn new(count: u32) -> io::Result<Self> {
        let mut size = 0;
        // SAFETY: a primeira chamada só diz o tamanho, e a segunda o recebe pronto.
        unsafe {
            let _ = InitializeProcThreadAttributeList(None, count, None, &raw mut size);
            let mut memory = vec![0_usize; size.div_ceil(size_of::<usize>())];
            let list = LPPROC_THREAD_ATTRIBUTE_LIST(memory.as_mut_ptr().cast());
            InitializeProcThreadAttributeList(Some(list), count, None, &raw mut size)?;
            Ok(Self { memory })
        }
    }

    const fn list(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.memory.as_mut_ptr().cast())
    }

    /// `value` precisa viver até o processo ser criado.
    fn add<T>(&mut self, kind: u32, value: &[T]) -> io::Result<()> {
        let list = self.list();
        // SAFETY: a lista foi iniciada, e o valor vive além dela: ver `start`.
        unsafe {
            let (data, size) = (value.as_ptr().cast(), size_of_val(value));
            Ok(UpdateProcThreadAttribute(list, 0, kind as usize, Some(data), size, None, None)?)
        }
    }
}

impl Drop for Demands {
    fn drop(&mut self) {
        // SAFETY: a lista foi iniciada em `new`.
        unsafe { DeleteProcThreadAttributeList(self.list()) };
    }
}

struct Sid(PSID);

impl Drop for Sid {
    fn drop(&mut self) {
        // SAFETY: veio de `container`, e as duas chamadas pedem isto.
        unsafe { FreeSid(self.0) };
    }
}

/// O contêiner, que o Windows quer conhecer antes. Fica registrado, vazio, para as próximas vezes.
fn container() -> io::Result<Sid> {
    let name = w!("BandoLargo.Gaiola");
    // SAFETY: os textos são estáticos, e o que volta é liberado por `Sid`.
    unsafe {
        let made = CreateAppContainerProfile(name, w!("BandoLargo"), w!("BandoLargo"), None);
        // Já existir é o comum.
        Ok(Sid(made.or_else(|_| DeriveAppContainerSidFromAppContainerName(name))?))
    }
}

impl Cage {
    /// Começa outra cópia deste programa com `word`, e nada mais.
    ///
    /// # Errors
    /// Quando o sistema não aceita alguma das restrições. Nada começa pela metade.
    pub fn start(word: &str) -> io::Result<Self> {
        let program = std::env::current_exe()?;
        let program: Vec<u16> = program.as_os_str().encode_wide().chain([0]).collect();
        let mut line: Vec<u16> = format!("BandoLargo {word}").encode_utf16().chain([0]).collect();
        // Nenhuma variável de ambiente passa. O Windows exige que estas existam, em ordem, e troca as
        // três primeiras pelas do contêiner. Os valores daqui não dizem nada da pessoa.
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
        let around: Vec<u16> =
            format!("LOCALAPPDATA={root}\0SystemRoot={root}\0TEMP={root}\0TMP={root}\0\0")
                .encode_utf16()
                .collect();
        let folder: Vec<u16> = format!("{root}\\System32\0").encode_utf16().collect();

        let (input, to) = pipe(true)?;
        let (output, from) = pipe(false)?;
        let job = job()?;
        // SAFETY: tudo o que a lista aponta vive até o fim da função, e os identificadores do processo
        // novo são guardados ou fechados uma vez só.
        unsafe {
            let sid = container()?;
            let alone = [SECURITY_CAPABILITIES {
                AppContainerSid: sid.0,
                Capabilities: ptr::null_mut(),
                CapabilityCount: 0,
                Reserved: 0,
            }];
            let handles = [&input, &output].map(|it| HANDLE(it.as_raw_handle()));
            let jobs = [HANDLE(job.as_raw_handle())];
            let mut demands = Demands::new(5)?;
            demands.add(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &alone)?;
            demands.add(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handles)?;
            demands.add(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
            demands.add(PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, &[HARDENED])?;
            demands.add(PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, &[NO_CHILDREN])?;
            let start = STARTUPINFOEXW {
                StartupInfo: STARTUPINFOW {
                    cb: size_of::<STARTUPINFOEXW>() as u32,
                    dwFlags: STARTF_USESTDHANDLES,
                    hStdInput: handles[0],
                    hStdOutput: handles[1],
                    ..STARTUPINFOW::default()
                },
                lpAttributeList: demands.list(),
            };
            let mut made = PROCESS_INFORMATION::default();
            CreateProcessW(
                PCWSTR(program.as_ptr()),
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                true,
                EXTENDED_STARTUPINFO_PRESENT
                    | CREATE_UNICODE_ENVIRONMENT
                    // Um console seria outro processo, e aqui só cabe este.
                    | DETACHED_PROCESS
                    // A voz não espera um jogo pesado terminar o quadro.
                    | ABOVE_NORMAL_PRIORITY_CLASS,
                Some(around.as_ptr().cast()),
                PCWSTR(folder.as_ptr()),
                (&raw const start.StartupInfo).cast(),
                &raw mut made,
            )?;
            let _ = CloseHandle(made.hThread);
            let pipes = Some((File::from(to), File::from(from)));
            Ok(Self { process: owned(made.hProcess), _job: job, pipes })
        }
    }

    /// Por onde se fala com ele, e por onde ele responde. Só na primeira vez.
    pub const fn pipes(&mut self) -> Option<(File, File)> {
        self.pipes.take()
    }
}

/// No Windows as restrições já vêm de fora, antes da primeira instrução.
pub const fn confine() -> bool {
    true
}
