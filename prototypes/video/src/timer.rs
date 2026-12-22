//! Relógio preciso do Windows enquanto houver transmissão.
//!
//! O codificador da AMD dorme entre consultas. Com o relógio padrão, de 15,6 ms, cada quadro
//! espera até um tique inteiro a mais.
#![allow(unsafe_code)]

use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::Threading::{
    GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION, PROCESS_POWER_THROTTLING_STATE,
    ProcessPowerThrottling, SetProcessInformation,
};

const PERIOD_MS: u32 = 1;

/// Mantém a precisão de 1 ms enquanto existir.
pub struct PreciseTimer(());

impl PreciseTimer {
    pub fn start() -> Self {
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
            // Zero: não ignorar o pedido quando a janela estiver minimizada ou coberta.
            StateMask: 0,
        };
        // SAFETY: a estrutura vive durante a chamada e o tamanho informado é o dela.
        // O Windows 10 não conhece esta opção, nem precisa dela.
        unsafe {
            let _ = SetProcessInformation(
                GetCurrentProcess(),
                ProcessPowerThrottling,
                (&raw const state).cast(),
                size_of_val(&state).try_into().unwrap_or(0),
            );
            timeBeginPeriod(PERIOD_MS);
        }
        Self(())
    }
}

impl Drop for PreciseTimer {
    fn drop(&mut self) {
        // SAFETY: desfaz o pedido feito em `start`, com o mesmo valor.
        unsafe { timeEndPeriod(PERIOD_MS) };
    }
}
