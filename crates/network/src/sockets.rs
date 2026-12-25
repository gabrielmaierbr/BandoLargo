//! Portas de rede deste computador, uma por endereço, e os caminhos para fora dele.

use std::collections::HashMap;
use std::io::{self, ErrorKind};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::mpsc::Sender;
use std::thread;
use std::time::{Duration, Instant};

use nekoyobu_protocol::{Ways, is_local, number_of};
use str0m::Candidate;

use crate::holes::{self, HOLES};
use crate::node::Command;
use crate::relay::Relay;
use crate::trace::{half, halves, note, note_once, note_start};
use crate::traversal::{GATHER_LIMIT, Traversal};
use crate::wire::Wire;
use crate::{Network, Result};

/// Mais endereços que isto só atrasaria a conexão.
const MAX_SOCKETS: usize = 8;
/// Depois da primeira resposta, quanto esperar pela segunda. Ela só diz como é a rede.
const SECOND_ANSWER: Duration = Duration::from_millis(700);

/// Quanto esperar pelas outras placas. As de máquinas virtuais nunca respondem.
const ASIDE: Duration = Duration::from_millis(300);

pub struct Sockets {
    sockets: HashMap<SocketAddr, Wire>,
    /// Na rota principal.
    main: SocketAddr,
    /// Quem conta como nos veem de fora. O primeiro também mantém o caminho aberto.
    outside: Vec<Traversal>,
    /// O mesmo, pelas outras placas de rede. Uma VPN pode ser a principal e não deixar passar nada.
    aside: Vec<(SocketAddr, Traversal)>,
    relay: Option<Relay>,
    /// A porta daqui por onde se fala com ele.
    relay_at: SocketAddr,
    /// Só pelo repasse: nenhum endereço daqui é contado, a não ser a quem é próximo.
    pub hidden: bool,
    /// O repasse leva as telas inteiras.
    pub is_ample: bool,
    /// Portas abertas à espera de que alguém acerte uma. Ver [`crate::holes`].
    holes: Vec<Wire>,
    /// Quando as portas acima foram usadas pela última vez.
    dug_at: Instant,
    /// As que alguém acertou, e que passaram a valer.
    found: HashMap<SocketAddr, Wire>,
    /// Quem acertou qual, ainda sem contar à conexão.
    hits: Vec<(SocketAddr, IpAddr)>,
    commands: Option<Sender<Command>>,
    gateway: Option<SocketAddr>,
    /// Simula o cabo fora do lugar.
    pub unplugged: bool,
}

/// Endereço da rota principal na rede local.
pub fn main_ip() -> io::Result<IpAddr> {
    // Conectar um socket UDP só escolhe a rota. Nada é enviado.
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9))?;
    Ok(socket.local_addr()?.ip())
}

/// Endereços que outro computador pode alcançar, com o da rota principal na frente.
fn addresses() -> io::Result<Vec<IpAddr>> {
    let mut found: Vec<_> = if_addrs::get_if_addrs()?
        .into_iter()
        .filter(|interface| !interface.is_loopback() && !interface.is_link_local())
        .map(|interface| interface.ip())
        .collect();
    if let Ok(main) = main_ip() {
        found.retain(|ip| *ip != main);
        found.insert(0, main);
    }
    found.truncate(MAX_SOCKETS);
    if found.is_empty() {
        // Sem rede ainda dá para conversar entre dois programas no mesmo computador.
        found.push(Ipv4Addr::LOCALHOST.into());
    }
    Ok(found)
}

/// Um IPv4 público em uma placa que não é a principal, quando a principal está atrás de um
/// roteador. Costuma ser uma placa virtual com um endereço emprestado, que não leva a lugar nenhum.
fn is_odd(address: SocketAddr, main: SocketAddr) -> bool {
    address != main && address.is_ipv4() && !is_local(address.ip()) && is_local(main.ip())
}

impl Sockets {
    /// Um endereço que não abre é ignorado, desde que sobre algum. A porta é sempre sorteada. Quem
    /// faz o firewall do Windows perguntar é o aplicativo, na hora certa: ver `ask_firewall`.
    pub fn open(network: &Network) -> io::Result<Self> {
        let gateway = network.gateway;
        let mut sockets = HashMap::new();
        let mut main = None;
        let mut failure = ErrorKind::AddrNotAvailable.into();
        let ips = match &network.relay {
            _ if gateway.is_some() => vec![Ipv4Addr::LOCALHOST.into()],
            // Só fala com o servidor: basta a placa que leva a ele.
            Some(pass) if network.hidden && network.close.is_empty() => vec![pass.nearest()?],
            _ => addresses()?,
        };
        // O servidor pode estar neste computador, no fim de um túnel, ou depois de outra placa.
        let nearest = network.relay.as_ref().filter(|_| gateway.is_none());
        let nearest = nearest.and_then(|pass| pass.nearest().ok());
        let ips: Vec<_> =
            ips.iter().copied().chain(nearest.filter(|ip| !ips.contains(ip))).collect();
        for ip in ips {
            match Wire::open(ip, gateway).and_then(|wire| Ok((wire.local_addr()?, wire))) {
                Ok((address, wire)) => {
                    main.get_or_insert(address);
                    sockets.insert(address, wire);
                }
                Err(error) => failure = error,
            }
        }
        let main: SocketAddr = main.ok_or(failure)?;
        let relay_at = sockets.keys().find(|address| Some(address.ip()) == nearest);
        let relay_at = relay_at.copied().unwrap_or(main);
        Ok(Self {
            sockets,
            main,
            relay_at,
            is_ample: network.relay.as_ref().is_some_and(|pass| pass.is_ample),
            outside: Vec::new(),
            aside: Vec::new(),
            relay: None,
            hidden: network.hidden,
            holes: Vec::new(),
            dug_at: Instant::now(),
            found: HashMap::new(),
            hits: Vec::new(),
            commands: None,
            gateway,
            unplugged: false,
        })
    }

    /// Pergunta a servidores de fora como sair da rede. Pode levar alguns segundos, e roda
    /// antes de [`Sockets::listen`].
    pub fn explore(&mut self, network: &Network) {
        let Some(wire) = self.sockets.get(&self.main) else { return };
        // Escondido de todos, não há por que perguntar a ninguém como sou visto.
        let is_alone = self.hidden && network.close.is_empty();
        let stun = if is_alone { &[][..] } else { &network.stun[..] };
        self.outside =
            stun.iter().filter_map(|server| Traversal::open(self.main, server)).collect();
        let pass = network.relay.as_ref();
        self.relay = pass.and_then(|pass| Relay::open(self.relay_at, pass));
        // Em outra porta que não a principal, ela é lida à parte.
        let relay_wire = self.sockets.get(&self.relay_at).filter(|_| self.relay_at != self.main);
        if wire.set_read_timeout(Some(Duration::from_millis(50))).is_err() {
            return;
        }
        let others = self.sockets.keys().filter(|it| **it != self.main && !it.ip().is_loopback());
        self.aside = others
            .filter_map(|local| {
                let server = stun.first()?;
                Some((*local, Traversal::open(*local, server)?))
            })
            .collect();
        for (local, _) in &self.aside {
            let _ = self.sockets[local].set_nonblocking(true);
        }
        if let Some(wire) = relay_wire {
            let _ = wire.set_nonblocking(true);
        }
        let patience = Instant::now() + ASIDE;
        let mut limit = Instant::now() + GATHER_LIMIT;
        // Escondido, a conversa começa sem isto: o que demorar chega depois.
        let brief = Instant::now() + if self.hidden { ASIDE } else { GATHER_LIMIT };
        let mut buffer = [0; 2048];
        let mut is_seen = false;
        while Instant::now() < limit
            && ((Instant::now() < brief && self.outside.iter().any(|it| it.public.is_none()))
                || (Instant::now() < patience
                    && self.aside.iter().any(|(_, it)| it.public.is_none()))
                || self.relay.as_ref().is_some_and(|it| !it.is_ready))
        {
            self.outside.iter_mut().filter(|it| it.public.is_none()).for_each(|it| it.insist(wire));
            for (local, traversal) in &mut self.aside {
                let wire = &self.sockets[local];
                traversal.insist(wire);
                while let Ok((len, from)) = wire.recv_from(&mut buffer) {
                    if traversal.owns(from) {
                        traversal.receive(&buffer[..len]);
                    } else if let Some(relay) = self.relay.as_mut().filter(|it| it.owns(from)) {
                        relay.receive(&buffer[..len]);
                    }
                }
            }
            if let Some(relay) = &mut self.relay {
                relay.keep(relay_wire.unwrap_or(wire));
                while let Some((len, from)) =
                    relay_wire.and_then(|wire| wire.recv_from(&mut buffer).ok())
                {
                    if relay.owns(from) {
                        relay.receive(&buffer[..len]);
                    }
                }
            }
            let Ok((len, from)) = wire.recv_from(&mut buffer) else { continue };
            if let Some(relay) = self.relay.as_mut().filter(|it| it.owns(from)) {
                relay.receive(&buffer[..len]);
            } else if let Some(asked) = self.outside.iter_mut().find(|it| it.owns(from)) {
                asked.receive(&buffer[..len]);
                if !is_seen && asked.public.is_some() {
                    is_seen = true;
                    limit = limit.min(Instant::now() + SECOND_ANSWER);
                }
            }
        }
        note_start(format_args!(
            "rede: principal {}, outras placas: {}",
            half(self.main),
            halves(self.sockets.keys().filter(|it| **it != self.main && !it.ip().is_loopback()))
        ));
        for address in self.sockets.keys().filter(|address| !self.is_real(**address)) {
            note(format_args!("  {} não responde pela internet: fica de fora", half(*address)));
        }
        let seen: Vec<_> = self.outside.iter().filter_map(|it| it.public).collect();
        let aside: Vec<_> = self.aside.iter().filter_map(|(_, it)| it.public).collect();
        note(format_args!(
            "  visto de fora como: {}; pelas outras: {}",
            halves(&seen),
            halves(&aside)
        ));
        if let Some(relay) = &self.relay {
            note(format_args!(
                "  repasse do servidor: {}",
                if relay.is_ready { "pronto" } else { "sem resposta" }
            ));
        }
        // Quem as lê depois espera parado, em vez de girar.
        for (local, _) in &self.aside {
            let _ = self.sockets[local].set_nonblocking(false);
        }
        if let Some(wire) = self.sockets.get(&self.relay_at) {
            let _ = wire.set_nonblocking(false);
        }
    }

    /// Como nos veem de fora, para contar a qualquer um. Escondido, nada.
    pub fn public(&self) -> Vec<SocketAddr> {
        if self.hidden { Vec::new() } else { self.seen() }
    }

    /// Mais de um endereço quer dizer que a rede troca de porta conforme o destino.
    fn seen(&self) -> Vec<SocketAddr> {
        let mut all: Vec<_> = self.outside.iter().filter_map(|it| it.public).collect();
        all.retain(|address| *address != self.main);
        all.dedup();
        all
    }

    /// Um endereço estranho só vale se a internet respondeu por ele.
    fn is_real(&self, address: SocketAddr) -> bool {
        let answers =
            |(local, it): &(SocketAddr, Traversal)| *local == address && it.public.is_some();
        !is_odd(address, self.main) || self.aside.iter().any(answers)
    }

    /// Um endereço que outra pessoa pode alcançar. O do túnel é só daqui.
    fn is_offered(&self, address: SocketAddr) -> bool {
        self.is_real(address) && (address == self.main || !address.ip().is_loopback())
    }

    /// Por onde me alcançam sem o servidor. Só para quem é próximo e me quer por perto também.
    pub fn ways(&self) -> Ways {
        let own = self.sockets.keys().copied().filter(|it| self.is_offered(*it)).collect();
        let aside = self
            .aside
            .iter()
            .filter_map(|(local, traversal)| traversal.public.filter(|public| public != local));
        Ways { own, seen: self.seen(), aside: aside.collect() }
    }

    /// Todos os caminhos a oferecer para a outra pessoa.
    pub fn candidates(&self) -> Result<Vec<Candidate>> {
        let mut all = Vec::new();
        if !self.hidden {
            for address in self.sockets.keys().filter(|it| self.is_offered(**it)) {
                all.push(Candidate::host(*address, "udp")?);
            }
            for outside in self.seen() {
                all.push(Candidate::server_reflexive(outside, self.main, "udp")?);
            }
            for (local, traversal) in &self.aside {
                if let Some(public) = traversal.public.filter(|public| public != local) {
                    all.push(Candidate::server_reflexive(public, *local, "udp")?);
                }
            }
        }
        if let Some(relay) = self.relay.as_ref().filter(|it| it.is_ready) {
            all.push(Candidate::relayed(relay.address, self.main, "udp")?);
        }
        Ok(all)
    }

    /// O endereço fica na mesma rede que este computador.
    pub fn is_near(&self, ip: IpAddr) -> bool {
        // Em IPv6 os vizinhos também têm endereços públicos, com a primeira metade igual à nossa.
        let neighbor = |own: IpAddr| match (own, ip) {
            (IpAddr::V6(own), IpAddr::V6(ip)) => own.segments()[..4] == ip.segments()[..4],
            _ => false,
        };
        is_local(ip) || self.sockets.keys().any(|address| neighbor(address.ip()))
    }

    pub fn send(&self, source: SocketAddr, destination: SocketAddr, data: &[u8]) {
        if self.unplugged {
            return;
        }
        if let Some(relay) = self.relay.as_ref().filter(|it| it.address == source) {
            if let Some(wire) = self.sockets.get(&self.relay_at) {
                relay.send(wire, destination, data);
            }
            return;
        }
        // Um número do repasse não é um endereço de verdade.
        if number_of(destination).is_some() {
            return;
        }
        if let Some(wire) = self.sockets.get(&source).or_else(|| self.found.get(&source)) {
            // Um envio perdido é como um pacote perdido na rede.
            if let Err(error) = wire.send_to(data, destination) {
                let key = format!("mandar {source} {destination} {:?}", error.raw_os_error());
                let (from, to) = (half(source), half(destination));
                note_once(key, format_args!("erro ao mandar de {from} para {to}: {error}"));
            }
        }
    }

    /// Mantém aberto o caminho para fora. Chamar algumas vezes por minuto, ou mais.
    pub fn keep_open(&mut self) {
        if self.dug_at.elapsed() > holes::KEEP {
            self.holes.clear();
            self.hits.clear();
        }
        if !self.unplugged
            && let (Some(outside), Some(wire)) =
                (self.outside.first_mut(), self.sockets.get(&self.main))
        {
            outside.keep(wire);
        }
        if !self.unplugged {
            for (local, traversal) in &mut self.aside {
                traversal.keep(&self.sockets[local]);
            }
        }
        if !self.unplugged
            && let (Some(relay), Some(wire)) = (&mut self.relay, self.sockets.get(&self.relay_at))
        {
            relay.keep(wire);
        }
    }

    /// Fica com o datagrama se ele for de um servidor de fora.
    pub fn takes(&mut self, from: SocketAddr, to: SocketAddr, data: &[u8]) -> bool {
        if to != self.main {
            let aside = self.aside.iter_mut().find(|(local, it)| *local == to && it.owns(from));
            return aside.is_some_and(|(_, traversal)| {
                traversal.receive(data);
                true
            });
        }
        match self.outside.iter_mut().find(|it| it.owns(from)) {
            Some(outside) => {
                outside.receive(data);
                true
            }
            None => false,
        }
    }

    /// Abre o que veio pelo repasse: de quem, por qual endereço daqui, e o conteúdo. `None` se o
    /// datagrama não for dele.
    pub fn unwrap<'a>(
        &mut self,
        from: SocketAddr,
        data: &'a [u8],
    ) -> Option<Option<(SocketAddr, SocketAddr, &'a [u8])>> {
        let relay = self.relay.as_mut().filter(|it| it.owns(from))?;
        let address = relay.address;
        Some(relay.receive(data).map(|(who, content)| (who, address, content)))
    }

    /// Manda algo a `to` de cada uma de muitas portas. O roteador abre um caminho de volta para
    /// cada uma.
    pub fn open_holes(&mut self, to: SocketAddr) {
        if self.unplugged {
            return;
        }
        self.dug_at = Instant::now();
        while self.holes.len() < HOLES {
            let hole = Wire::open(self.main.ip(), self.gateway);
            let Ok(hole) = hole.and_then(|wire| wire.set_nonblocking(true).map(|()| wire)) else {
                break;
            };
            self.holes.push(hole);
        }
        for hole in &self.holes {
            let _ = hole.send_to(holes::KNOCK, to);
        }
    }

    /// As portas que `who` acertou desde a última vez. Elas passam a valer como as outras.
    pub fn hits(&mut self, who: IpAddr) -> Vec<SocketAddr> {
        let mut buffer = [0; 2048];
        let mut index = 0;
        while index < self.holes.len() {
            let Ok((_, from)) = self.holes[index].recv_from(&mut buffer) else {
                index += 1;
                continue;
            };
            let hole = self.holes.swap_remove(index);
            let Ok(local) = hole.local_addr() else { continue };
            if let Some(commands) = &self.commands
                && hole.set_nonblocking(false).is_ok()
                && attend(local, &hole, commands).is_ok()
            {
                self.found.insert(local, hole);
                self.hits.push((local, from.ip()));
            }
        }
        self.hits.extract_if(.., |(_, ip)| *ip == who).map(|(local, _)| local).collect()
    }

    /// Procura, da porta de sempre, uma das que o outro lado abriu.
    pub fn seek(&self, to: SocketAddr) {
        self.send(self.main, to, holes::KNOCK);
    }

    /// Entrega o que chega a `commands`, até a sala acabar.
    pub fn listen(&mut self, commands: &Sender<Command>) -> io::Result<()> {
        self.commands = Some(commands.clone());
        self.sockets.iter().try_for_each(|(local, wire)| attend(*local, wire, commands))
    }
}

fn attend(local: SocketAddr, wire: &Wire, commands: &Sender<Command>) -> io::Result<()> {
    let (wire, commands) = (wire.try_clone()?, commands.clone());
    wire.set_read_timeout(Some(Duration::from_millis(500)))?;
    thread::spawn(move || receive(local, &wire, &commands));
    Ok(())
}

/// Ouve até a sala acabar. Nenhum erro cala esta porta: o aviso de que um envio se perdeu, por
/// exemplo, chega aqui como erro, e a conversa por outros caminhos continua.
fn receive(local: SocketAddr, wire: &Wire, commands: &Sender<Command>) {
    let mut buffer = vec![0; 2048];
    let mut failures = 0_u32;
    loop {
        let command = match wire.recv_from(&mut buffer) {
            Ok((len, from)) => {
                failures = 0;
                Command::Datagram { from, to: local, data: buffer[..len].to_vec() }
            }
            Err(error) => {
                // Uma pausa para notar que a sala acabou não é um erro.
                if !matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) {
                    let key = format!("ouvir {local} {:?}", error.raw_os_error());
                    note_once(key, format_args!("erro ao ouvir em {}: {error}", half(local)));
                    failures += 1;
                    thread::sleep(Duration::from_millis(if failures > 100 { 250 } else { 1 }));
                }
                Command::Nothing
            }
        };
        if commands.send(command).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    /// Um pacote maior do que cabe é um erro no Windows. Antes, o programa parava de ouvir.
    #[test]
    fn no_error_makes_a_socket_deaf() {
        let wire = Wire::open(Ipv4Addr::LOCALHOST.into(), None).unwrap();
        let local = wire.local_addr().unwrap();
        let (commands, received) = channel();
        attend(local, &wire, &commands).unwrap();
        let other = UdpSocket::bind("127.0.0.1:0").unwrap();
        other.send_to(&[1; 3000], local).unwrap();
        other.send_to(b"oi", local).unwrap();
        let limit = Instant::now() + Duration::from_secs(5);
        while let Ok(command) = received.recv_timeout(Duration::from_secs(2)) {
            assert!(Instant::now() < limit, "ficou surdo");
            if matches!(command, Command::Datagram { data, .. } if data == b"oi") {
                return;
            }
        }
        panic!("ficou surdo");
    }

    #[test]
    fn a_made_up_address_is_not_offered() {
        let at = |text: &str| text.parse::<SocketAddr>().unwrap();
        let (home, odd) = (at("10.0.0.7:1"), at("54.232.1.2:1"));
        assert!(is_odd(odd, home));
        assert!(!is_odd(at("192.168.56.1:1"), home) && !is_odd(at("[2804:14d::1]:1"), home));
        // Ligado direto na internet, os públicos são de verdade.
        assert!(!is_odd(odd, at("200.1.2.3:1")) && !is_odd(home, home));
    }
}
