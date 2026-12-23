//! Uma ligação cifrada, por onde vão mensagens e pedaços de arquivos.
//!
//! Cada pacote é um tamanho de quatro bytes, um byte que diz o que é, e o conteúdo.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use bandolargo_protocol::PublicKey;
use rustls::pki_types::ServerName;
use rustls::server::ServerConfig;
use rustls::{ClientConnection, Connection, ServerConnection};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::Result;
use crate::address::Address;
use crate::key::{Key, Met, key_of};

/// Limite para a ligação se formar, e para cada envio.
const LIMIT: Duration = Duration::from_secs(10);
/// Pedaços da rede à espera de serem lidos.
const QUEUE: usize = 32;
/// Uma página do histórico cabe com folga, e ninguém ocupa a memória do outro lado.
const MOST: usize = 2 * 1024 * 1024;
const HEAD: usize = 5;

const TEXT: u8 = 0;
const DATA: u8 = 1;

/// O que acorda quem espera: bytes da rede, o fim dela, ou um aviso daqui mesmo.
enum Raw {
    Bytes(Vec<u8>),
    End,
    Ring,
}

/// Acorda quem espera em [`Line::receive`], sem que nada tenha chegado pela rede.
#[derive(Debug, Clone)]
pub struct Bell(SyncSender<Raw>);

impl Bell {
    pub fn ring(&self) {
        // Com a fila cheia, quem espera já vai acordar.
        let _ = self.0.try_send(Raw::Ring);
    }
}

pub struct Line {
    connection: Connection,
    socket: TcpStream,
    raw: Receiver<Raw>,
    bell: Bell,
    arrived: Vec<u8>,
    /// Quem está do outro lado. Provado pela ligação.
    pub other: PublicKey,
}

impl Drop for Line {
    fn drop(&mut self) {
        // Também acorda e encerra a thread que lê.
        self.close();
    }
}

/// O que chegou.
#[derive(Debug, PartialEq, Eq)]
pub enum Packet<T> {
    Message(T),
    Data(Vec<u8>),
}

impl Line {
    fn open(connection: Connection, socket: TcpStream, other: PublicKey) -> io::Result<Self> {
        socket.set_read_timeout(None)?;
        let (bell, raw) = sync_channel(QUEUE);
        let (mut reader, arriving) = (socket.try_clone()?, bell.clone());
        thread::spawn(move || {
            loop {
                let mut part = vec![0; 16 * 1024];
                let next = match reader.read(&mut part) {
                    Ok(0) => Raw::End,
                    Ok(len) => {
                        part.truncate(len);
                        Raw::Bytes(part)
                    }
                    Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                    Err(_) => Raw::End,
                };
                let is_end = matches!(next, Raw::End);
                // Cheia, a fila segura quem manda, em vez de ocupar a memória.
                if arriving.send(next).is_err() || is_end {
                    return;
                }
            }
        });
        let mut line =
            Self { connection, socket, raw, bell: Bell(bell), arrived: Vec::new(), other };
        // Pode ter vindo algo junto do fim do aperto de mão.
        line.open_letters()?;
        Ok(line)
    }

    /// Para outra thread acordar esta ligação.
    pub fn bell(&self) -> Bell {
        self.bell.clone()
    }

    fn flush(&mut self) -> io::Result<()> {
        while self.connection.wants_write() {
            self.connection.write_tls(&mut self.socket)?;
        }
        Ok(())
    }

    fn write(&mut self, kind: u8, content: &[u8]) -> io::Result<()> {
        if content.len() > MOST {
            return Err(ErrorKind::InvalidInput.into());
        }
        let len = u32::try_from(content.len()).map_err(|_| ErrorKind::InvalidInput)?;
        let packet = [&len.to_be_bytes()[..], &[kind], content].concat();
        let mut left = &packet[..];
        while !left.is_empty() {
            // O que não couber de uma vez vai depois de sair o que já está lá.
            let len = self.connection.writer().write(left)?;
            left = &left[len..];
            self.flush()?;
        }
        Ok(())
    }

    /// Decifra o que já veio da rede.
    fn open_letters(&mut self) -> io::Result<()> {
        let state = self.connection.process_new_packets();
        let state = state.map_err(|error| io::Error::new(ErrorKind::InvalidData, error))?;
        let len = state.plaintext_bytes_to_read();
        if len > 0 {
            let at = self.arrived.len();
            self.arrived.resize(at + len, 0);
            self.connection.reader().read_exact(&mut self.arrived[at..])?;
        }
        // A troca de chaves do TLS também responde.
        self.flush()
    }

    /// # Errors
    /// Quando a ligação caiu.
    pub fn send(&mut self, message: &impl Serialize) -> io::Result<()> {
        self.write(TEXT, &serde_json::to_vec(message)?)
    }

    /// # Errors
    /// Quando a ligação caiu.
    pub fn send_data(&mut self, data: &[u8]) -> io::Result<()> {
        self.write(DATA, data)
    }

    /// O próximo pacote inteiro. Espera até `limit`, e volta antes se a campainha tocar.
    ///
    /// # Errors
    /// Quando a ligação caiu, ou o outro lado não fala esta língua.
    pub fn receive<T: DeserializeOwned>(
        &mut self,
        limit: Duration,
    ) -> io::Result<Option<Packet<T>>> {
        let until = Instant::now() + limit;
        loop {
            if let Some(packet) = self.take()? {
                return Ok(Some(packet));
            }
            match self.raw.recv_timeout(until.saturating_duration_since(Instant::now())) {
                Ok(Raw::Bytes(bytes)) => {
                    let mut left = &bytes[..];
                    while !left.is_empty() {
                        self.connection.read_tls(&mut left)?;
                        self.open_letters()?;
                    }
                }
                Ok(Raw::Ring) | Err(RecvTimeoutError::Timeout) => return Ok(None),
                Ok(Raw::End) | Err(RecvTimeoutError::Disconnected) => {
                    return Err(ErrorKind::UnexpectedEof.into());
                }
            }
        }
    }

    fn take<T: DeserializeOwned>(&mut self) -> io::Result<Option<Packet<T>>> {
        loop {
            let Some(head) = self.arrived.first_chunk::<HEAD>() else { return Ok(None) };
            let len = u32::from_be_bytes([head[0], head[1], head[2], head[3]]) as usize;
            let kind = head[4];
            if len > MOST {
                return Err(ErrorKind::InvalidData.into());
            }
            if self.arrived.len() < HEAD + len {
                return Ok(None);
            }
            let rest = self.arrived.split_off(HEAD + len);
            let mut packet = std::mem::replace(&mut self.arrived, rest);
            let content = packet.split_off(HEAD);
            return Ok(Some(match kind {
                TEXT => match serde_json::from_slice(&content) {
                    Ok(message) => Packet::Message(message),
                    // Algo que só uma versão mais nova diz.
                    Err(error) if error.is_data() => continue,
                    Err(error) => return Err(error.into()),
                },
                DATA => Packet::Data(content),
                _ => return Err(ErrorKind::InvalidData.into()),
            }));
        }
    }

    /// Espera o próximo pacote por até `limit`.
    ///
    /// # Errors
    /// Quando a ligação caiu, ou nada chegou a tempo.
    pub fn wait<T: DeserializeOwned>(&mut self, limit: Duration) -> io::Result<Packet<T>> {
        let until = Instant::now() + limit;
        loop {
            let left = until.saturating_duration_since(Instant::now());
            if let Some(packet) = self.receive(left)? {
                return Ok(packet);
            }
            if left.is_zero() {
                return Err(ErrorKind::TimedOut.into());
            }
        }
    }

    pub fn close(&self) {
        let _ = self.socket.shutdown(std::net::Shutdown::Both);
    }
}

/// O lado do servidor. `config` vem de [`crate::Key::server`], uma vez para todos.
///
/// # Errors
/// Quando quem chegou não é um BandoLargo, ou demorou demais.
pub fn accept(mut socket: TcpStream, config: &Arc<ServerConfig>) -> Result<Line> {
    prepare(&socket)?;
    let mut connection = ServerConnection::new(config.clone())?;
    while connection.is_handshaking() {
        connection.complete_io(&mut socket)?;
    }
    let shown = connection.peer_certificates().and_then(<[_]>::first);
    let other = shown.and_then(|shown| key_of(shown)).ok_or("quem chegou não mostrou a chave")?;
    Ok(Line::open(connection.into(), socket, other)?)
}

/// O lado da pessoa. Falha se o servidor não for o de `known`.
///
/// # Errors
/// Quando não há servidor neste endereço, ou ele é outro.
pub fn connect(address: &Address, me: &Key, known: Option<PublicKey>) -> Result<Line> {
    let met = Met { known, ..Met::default() };
    let config = me.client(met.clone())?;
    let mut failure = io::Error::from(ErrorKind::NotFound);
    for place in (address.host.as_str(), address.port).to_socket_addrs()? {
        let mut socket = match TcpStream::connect_timeout(&place, LIMIT) {
            Ok(socket) => socket,
            Err(error) => {
                failure = error;
                continue;
            }
        };
        prepare(&socket)?;
        // O nome não vai na ligação: serve só para preencher o que a biblioteca pede.
        let name = ServerName::try_from("servidor.bandolargo")?;
        let mut connection = ClientConnection::new(config.clone(), name)?;
        while connection.is_handshaking() {
            connection.complete_io(&mut socket)?;
        }
        let shown = *met.shown.lock().unwrap_or_else(PoisonError::into_inner);
        let shown = shown.ok_or("o servidor não mostrou a chave")?;
        return Ok(Line::open(connection.into(), socket, shown)?);
    }
    Err(failure.into())
}

fn prepare(socket: &TcpStream) -> io::Result<()> {
    socket.set_nodelay(true)?;
    socket.set_nonblocking(false)?;
    socket.set_read_timeout(Some(LIMIT))?;
    socket.set_write_timeout(Some(LIMIT))
}
