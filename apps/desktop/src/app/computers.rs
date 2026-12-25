//! Os computadores que podem usar a minha conta, e as listas das contas dos outros.

use std::sync::Arc;

use iced::Task;
use nekoyobu_network::{Linked, Pair, PublicKey, Roster, Rosters, clean_name};
use nekoyobu_storage::{Computer, KnownRoster, Links, Store};

use super::alerts::Topic;
use super::{App, Message, now};

/// Contas de que se guarda a lista. As mais antigas saem.
const MOST: usize = 300;

#[derive(Debug, Default)]
pub struct Computers {
    /// Como estão no arquivo, com os nomes. `None` enquanto não vinculei nenhum.
    pub links: Option<Links>,
    linked: Option<Arc<Linked>>,
    pub shown: Shown,
    /// Na ordem em que as conheci.
    known: Vec<(PublicKey, Roster)>,
    /// Outro computador meu atende os amigos agora.
    pub elsewhere: bool,
    /// Esta conta não vale mais aqui.
    is_out: bool,
}

/// O que a tela mostra.
#[derive(Debug, Clone)]
pub struct Shown {
    /// O nome e a chave de cada um, a data e se é este.
    pub all: Vec<(PublicKey, Computer, bool)>,
    /// Este é o que muda a lista.
    pub is_main: bool,
}

impl Default for Shown {
    fn default() -> Self {
        Self { all: Vec::new(), is_main: true }
    }
}

fn seed(hex: &str) -> Option<[u8; 32]> {
    Some(hex.parse::<PublicKey>().ok()?.0)
}

fn pair(hex: &str) -> Option<Pair> {
    Pair::from_seed(seed(hex)?)
}

fn hex(seed: [u8; 32]) -> String {
    PublicKey(seed).to_string()
}

fn read(links: &Links, account: PublicKey) -> Option<Arc<Linked>> {
    let roster: Roster = serde_json::from_str(&links.roster).ok()?;
    // Uma lista de outra conta não serve para esta.
    let device = pair(&links.device).filter(|_| roster.is_from(account))?;
    Some(Arc::new(Linked { device, roster }))
}

/// O nome que o sistema dá a este computador.
fn this_name(usual: &str) -> String {
    let name = if cfg!(windows) {
        std::env::var("COMPUTERNAME").ok()
    } else {
        std::fs::read_to_string("/etc/hostname").ok()
    };
    let name = name.map(|name| clean_name(&name)).filter(|name| !name.is_empty());
    name.unwrap_or_else(|| usual.to_owned())
}

impl Computers {
    pub fn load(store: Option<&Store>, account: Option<PublicKey>) -> Self {
        let Some((store, account)) = store.zip(account) else { return Self::default() };
        let links = store.links();
        let linked = links.as_ref().and_then(|links| read(links, account));
        let known = store.rosters().into_iter().filter_map(|known| {
            let key = known.key.parse().ok()?;
            let roster: Roster = serde_json::from_str(&known.roster).ok()?;
            roster.is_from(key).then_some((key, roster))
        });
        let mut all = Self { known: known.collect(), ..Self::default() };
        all.set(links, linked);
        all
    }

    fn set(&mut self, links: Option<Links>, linked: Option<Arc<Linked>>) {
        self.links = links.filter(|_| linked.is_some());
        self.linked = linked;
        self.shown = self.show();
    }

    pub fn linked(&self) -> Option<Arc<Linked>> {
        self.linked.clone()
    }

    pub fn rosters(&self) -> Rosters {
        self.known.iter().cloned().collect()
    }

    /// Sem lista, qualquer um pode começar uma. Com ela, só o principal a muda.
    fn is_main(&self) -> bool {
        self.links.as_ref().is_none_or(|links| links.keeper.is_some())
    }

    fn show(&self) -> Shown {
        let here = self.linked.as_ref().map(|linked| linked.device.public());
        let all = self.links.iter().flat_map(|links| &links.computers);
        let all = all.filter_map(|it| {
            let key = it.key.parse().ok()?;
            Some((key, it.clone(), Some(key) == here))
        });
        Shown { all: all.collect(), is_main: self.is_main() }
    }

    pub fn is_full(&self) -> bool {
        self.links.as_ref().is_some_and(|links| links.computers.len() >= Roster::MOST)
    }

    /// A lista com mais um computador: a que fica aqui, e a que vai para ele.
    pub fn with(&self, account: [u8; 32], name: &str, here: &str) -> Option<(Links, Links)> {
        let account = Pair::from_seed(account)?;
        let mut mine = match &self.links {
            Some(links) => links.clone(),
            None => {
                let (device, keeper) = (Pair::random()?, Pair::random()?);
                let main = Computer {
                    key: device.public().to_string(),
                    name: this_name(here),
                    since: now(),
                };
                Links {
                    device: hex(device.seed()),
                    keeper: Some(hex(keeper.seed())),
                    roster: String::new(),
                    computers: vec![main],
                }
            }
        };
        let device = Pair::random()?;
        let key = device.public().to_string();
        mine.computers.push(Computer { key, name: name.to_owned(), since: now() });
        let mine = self.signed(mine, &account)?;
        let theirs = Links { device: hex(device.seed()), keeper: None, ..mine.clone() };
        Some((mine, theirs))
    }

    /// A lista sem este. O principal não sai dela.
    pub fn without(&self, account: [u8; 32], key: PublicKey) -> Option<Links> {
        let here = self.linked.as_ref()?.device.public();
        let mut mine = self.links.clone().filter(|_| key != here)?;
        let gone = key.to_string();
        mine.computers.retain(|it| it.key != gone);
        self.signed(mine, &Pair::from_seed(account)?)
    }

    fn signed(&self, links: Links, account: &Pair) -> Option<Links> {
        let keeper = pair(links.keeper.as_ref()?)?;
        let version = self.linked.as_ref().map_or(1, |linked| linked.roster.version + 1);
        let keys = links.computers.iter().filter_map(|it| it.key.parse().ok()).collect();
        let roster = Roster::new(account, &keeper, version, keys);
        let roster = roster.is_from(account.public()).then_some(roster)?;
        Some(Links { roster: serde_json::to_string(&roster).ok()?, ..links })
    }
}

impl App {
    /// Passa a valer esta lista, e quem está ligado fica sabendo.
    pub(super) fn set_links(&mut self, links: Option<Links>) -> bool {
        let is_saved =
            self.store.as_ref().is_some_and(|store| store.save_links(links.as_ref()).is_ok());
        let account = self.identity.as_ref().map(|it| it.key());
        if !is_saved {
            return false;
        }
        let both = links.as_ref().zip(account);
        let linked = both.and_then(|(links, account)| read(links, account));
        self.computers.set(links, linked);
        self.tell_links();
        true
    }

    fn tell_links(&self) {
        let (linked, rosters) = (self.computers.linked(), self.computers.rosters());
        if let Some(desk) = &self.circle.desk {
            desk.set_links(linked.clone(), rosters.clone());
        }
        let friends = self.circle.lives.values().filter_map(|live| live.link.as_ref());
        friends.for_each(|(_, room)| room.set_links(linked.clone(), rosters.clone()));
        self.with_room(|room| room.set_links(linked.clone(), rosters.clone()));
        self.hubs.lives.iter().for_each(|live| live.set_linked(linked.clone()));
    }

    /// Alguém mostrou a lista da conta dele. Já veio conferida.
    pub(super) fn heard_list(&mut self, key: PublicKey, roster: Roster) {
        let known = &mut self.computers.known;
        match known.iter_mut().find(|(it, _)| *it == key) {
            Some((_, old)) if roster.replaces(old) => *old = roster,
            Some(_) => return,
            None => {
                known.push((key, roster));
                let over = known.len().saturating_sub(MOST);
                known.drain(..over);
            }
        }
        if let Some(store) = &self.store {
            let all = known.iter().filter_map(|(key, roster)| {
                Some(KnownRoster {
                    key: key.to_string(),
                    roster: serde_json::to_string(roster).ok()?,
                })
            });
            let _ = store.save_rosters(all.collect());
        }
        self.tell_links();
    }

    /// Mostraram uma lista da minha conta em que este computador não está. De um servidor, ela ainda
    /// não foi conferida.
    pub(super) fn heard_unlinked(&mut self, roster: &Roster) {
        let is_mine = self.identity.as_ref().is_some_and(|it| roster.is_from(it.key()));
        let is_out = self.computers.linked.as_ref().is_none_or(|linked| {
            roster.replaces(&linked.roster) && !roster.devices.contains(&linked.device.public())
        });
        self.computers.is_out |= is_mine && is_out;
    }

    /// Fecha a conta que não vale mais aqui, e diz por quê.
    pub(super) fn follow_unlinked(&mut self) -> Task<Message> {
        if !self.computers.is_out {
            return Task::none();
        }
        if let Some(store) = &self.store {
            let _ = store.set_unlinked();
        }
        let left = self.leave_profile();
        self.show_unlinked();
        left
    }

    /// Tira um computador da lista.
    pub(super) fn unlink(&mut self, key: PublicKey) {
        let links = self.seed.and_then(|seed| self.computers.without(seed, key));
        let is_done = links.is_some_and(|links| self.set_links(Some(links)));
        let t = &self.t().settings;
        let words = if is_done { t.unlink_done } else { t.carry_failed };
        self.news = Topic::done(is_done).tell(words);
    }
}

#[cfg(test)]
mod tests {
    use nekoyobu_storage::{Bond, Friend};

    use super::super::carry::{Carry, CarryMessage, Luggage};
    use super::super::gate::Step;
    use super::super::tests::{app, until};
    use super::*;
    use crate::ui::friends::FriendsMessage as Said;

    fn place(name: &str) -> std::path::PathBuf {
        let folder = std::env::temp_dir().join(format!("turma-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    /// Alguém com onde salvar, e com os amigos ligados.
    fn someone(name: &str, folder: &std::path::Path) -> App {
        let mut app = app(name);
        let store = Store::at(folder);
        let (identity, seed) = super::super::identity(Some(&store)).unwrap();
        app.code = Some(nekoyobu_network::code(identity.key()));
        (app.identity, app.seed) = (Some(Arc::new(identity)), Some(seed));
        app.store = Some(store);
        app.settings.interface.friends = true;
        app
    }

    /// O mesmo computador, aberto de novo no mesmo perfil.
    fn again(folder: &std::path::Path) -> App {
        let mut app = someone("", folder);
        app.settings = Store::at(folder).load();
        let account = app.identity.as_ref().map(|it| it.key());
        app.computers = Computers::load(app.store.as_ref(), account);
        app
    }

    /// Faz tempo que entrou aqui.
    fn settle(app: &mut App) {
        app.entered =
            std::time::Instant::now().checked_sub(std::time::Duration::from_secs(60)).unwrap();
    }

    fn gave_place(app: &App) -> bool {
        app.gate.as_ref().is_some_and(|gate| matches!(gate.step, Step::Elsewhere))
    }

    fn say(app: &mut App, message: CarryMessage) {
        drop(app.update(Message::Carry(message)));
    }

    /// O arquivo que o principal faz para outro computador, sem a janela que pergunta onde salvar.
    fn link(main: &mut App, name: &str) -> (Vec<u8>, String) {
        say(main, CarryMessage::Link);
        say(main, CarryMessage::Name(name.into()));
        let Carry::Naming(name) = main.carrying.clone() else { panic!("{:?}", main.carrying) };
        let (mine, theirs) = main.computers.with(main.seed.unwrap(), &name, "aqui").unwrap();
        main.new_links = Some(mine);
        let (file, code) = main.luggage_with(Some(theirs)).unwrap();
        say(main, CarryMessage::Saved(Some(code.clone())));
        assert!(matches!(&main.carrying, Carry::Saved { links: true, .. }));
        say(main, CarryMessage::Close);
        (file, code)
    }

    #[test]
    fn an_account_works_on_two_computers_until_one_is_unlinked() {
        let folders = ["principal", "segundo", "amigo"].map(|it| place(&format!("vinculo-{it}")));
        let mut main = someone("Ana", &folders[0]);
        let mut leo = someone("Leo", &folders[2]);
        let (a, l) = (main.identity.as_ref().unwrap().key(), leo.identity.as_ref().unwrap().key());
        let _ = main.update(Message::Friends(Said::Draft(leo.code.clone().unwrap())));
        let _ = main.update(Message::Friends(Said::Add));
        let wants =
            |app: &App| app.settings.friends.iter().any(|it: &Friend| it.bond == Bond::Wants);
        until([&mut main, &mut leo], "pedido", |_, leo| wants(leo));
        let _ = leo.update(Message::Friends(Said::Answer(main.code.clone().unwrap(), true)));
        let online = |app: &App, key| app.circle.lives.get(&key).is_some_and(|it| it.is_online());
        until([&mut main, &mut leo], "amigos", |main, leo| online(main, l) && online(leo, a));

        // Sem vincular nada, nada aparece e nada muda.
        assert!(main.computers.shown.all.is_empty() && main.computers.shown.is_main);
        let (file, code) = link(&mut main, "Notebook");
        assert_eq!(main.computers.shown.all.len(), 2);
        assert_eq!(main.computers.shown.all[1].1.name, "Notebook");
        until([&mut main, &mut leo], "a lista", |_, leo| leo.computers.rosters().len() == 1);

        // O outro importa o arquivo, e passa a ser Ana também. Ele não muda a lista.
        let mut other = someone("Outra", &folders[1]);
        assert!(other.adopt(Luggage::open(&file, &code).unwrap()));
        assert_eq!(other.identity.as_ref().unwrap().key(), a);
        let shown = &other.computers.shown;
        assert!(!shown.is_main && shown.all.len() == 2 && shown.all[1].2);
        let main_key = shown.all[0].0;
        assert!(other.computers.without(other.seed.unwrap(), main_key).is_none());
        assert!(other.computers.with(other.seed.unwrap(), "x", "y").is_none());
        // O que se salvou vale ao abrir de novo.
        let saved = Computers::load(other.store.as_ref(), Some(a));
        assert!(saved.shown.all == other.computers.shown.all && !saved.shown.is_main);

        // A conta fica ativa em um por vez: o de antes volta à escolha dos perfis, e diz por quê.
        settle(&mut main);
        until([&mut main, &mut other], "dar lugar", |main, _| gave_place(main));
        let is_me = |app: &App| app.identity.as_ref().is_some_and(|it| it.key() == a);
        assert!(main.store.is_none() && !is_me(&main) && is_me(&other) && !gave_place(&other));
        until([&mut other, &mut leo], "no outro", |other, leo| online(other, l) && online(leo, a));
        let mut main = again(&folders[0]);
        settle(&mut other);
        until([&mut main, &mut other], "de volta", |_, other| gave_place(other));
        assert!(main.gate.is_none());
        until([&mut main, &mut leo], "com Leo", |main, leo| online(main, l) && online(leo, a));

        // Desvincular pergunta antes. O principal não sai da própria lista.
        let laptop = main.computers.shown.all[1].0;
        say(&mut main, CarryMessage::AskUnlink(Some(laptop)));
        assert!(main.has_dialog() && main.computers.shown.all.len() == 2);
        assert!(main.computers.without(main.seed.unwrap(), main_key).is_none());
        say(&mut main, CarryMessage::Unlink(laptop));
        assert!(!main.has_dialog() && main.computers.shown.all.len() == 1);
        until([&mut main, &mut leo], "lista nova", |_, leo| {
            leo.computers.rosters().values().all(|roster| roster.devices.len() == 1)
        });
        for thread in main.circle.close() {
            let _ = thread.join();
        }
        until([&mut leo, &mut App::new(Default::default(), None, None)], "Ana saiu", |leo, _| {
            !online(leo, a)
        });
        // O outro entra de novo, Leo recusa, e ele fecha a conta e diz por quê.
        let mut other = again(&folders[1]);
        until([&mut other, &mut leo], "recusado", |other, leo| {
            assert!(!online(leo, a), "Leo aceitou quem foi desvinculado");
            other.gate.as_ref().is_some_and(|gate| matches!(gate.step, Step::Unlinked))
        });
        assert!(other.store.is_none() && Store::at(&folders[1]).is_unlinked());
        // Nada do que havia nele foi apagado.
        assert!(!Store::at(&folders[1]).load().friends.is_empty());
        for folder in folders {
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}
