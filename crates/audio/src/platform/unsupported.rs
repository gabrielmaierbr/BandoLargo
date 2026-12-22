//! Sistemas ainda sem som. O Linux chega na etapa 6.

use super::{Device, Flow, Heard, OnInput, OnOutput};
use crate::Result;

pub struct Stream;

impl Stream {
    pub fn has_failed(&self) -> bool {
        true
    }

    pub fn device(&self) -> &str {
        ""
    }
}

pub fn record(_: Option<&str>, _: OnInput) -> Result<Stream> {
    Err("som ainda não disponível neste sistema".into())
}

pub fn play(_: Option<&str>, _: u32, _: OnOutput) -> Result<Stream> {
    Err("som ainda não disponível neste sistema".into())
}

pub fn listen(_: Heard, _: OnInput) -> Result<Stream> {
    Err("som ainda não disponível neste sistema".into())
}

pub fn devices(_: Flow) -> Result<Vec<Device>> {
    Ok(Vec::new())
}

pub fn default_device(_: Flow) -> Option<String> {
    None
}

pub fn exists(_: &str) -> bool {
    false
}
