//! Contrato comum das duas bibliotecas. Nenhuma toca na rede: recebe e entrega bytes.

use std::error::Error;
use std::net::SocketAddr;
use std::time::Instant;

pub type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    H264,
    Av1,
}

#[derive(Debug)]
pub enum Action {
    /// Datagrama para o outro lado.
    Packet(Vec<u8>),
    /// Pronto para mandar áudio e vídeo.
    Connected,
    /// Canal de arquivos aberto.
    ChannelOpen,
    Voice(Vec<u8>),
    /// Quadro de vídeo completo, já remontado.
    Video(Vec<u8>),
    File(Vec<u8>),
}

#[derive(Debug, Clone, Copy)]
pub struct Setup {
    pub codec: Codec,
    pub local: SocketAddr,
    pub remote: SocketAddr,
    pub start_bps: f64,
    pub max_bps: f64,
    /// O que o vídeo pede, com a reserva.
    pub needed_bps: f64,
    /// Troca o padrão da biblioteca pelo ajuste que mais ajuda uma chamada.
    pub tuned: bool,
}

pub trait Peer {
    /// Oferta com voz, vídeo e canal de arquivos.
    fn offer(&mut self, now: Instant) -> Result<String>;
    fn accept_offer(&mut self, now: Instant, offer: &str) -> Result<String>;
    fn accept_answer(&mut self, now: Instant, answer: &str) -> Result<()>;

    fn receive(&mut self, now: Instant, packet: &[u8]) -> Result<()>;
    fn timeout(&mut self, now: Instant) -> Result<()>;
    fn next_timeout(&mut self) -> Option<Instant>;
    /// Tudo o que ficou pronto desde a última chamada.
    fn poll(&mut self, now: Instant) -> Result<Vec<Action>>;

    /// `time` em amostras de 48 kHz.
    fn send_voice(&mut self, now: Instant, time: u64, data: &[u8]) -> Result<()>;
    /// `time` em unidades de 90 kHz.
    fn send_video(&mut self, now: Instant, time: u64, data: &[u8]) -> Result<()>;
    /// `false` quando a fila está cheia e é preciso tentar depois.
    fn send_file(&mut self, now: Instant, data: &[u8]) -> Result<bool>;
    /// Quanto a biblioteca acha que a rede aguenta, em bits por segundo.
    fn target_bps(&self) -> f64;
}
