//! Senhas cifradas pelo Windows: só este usuário, neste computador, consegue ler.
#![allow(unsafe_code)] // Chamadas à proteção de dados do Windows.

#[cfg(windows)]
mod system {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    fn blob(data: &[u8]) -> Option<CRYPT_INTEGER_BLOB> {
        // As chamadas só leem a entrada, apesar do ponteiro mutável.
        Some(CRYPT_INTEGER_BLOB {
            cbData: data.len().try_into().ok()?,
            pbData: data.as_ptr().cast_mut(),
        })
    }

    /// Copia o resultado e devolve a memória ao Windows.
    fn take(output: CRYPT_INTEGER_BLOB) -> Vec<u8> {
        // SAFETY: a chamada que preencheu `output` deu certo, então ele aponta `cbData` bytes
        // que são nossos até `LocalFree`.
        unsafe {
            let copy = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
            LocalFree(Some(HLOCAL(output.pbData.cast())));
            copy
        }
    }

    pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
        let (input, mut output) = (blob(data)?, CRYPT_INTEGER_BLOB::default());
        let flags = CRYPTPROTECT_UI_FORBIDDEN;
        // SAFETY: entrada e saída vivem durante a chamada.
        unsafe {
            CryptProtectData(&raw const input, None, None, None, None, flags, &raw mut output)
        }
        .ok()?;
        Some(take(output))
    }

    pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
        let (input, mut output) = (blob(data)?, CRYPT_INTEGER_BLOB::default());
        let flags = CRYPTPROTECT_UI_FORBIDDEN;
        // SAFETY: entrada e saída vivem durante a chamada.
        unsafe {
            CryptUnprotectData(&raw const input, None, None, None, None, flags, &raw mut output)
        }
        .ok()?;
        Some(take(output))
    }
}

/// Sem um cofre do sistema, a senha não é gravada.
#[cfg(not(windows))]
mod system {
    pub fn protect(_: &[u8]) -> Option<Vec<u8>> {
        None
    }

    pub fn unprotect(_: &[u8]) -> Option<Vec<u8>> {
        None
    }
}

/// Texto cifrado, em hexadecimal. Vazio quando não há o que ou como guardar.
pub fn protect(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let data = system::protect(text.as_bytes()).unwrap_or_default();
    data.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Vazio quando o texto veio de outro computador ou está estragado.
pub fn unprotect(hex: &str) -> String {
    let bytes: Option<Vec<u8>> = (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok())
        .collect();
    bytes
        .filter(|bytes| !bytes.is_empty())
        .and_then(|bytes| system::unprotect(&bytes))
        .and_then(|data| String::from_utf8(data).ok())
        .unwrap_or_default()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn only_the_system_can_read_it_back() {
        let hidden = protect("senha ção");
        assert!(!hidden.is_empty() && !hidden.contains("senha"));
        assert_eq!(unprotect(&hidden), "senha ção");
        assert_eq!(protect(""), "");
        for broken in ["", "zz", "abc", "00ff00", &hidden[2..], "çç"] {
            assert_eq!(unprotect(broken), "");
        }
    }
}
