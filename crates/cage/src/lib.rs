//! Uma cópia do próprio programa sem permissão para nada: não abre arquivo, não usa a rede, não vê a
//! tela e não começa outros programas. Só lê o que recebe e responde.
//!
//! Serve para abrir o que vem de fora. Se um pacote feito de má-fé tomasse conta dela, quem o mandou
//! ganharia um processo vazio, e não o computador da pessoa.
#![allow(unsafe_code)] // Cria o processo e tira as permissões dele, direto no sistema.

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{Cage, confine};
#[cfg(not(windows))]
mod linux;
#[cfg(not(windows))]
pub use linux::{Cage, confine};
