//! Servidor de um grupo: guarda o chat e os arquivos, e decide quem entra.
//!
//! Tudo fica em uma pasta só. Copiá-la, com o servidor parado, é o backup.

mod files;
mod hub;
mod rights;
mod store;
mod visit;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, UdpSocket};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bandolargo_hub::{Result, Setup};
use bandolargo_protocol::PublicKey;

use crate::hub::Hub;
pub use crate::store::Standing;

/// O chat e os membros, dentro da pasta.
pub const DATABASE: &str = "servidor.db";
/// Intervalo entre as arrumações: prazos dos canais e arquivos que ninguém citou.
const SWEEP: Duration = Duration::from_secs(3600);

/// Leva para outra pasta tudo o que um servidor guardou, mesmo com ele ligado. O que for escrito
/// depois não vai junto. A configuração, com a chave, é escrita à parte.
///
/// # Errors
/// Quando não há servidor em `from`, já há um em `to`, ou falta espaço.
pub fn copy_data(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to)?;
    store::copy(&from.join(DATABASE), &to.join(DATABASE))?;
    files::copy(from, to)?;
    Ok(())
}

/// Um servidor ligado. Descartar o desliga.
pub struct Server {
    hub: Arc<Hub>,
    /// O que mostrar ao dono, enquanto não há um.
    pub code: Option<String>,
    pub address: SocketAddr,
    threads: Vec<JoinHandle<()>>,
}

impl Server {
    /// Atende quem vier de fora. No Linux, a primeira já vale para IPv4, e a segunda não abre.
    pub const EVERYONE: [IpAddr; 2] =
        [IpAddr::V6(Ipv6Addr::UNSPECIFIED), IpAddr::V4(Ipv4Addr::UNSPECIFIED)];

    /// `folder` já tem o `servidor.toml`. A porta zero escolhe uma livre, para os testes.
    ///
    /// # Errors
    /// Quando a pasta não abre, ou a porta está em uso.
    pub fn start(folder: &Path, setup: &Setup, places: &[IpAddr]) -> Result<Self> {
        let hub = Arc::new(Hub::open(folder, setup, places.iter().all(IpAddr::is_loopback))?);
        let config = setup.key().ok_or("sem chave")?.server()?;
        let mut threads = Vec::new();
        let mut address = None;
        let mut failure = None;
        for &ip in places {
            let port = address.map_or(setup.port, |it: SocketAddr| it.port());
            let listener = match listen(SocketAddr::new(ip, port), setup.relay) {
                Ok(listener) => listener,
                Err(error) => {
                    failure = Some(error);
                    continue;
                }
            };
            address = Some(address.unwrap_or(listener.local_addr()?));
            listener.set_nonblocking(true)?;
            let (hub, config) = (hub.clone(), config.clone());
            threads.push(thread::spawn(move || visit::receive(&listener, &hub, &config)));
        }
        let address = match (address, failure) {
            (Some(address), _) => address,
            (None, Some(error)) => return Err(error.into()),
            (None, None) => return Err("sem rede".into()),
        };
        threads.extend(relay(&hub, places, address.port()));
        let sweeper = hub.clone();
        threads.push(thread::spawn(move || {
            while !sweeper.is_closed.load(Ordering::Relaxed) {
                sweeper.sweep();
                thread::park_timeout(SWEEP);
            }
        }));
        let code = hub.code();
        Ok(Self { hub, code, address, threads })
    }

    /// Diz em que pé está quem bate antes de se ligar, e avisa a administração de quem é novo.
    /// `None` quando não há lugar para mais ninguém esperar.
    pub fn judge(&self) -> impl FnMut(PublicKey, &str) -> Option<Standing> + Send + use<> {
        let hub = self.hub.clone();
        move |key, name| {
            let is_new = hub.standing(key).is_none();
            let standing = hub.greet(key, name, None).ok()?;
            if is_new {
                hub.show_members();
            }
            Some(standing)
        }
    }

    /// Fica ligado para sempre.
    pub fn stay(self) -> ! {
        loop {
            thread::park();
        }
    }
}

/// Com a porta sorteada, só serve uma que também esteja livre em UDP: é por ela que vai a voz.
fn listen(address: SocketAddr, relay: bool) -> std::io::Result<TcpListener> {
    const TRIES: usize = 16;
    let mut listener = TcpListener::bind(address)?;
    if address.port() == 0 && relay {
        for _ in 0..TRIES {
            if UdpSocket::bind(listener.local_addr()?).is_ok() {
                break;
            }
            listener = TcpListener::bind(address)?;
        }
    }
    Ok(listener)
}

/// A mesma porta, em UDP. Sem ela, o resto do servidor continua.
fn relay(hub: &Arc<Hub>, places: &[IpAddr], port: u16) -> Vec<JoinHandle<()>> {
    if hub.switch.is_none() {
        return Vec::new();
    }
    let open = |ip: &IpAddr| {
        let socket = UdpSocket::bind(SocketAddr::new(*ip, port)).ok()?;
        socket.set_read_timeout(Some(Duration::from_millis(500))).ok()?;
        Some(socket)
    };
    let sockets: Arc<Vec<_>> = Arc::new(places.iter().filter_map(open).collect());
    if sockets.is_empty() {
        eprintln!("a porta {port} em UDP está em uso: a voz só vai direto");
    }
    let start = |at| {
        let (sockets, hub) = (sockets.clone(), hub.clone());
        thread::spawn(move || visit::relay(&sockets, at, &hub))
    };
    (0..sockets.len()).map(start).collect()
}

impl Drop for Server {
    fn drop(&mut self) {
        self.hub.close();
        for thread in self.threads.drain(..) {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

/// Um sinal que várias threads olham.
type Flag = AtomicBool;
