//! Definições oficiais do codificador da NVIDIA (NVENC 12.1), sem nenhuma lógica.
//!
//! Geradas do `nvEncodeAPI.h` da NVIDIA (licença MIT) e copiadas de `kodecs-nvenc` 0.5.0, que
//! usa inteiros no lugar de `enum`: um valor novo do driver continua válido. O tamanho e a
//! posição de cada campo são conferidos nos testes. Avisos de licença em `LICENSE`.
#![allow(warnings, clippy::all)]

#[rustfmt::skip]
mod api;
#[rustfmt::skip]
mod guid;
#[rustfmt::skip]
mod version;

pub use api::*;
