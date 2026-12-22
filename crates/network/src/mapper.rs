//! Abre a porta no roteador, com permissão da pessoa, e fecha ao sair.

use std::net::{IpAddr, SocketAddr};
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use bandolargo_protocol::is_local;
use igd_next::{AddPortError, Gateway, PortMappingProtocol, SearchOptions, search_gateway};

use crate::node::Command;
use crate::snapshot::Blocked;

const SEARCH_LIMIT: Duration = Duration::from_secs(4);
/// Se o programa cair sem fechar a porta, o roteador fecha sozinho depois disto.
const LEASE: Duration = Duration::from_secs(3600);
const DESCRIPTION: &str = "BandoLargo";

/// Porta aberta. Fecha ao ser descartada, e espera o roteador confirmar.
pub struct Mapper {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Mapper {
    /// `tcp` recebe quem chega e `udp` leva a voz. O resultado chega como [`Command::Mapped`].
    pub fn start(tcp: SocketAddr, udp: SocketAddr, commands: Sender<Command>) -> Self {
        let (stop, stopped) = channel::<()>();
        let thread = thread::spawn(move || {
            let ports = [(PortMappingProtocol::TCP, tcp), (PortMappingProtocol::UDP, udp)];
            let opened = open(&ports);
            let _ =
                commands.send(Command::Mapped(opened.as_ref().map(|(_, a)| *a).map_err(|e| *e)));
            let Ok((gateway, _)) = opened else { return };
            // Renova na metade do prazo, até a sala fechar.
            while stopped.recv_timeout(LEASE / 2) == Err(RecvTimeoutError::Timeout) {
                let _ = map(&gateway, &ports);
            }
            for (protocol, local) in ports {
                let _ = gateway.remove_port(protocol, local.port());
            }
        });
        Self { stop: Some(stop), thread: Some(thread) }
    }
}

impl Drop for Mapper {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

type Ports = [(PortMappingProtocol, SocketAddr); 2];

/// Endereços públicos de `ports`, na mesma ordem.
fn open(ports: &Ports) -> Result<(Gateway, [SocketAddr; 2]), Blocked> {
    let mut options = SearchOptions::default();
    // Sai pela placa da rede principal, e não por uma VPN qualquer.
    options.bind_addr = SocketAddr::new(ports[0].1.ip(), 0);
    options.timeout = Some(SEARCH_LIMIT);
    let gateway = search_gateway(options).map_err(|_| Blocked::NoRouter)?;
    let outside = gateway.get_external_ip().map_err(|_| Blocked::NoRouter)?;
    if !is_reachable(outside) {
        return Err(Blocked::SharedAddress);
    }
    map(&gateway, ports).map_err(|_| Blocked::Refused)?;
    Ok((gateway, ports.map(|(_, local)| SocketAddr::new(outside, local.port()))))
}

fn map(gateway: &Gateway, ports: &Ports) -> Result<(), AddPortError> {
    let lease = u32::try_from(LEASE.as_secs()).unwrap_or(0);
    for (protocol, local) in ports {
        let add = |lease| gateway.add_port(*protocol, local.port(), *local, lease, DESCRIPTION);
        match add(lease) {
            Err(AddPortError::OnlyPermanentLeasesSupported) => add(0)?,
            result => result?,
        }
    }
    Ok(())
}

/// O roteador tem um endereço da internet, e não um dividido com outros clientes do provedor.
fn is_reachable(ip: IpAddr) -> bool {
    let shared = match ip {
        IpAddr::V4(ip) => ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]),
        IpAddr::V6(_) => false,
    };
    !shared && !is_local(ip) && !ip.is_unspecified()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_addresses_are_not_reachable() {
        for ip in ["100.64.0.1", "100.127.255.1", "192.168.1.2", "10.1.1.1", "0.0.0.0"] {
            assert!(!is_reachable(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["200.1.2.3", "100.128.0.1", "2804::1"] {
            assert!(is_reachable(ip.parse().unwrap()), "{ip}");
        }
    }
}
