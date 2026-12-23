//! Segura a tela acesa pelo Windows, sem mudar nenhuma configuração do computador.
#![allow(unsafe_code)]

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Power::{
    PowerClearRequest, PowerCreateRequest, PowerRequestDisplayRequired, PowerRequestSystemRequired,
    PowerSetRequest,
};
use windows::Win32::System::Threading::{
    POWER_REQUEST_CONTEXT_SIMPLE_STRING, REASON_CONTEXT, REASON_CONTEXT_0,
};
use windows::core::{PWSTR, w};

use crate::Awake;

/// Descartar solta tudo, e o Windows também solta sozinho se o programa fechar.
#[derive(Debug)]
pub struct Keeper(HANDLE);

// SAFETY: o pedido é do programa inteiro, e não da thread que o criou.
unsafe impl Send for Keeper {}

impl Keeper {
    /// `None` quando o sistema não aceita: a chamada segue, só que a tela apaga como sempre.
    pub fn new(level: Awake) -> Option<Self> {
        // Aparece em `powercfg /requests`. O Windows só lê o texto, durante a criação.
        let reason = REASON_CONTEXT_0 {
            SimpleReasonString: PWSTR(w!("BandoLargo: chamada em andamento").as_ptr().cast_mut()),
        };
        let context = REASON_CONTEXT {
            Version: 0,
            Flags: POWER_REQUEST_CONTEXT_SIMPLE_STRING,
            Reason: reason,
        };
        // SAFETY: `context` e o texto vivem durante a chamada.
        let keeper = Self(unsafe { PowerCreateRequest(&raw const context) }.ok()?);
        // SAFETY: o pedido acabou de ser criado, e só fecha em `drop`.
        unsafe {
            PowerSetRequest(keeper.0, PowerRequestSystemRequired).ok()?;
            if level == Awake::Screen {
                PowerSetRequest(keeper.0, PowerRequestDisplayRequired).ok()?;
            }
        }
        Some(keeper)
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        // SAFETY: o pedido é nosso e não é usado depois. Soltar o que não foi pedido só dá erro.
        unsafe {
            let _ = PowerClearRequest(self.0, PowerRequestDisplayRequired);
            let _ = PowerClearRequest(self.0, PowerRequestSystemRequired);
            let _ = CloseHandle(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Power::{CallNtPowerInformation, SystemExecutionState};

    use super::*;

    /// O que o Windows inteiro está segurando agora: 1 é o computador, 2 é a tela.
    fn held() -> u32 {
        let mut state = 0_u32;
        let place = (&raw mut state).cast();
        // SAFETY: o Windows escreve só os quatro bytes de `state`.
        unsafe { CallNtPowerInformation(SystemExecutionState, None, 0, Some(place), 4) }
            .ok()
            .unwrap();
        state & 3
    }

    #[test]
    fn windows_keeps_what_was_asked() {
        let before = held();
        let call = Keeper::new(Awake::Computer).unwrap();
        assert_eq!(held() & 1, 1);
        let screen = Keeper::new(Awake::Screen).unwrap();
        assert_eq!(held(), 3);
        drop((call, screen));
        println!("antes {before}, com a tela 3, depois {}", held());
    }
}
