//! Servidores que ficam neste computador, e o caminho até os que ficam no computador de alguém.
//!
//! O servidor é o mesmo do Docker, dentro do programa, e só atende daqui mesmo. Quem está fora
//! chega pelo código dele, por uma conexão direta: ver `tunnel.rs`, na rede.

use std::collections::HashSet;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use std::{fs, thread};

use nekoyobu_hub::{Address, Phase, Setup};
use nekoyobu_network::{
    Admission, Gate, Identity, Look, Network, PublicKey, Tunnel, Way, clean_file_name, clean_name,
    code, read_code,
};
use nekoyobu_server::{DATABASE, Server, Standing, copy_data};
use nekoyobu_storage::SavedServer;

use super::App;

/// Diz de que servidor é a pasta, para o programa e para quem a encontrar.
const MARK: &str = "codigo.txt";
/// Pastas que já têm dono, ao lado do programa.
const TAKEN: [&str; 2] = ["Data", "dados"];

fn has_data(folder: &Path) -> bool {
    folder.join(DATABASE).is_file()
}

/// Os dados que estão nesta pasta são do servidor deste código.
fn is_of(folder: &Path, code: &str) -> bool {
    let mark = fs::read_to_string(folder.join(MARK)).unwrap_or_default();
    has_data(folder) && mark.lines().next() == Some(code)
}

/// Onde ficam os servidores de quem não escolheu outro lugar.
fn usual(data: &Path) -> PathBuf {
    data.join("Servers")
}

/// A pasta deste servidor dentro de `base`, com o nome dele. Se `base` já for a dele, é ela mesma.
/// Uma que tenha outra coisa não é usada.
fn folder_in(base: &Path, name: &str, code: &str) -> PathBuf {
    if is_of(base, code) {
        return base.to_owned();
    }
    let name = clean_file_name(name);
    let is_taken = TAKEN.iter().any(|taken| taken.eq_ignore_ascii_case(&name))
        || brand::ALL.iter().any(|it| nekoyobu_updater::folder(it).eq_ignore_ascii_case(&name));
    let name = if is_taken { format!("{name} (servidor)") } else { name };
    let is_free = |folder: &PathBuf| {
        let is_empty = || fs::read_dir(folder).is_ok_and(|mut all| all.next().is_none());
        !folder.exists() || is_of(folder, code) || is_empty()
    };
    let others = (2..100).map(|number| format!("{name} {number}"));
    let mut all = std::iter::once(name.clone()).chain(others).map(|name| base.join(name));
    all.find(is_free).unwrap_or_else(|| base.join(format!("{name} {code}")))
}

/// Deixa a pasta pronta, com o que o servidor já tinha em `from`. Ele precisa estar parado.
pub fn prepare(folder: &Path, code: &str, from: Option<&Path>) -> nekoyobu_hub::Result<()> {
    fs::create_dir_all(folder)?;
    if let Some(from) = from.filter(|_| !has_data(folder)) {
        copy_data(from, folder)?;
    }
    let words = "Aqui ficam as mensagens, os arquivos e os membros de um servidor do Nekoyobu.\r\n\
                 Se apagar esta pasta, tudo isso se perde.";
    fs::write(folder.join(MARK), format!("{code}\r\n{words}\r\n"))?;
    Ok(())
}

/// Apaga o que ficou para trás depois de uma mudança. Só o que é do servidor, e nada mais que
/// esteja ali.
fn clear(folder: PathBuf) {
    thread::spawn(move || {
        for _ in 0..20 {
            // Alguém ainda pode estar se despedindo.
            thread::sleep(Duration::from_secs(1));
            if fs::remove_file(folder.join(DATABASE)).is_ok() || !has_data(&folder) {
                break;
            }
        }
        if has_data(&folder) {
            return;
        }
        for name in
            [format!("{DATABASE}-wal"), format!("{DATABASE}-shm"), MARK.into(), Setup::FILE.into()]
        {
            let _ = fs::remove_file(folder.join(name));
        }
        for name in ["arquivos", "chegando"] {
            let _ = fs::remove_dir_all(folder.join(name));
        }
        // Só some se não sobrou nada.
        let _ = fs::remove_dir(folder);
    });
}

/// O que falta para um servidor ficar em uma pasta.
#[derive(Debug, Clone)]
pub struct Move {
    pub key: String,
    pub code: String,
    pub folder: PathBuf,
    /// Onde os dados estão agora, se for outro lugar.
    pub from: Option<PathBuf>,
}

/// Um servidor ligado aqui. A porta fecha antes dele.
pub struct Hosted {
    gate: Option<Gate>,
    server: Server,
}

impl Hosted {
    #[cfg(test)]
    pub const fn port(&self) -> u16 {
        self.server.address.port()
    }

    /// Os amigos já conseguem chegar.
    pub fn is_reachable(&self) -> bool {
        self.gate.as_ref().is_some_and(Gate::is_open)
    }
}

impl Move {
    /// Há o que mostrar na pasta escolhida, ou o que levar para ela.
    pub fn has_data(&self) -> bool {
        self.from.is_some() || has_data(&self.folder)
    }
}

/// Por que um servidor daqui não está no ar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Broken {
    /// A pasta dele não está onde estava.
    Missing,
    Failed,
}

/// O código deste servidor, para quem o hospeda dar aos outros.
pub fn code_of(saved: &SavedServer) -> Option<String> {
    saved.key.parse().ok().map(code)
}

/// O endereço ou o código, como o programa os guarda.
pub fn read_place(text: &str) -> Option<String> {
    read_code(text).or_else(|| Some(text.parse::<Address>().ok()?.to_string()))
}

/// A porta, só deste computador, em que um servidor daqui atende. Sempre a mesma para cada um, para
/// um bot que rode aqui também saber onde ele está.
pub fn local_port(server: PublicKey) -> u16 {
    // Acima das conhecidas, e abaixo das que o sistema sorteia.
    48_000 + u16::from_le_bytes([server.0[0], server.0[1]]) % 1_150
}

fn seed_of(setup: &Setup) -> Option<Arc<Identity>> {
    let seed = setup.key.parse::<PublicKey>().ok()?;
    Identity::from_seed(&seed.0).map(Arc::new)
}

fn start(folder: &Path, setup: &Setup, network: Network) -> nekoyobu_hub::Result<Hosted> {
    // Só daqui: nenhuma porta se abre para fora. Quem é de fora chega por um túnel, com a voz também.
    let usual = setup.key().map_or(0, |key| local_port(key.public()));
    let open = |port| {
        let setup = Setup { port, ..setup.clone() };
        Server::start(folder, &setup, &[Ipv4Addr::LOCALHOST.into()])
    };
    // Outro programa pode estar nela: qualquer uma serve, e só os bots ficam sem saber qual.
    let server = open(usual).or_else(|_| open(0))?;
    let setup = setup.clone();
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
        let (data, code) = (self.store.as_ref()?.folder()?, code_of(saved)?);
        let Some(folder) = &saved.folder else { return Some(usual(&data).join(code)) };
        if !folder.exists() {
            // Os dados do programa podem ter mudado de lugar, com os do servidor dentro.
            let moved = usual(&data).join(folder.file_name()?);
            if is_of(&moved, &code) {
                return Some(moved);
            }
        }
        Some(folder.clone())
    }

    /// Onde o servidor à vista ficaria, a partir de `base` ou, sem ela, junto dos outros dados.
    pub(super) fn folder_for(&self, saved: &SavedServer, base: Option<&Path>) -> Option<PathBuf> {
        let data = self.store.as_ref()?.folder()?;
        let base = base.map_or_else(|| usual(&data), Path::to_owned);
        Some(folder_in(&base, &saved.name, &code_of(saved)?))
    }

    pub(super) fn plan_move(&self, saved: &SavedServer) -> Option<Move> {
        let folder = self.hubs.folder.clone()?;
        let from = self.hosting_folder(saved).filter(|from| *from != folder && has_data(from));
        Some(Move { key: saved.key.clone(), code: code_of(saved)?, folder, from })
    }

    /// A pasta está pronta: o servidor passa a funcionar nela. Falso se ele não ligou.
    pub(super) fn settle_in(&mut self, index: usize, done: &Move) -> bool {
        let Some(setup) = self.setup_of(index) else { return false };
        let Ok(hosted) = start(&done.folder, &setup, self.bare_network()) else { return false };
        self.hubs.hosted.insert(done.key.clone(), hosted);
        self.hubs.broken.remove(&done.key);
        let saved = &mut self.settings.servers[index];
        (saved.here, saved.folder) = (true, Some(done.folder.clone()));
        saved.address.clone_from(&done.code);
        if let Some(from) = done.from.clone() {
            clear(from);
        }
        true
    }

    /// Para as portas e os túneis: sem foto nem repasse, que são de uma pessoa.
    fn bare_network(&self) -> Network {
        let banner = Look::default();
        let effect = Look::default();
        Network { photo: None, motion: None, banner, effect, ..self.network() }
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
                || self.hubs.moving.as_ref() == Some(&saved.key)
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
            // Sem a pasta, começar outro do zero esconderia o que havia nele.
            if !has_data(&folder) {
                self.hubs.broken.insert(key, Broken::Missing);
                continue;
            }
            match start(&folder, &setup, self.bare_network()) {
                Ok(hosted) => _ = self.hubs.hosted.insert(key, hosted),
                Err(_) => _ = self.hubs.broken.insert(key, Broken::Failed),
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A pasta tem o nome do servidor, e nenhuma que já sirva a outra coisa é usada.
    #[test]
    fn the_folder_has_the_name_of_the_server() {
        let base = std::env::temp_dir().join(format!("turma-pastas-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(base.join("Cheia")).unwrap();
        fs::create_dir_all(base.join("Vazia")).unwrap();
        fs::write(base.join("Cheia/foto.png"), "x").unwrap();
        let choose = |name| folder_in(&base, name, "ABCD-EFGH-JKLM");
        assert_eq!(choose("Somente os de verdade"), base.join("Somente os de verdade"));
        assert_eq!((choose("Vazia"), choose("Cheia")), (base.join("Vazia"), base.join("Cheia 2")));
        for name in ["Data", "data", "nekoyobu-atualizacao", "BandoLargo-atualizacao"] {
            assert_eq!(choose(name), base.join(format!("{name} (servidor)")));
        }
        // Um nome que o sistema não aceita, ou que sairia dali.
        for name in ["../fora", "a/b:c", "..", "CON"] {
            let folder = choose(name);
            assert_eq!(folder.parent(), Some(&*base), "{folder:?}");
            fs::create_dir(&folder).unwrap();
        }
        // A que já é deste servidor vale de novo, mesmo escolhida por dentro.
        let mine = base.join("Cheia 2");
        prepare(&mine, "ABCD-EFGH-JKLM", None).unwrap();
        fs::write(mine.join(DATABASE), "x").unwrap();
        assert_eq!(
            (choose("Cheia"), folder_in(&mine, "Outro", "ABCD-EFGH-JKLM")),
            (mine.clone(), mine)
        );
        assert_eq!(folder_in(&base, "Cheia", "OUTR-OCOD-IGOO"), base.join("Cheia 3"));
        fs::remove_dir_all(base).unwrap();
    }
}
