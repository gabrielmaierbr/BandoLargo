//! Servidor de um grupo: guarda o chat e os arquivos, e decide quem entra.
//!
//! Tudo fica em uma pasta só. Copiá-la, com o servidor parado, é o backup.

mod files;
mod hub;
mod store;
mod visit;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bandolargo_hub::{Result, Setup};

use crate::hub::Hub;

/// Intervalo entre as arrumações: prazos dos canais e arquivos que ninguém citou.
const SWEEP: Duration = Duration::from_secs(3600);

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
        let hub = Arc::new(Hub::open(folder, setup)?);
        let config = setup.key().ok_or("sem chave")?.server()?;
        let mut threads = Vec::new();
        let mut address = None;
        let mut failure = None;
        for &ip in places {
            let port = address.map_or(setup.port, |it: SocketAddr| it.port());
            let listener = match TcpListener::bind(SocketAddr::new(ip, port)) {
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

    /// Fica ligado para sempre.
    pub fn stay(self) -> ! {
        loop {
            thread::park();
        }
    }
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
