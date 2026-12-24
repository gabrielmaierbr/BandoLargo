//! Servidores que ficam neste computador, e o caminho até os que ficam no computador de alguém.
//!
//! O servidor é o mesmo do Docker, dentro do programa, e só atende daqui mesmo. Quem está fora
//! chega pelo código dele, por uma conexão direta: ver `tunnel.rs`, na rede.

use std::collections::HashSet;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bandolargo_hub::{Address, Phase, Setup};
use bandolargo_network::{
    Admission, Gate, Identity, Look, Network, PublicKey, Tunnel, Way, clean_name, code, read_code,
};
use bandolargo_server::{Server, Standing};
use bandolargo_storage::SavedServer;

use super::App;

/// Um servidor ligado aqui. A porta fecha antes dele.
pub struct Hosted {
    gate: Option<Gate>,
    server: Server,
}

impl Hosted {
    /// Os amigos já conseguem chegar.
    pub fn is_reachable(&self) -> bool {
        self.gate.as_ref().is_some_and(Gate::is_open)
    }
}

/// O código deste servidor, para quem o hospeda dar aos outros.
pub fn code_of(saved: &SavedServer) -> Option<String> {
    saved.key.parse().ok().map(code)
}

/// O endereço ou o código, como o programa os guarda.
pub fn read_place(text: &str) -> Option<String> {
    read_code(text).or_else(|| Some(text.parse::<Address>().ok()?.to_string()))
}

fn seed_of(setup: &Setup) -> Option<Arc<Identity>> {
    let seed = setup.key.parse::<PublicKey>().ok()?;
    Identity::from_seed(&seed.0).map(Arc::new)
}

fn start(folder: &Path, setup: &Setup, network: Network) -> bandolargo_hub::Result<Hosted> {
    // Só daqui: nenhuma porta se abre para fora, e a voz já vai direto entre as pessoas.
    let setup = Setup { port: 0, relay: false, ..setup.clone() };
    std::fs::create_dir_all(folder)?;
    let server = Server::start(folder, &setup, &[Ipv4Addr::LOCALHOST.into()])?;
    let mut judge = server.judge();
    let identity = Some(seed_of(&setup).ok_or("sem chave")?);
    let gate = Gate::open(Network { identity, ..network }, server.address, move |key, name| {
        match judge(key, name) {
            Some(Standing::In(_)) => Admission::In,
            Some(Standing::Waiting) => Admission::Waiting,
            Some(Standing::Banned) | None => Admission::Refused,
        }
    });
    Ok(Hosted { gate, server })
}

impl App {
    /// Onde ficam os dados deste servidor, se ele for daqui.
    pub(super) fn hosting_folder(&self, saved: &SavedServer) -> Option<PathBuf> {
        let folder = self.store.as_ref()?.folder()?;
        Some(folder.join("Servers").join(code_of(saved)?))
    }

    /// Para as portas e os túneis: sem foto nem repasse, que são de uma pessoa.
    fn bare_network(&self) -> Network {
        let banner = Look::default();
        Network { photo: None, motion: None, banner, ..self.network() }
    }

    /// Liga os servidores que ficam aqui e os caminhos até os que ficam com alguém.
    pub(super) fn follow_hosting(&mut self) {
        let servers = &self.settings.servers;
        let is_here = |key: &String| servers.iter().any(|it| it.here && it.key == *key);
        self.hubs.hosted.retain(|key, _| is_here(key));
        self.hubs.broken.retain(|key, _| is_here(key));
        for index in 0..servers.len() {
            let saved = &self.settings.servers[index];
            if !saved.here
                || self.hubs.hosted.contains_key(&saved.key)
                || self.hubs.broken.contains_key(&saved.key)
            {
                continue;
            }
            let (Some(folder), Some(setup)) = (self.hosting_folder(saved), self.setup_of(index))
            else {
                continue;
            };
            let key = saved.key.clone();
            match start(&folder, &setup, self.bare_network()) {
                Ok(hosted) => _ = self.hubs.hosted.insert(key, hosted),
                Err(error) => _ = self.hubs.broken.insert(key, error.to_string()),
            }
        }
        let name = clean_name(&self.settings.interface.nickname);
        let away = self.settings.servers.iter().filter(|it| !it.here);
        let codes: HashSet<_> = away.filter_map(|it| read_code(&it.address)).collect();
        self.hubs.tunnels.retain(|code, _| codes.contains(code));
        for code in codes {
            if !self.hubs.tunnels.contains_key(&code)
                && let Ok(tunnel) = Tunnel::open(code.clone(), name.clone(), self.bare_network())
            {
                self.hubs.tunnels.insert(code, tunnel);
            }
        }
    }

    /// O endereço de verdade deste servidor agora. `None` enquanto não há caminho.
    pub(super) fn place_of(&self, index: usize) -> Option<Address> {
        let saved = self.settings.servers.get(index)?;
        let here = |port| Address { host: Ipv4Addr::LOCALHOST.to_string(), port };
        if saved.here {
            let hosted = self.hubs.hosted.get(&saved.key)?;
            return Some(here(hosted.server.address.port()));
        }
        if let Some(code) = read_code(&saved.address) {
            // Depois de aberto uma vez, o programa insiste sozinho na mesma porta.
            let tunnel = self.hubs.tunnels.get(&code)?;
            let is_known =
                self.hubs.lives.get(index).is_some_and(|it| it.state.phase != Phase::Connecting);
            return (is_known || tunnel.way() == Way::Open).then(|| here(tunnel.address.port()));
        }
        saved.address.parse().ok()
    }

    /// Em que pé está o caminho, quando o servidor está no computador de alguém.
    pub(super) fn way_of(&self, saved: &SavedServer) -> Option<Way> {
        if saved.here {
            return None;
        }
        Some(self.hubs.tunnels.get(&read_code(&saved.address)?)?.way())
    }

    /// Ninguém fica ligado a um programa que está saindo.
    pub(super) fn stop_hosting(&mut self) {
        self.hubs.hosted.clear();
        self.hubs.tunnels.clear();
    }
}
