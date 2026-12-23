//! Servidores de grupo: criar, entrar, conversar e guardar a configuração dos que são meus.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

use bandolargo_audio::Cue;
use bandolargo_hub::{
    Address, Ask, Attached, Channel, Client, Event, Key, Phase, Post, Role, Setup, State, Trouble,
    download, upload,
};
use bandolargo_network::{PublicKey, clean_file_name, clean_name, clean_text};
use bandolargo_storage::SavedServer;
use iced::Task;

use super::{App, Message, dialog, in_background};
use crate::journal;
use crate::ui::files::size;

/// O que vai junto na pasta exportada, para quem hospeda.
const COMPOSE: &str = include_str!("../../../server/docker/compose.yml");
const READ_ME: &str = include_str!("../../../server/docker/LEIA-ME.txt");
const UPDATE_SH: &str = include_str!("../../../server/docker/atualizar.sh");
const UPDATE_BAT: &str = include_str!("../../../server/docker/atualizar.bat");

#[derive(Debug, Clone)]
pub enum HubMessage {
    /// Vai para esta página, ou de volta ao início.
    Go(Option<HubPage>),
    Name(String),
    Create,
    Address(String),
    SaveAddress,
    Code(String),
    Enter,
    Export,
    Exported(Option<bool>),
    Channel(i64),
    Draft(String),
    Attach,
    Chosen(Vec<PathBuf>),
    Detach(usize),
    Send,
    /// O que foi escrito com arquivos, pronto para ir. `None` se algum não foi.
    Uploaded(usize, i64, String, Option<Vec<Attached>>),
    Older,
    Delete(i64),
    Download(Attached),
    Downloaded(Option<String>),
    Search(String),
    Find,
    NewChannel(String),
    AddChannel,
    AskDrop(Option<i64>),
    Drop(i64),
    Keep(Channel),
    EnterVoice(i64),
    NewVoice(String),
    AddVoice,
    AskDropVoice(Option<i64>),
    DropVoice(i64),
    Rename,
    Admit(PublicKey, bool),
    SetRole(PublicKey, Role),
    /// Passar a posse não se desfaz sozinho: pergunta antes.
    AskGive(Option<PublicKey>),
    Give(PublicKey),
    Ban(PublicKey),
    Leave {
        erase: bool,
    },
    Remove,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HubPage {
    Create,
    /// Avisa antes de entrar em um servidor.
    Enter,
    Talk(usize),
    Manage(usize),
}

/// Um servidor da lista, ligado ou tentando.
#[derive(Debug, Default)]
pub struct Live {
    /// `None` enquanto não tem endereço.
    client: Option<Client>,
    pub state: State,
    pub channel: Option<i64>,
    pub draft: String,
    pub files: Vec<PathBuf>,
    /// Quanto dos arquivos já foi, de 0 a 100.
    pub sending: Option<Arc<AtomicU32>>,
    /// Canais de que já pedi as mensagens. A ligação os mantém em dia.
    opened: Vec<i64>,
    tickets: u64,
}

#[derive(Debug, Default)]
pub struct Hubs {
    /// Na mesma ordem da lista salva.
    pub lives: Vec<Live>,
    pub page: Option<HubPage>,
    pub name: String,
    pub address: String,
    pub code: String,
    pub search: String,
    pub new_channel: String,
    /// Canal que a pessoa talvez queira apagar.
    pub dropping: Option<i64>,
    pub new_voice: String,
    pub dropping_voice: Option<i64>,
    /// Quem talvez receba a posse do servidor.
    pub giving: Option<PublicKey>,
}

impl Live {
    pub(super) fn ask(&self, ask: Ask) {
        if let Some(client) = &self.client {
            client.ask(ask);
        }
    }

    /// Canais com algo por ler.
    pub fn unread(&self, saved: &SavedServer) -> usize {
        let is_new =
            |it: &&Channel| it.last > saved.seen.get(&it.id.to_string()).copied().unwrap_or(0);
        self.state.channels.iter().filter(is_new).count()
    }
}

/// Grava a pasta e a mostra.
fn write_kit(folder: &Path, setup: &Setup) -> std::io::Result<()> {
    let compose = write_kit_files(folder, setup)?;
    bandolargo_window::reveal(&compose);
    Ok(())
}

fn write_kit_files(folder: &Path, setup: &Setup) -> std::io::Result<PathBuf> {
    // Um nome que serve em qualquer sistema.
    let folder = folder.join(clean_file_name(&format!("Servidor {}", setup.name)));
    setup.write(&folder.join("dados"))?;
    std::fs::write(folder.join("compose.yml"), COMPOSE)?;
    // O Bloco de Notas antigo só separa as linhas assim.
    std::fs::write(folder.join("LEIA-ME.txt"), READ_ME.replace('\n', "\r\n"))?;
    std::fs::write(folder.join("atualizar.sh"), UPDATE_SH)?;
    std::fs::write(folder.join("atualizar.bat"), UPDATE_BAT.replace('\n', "\r\n"))?;
    Ok(folder.join("compose.yml"))
}

impl App {
    /// O servidor à vista.
    fn shown(&self) -> Option<usize> {
        match self.hubs.page? {
            HubPage::Talk(index) | HubPage::Manage(index) => {
                Some(index).filter(|index| *index < self.hubs.lives.len())
            }
            HubPage::Create | HubPage::Enter => None,
        }
    }

    fn is_talk_shown(&self, index: usize) -> bool {
        self.hubs.page == Some(HubPage::Talk(index)) && self.is_hub_shown() && self.focused
    }

    /// Liga-se aos servidores da lista que ainda não têm ligação, e ouve os que têm.
    pub(super) fn follow_hubs(&mut self) {
        if self.settings.interface.terms < super::TERMS {
            return;
        }
        let count = self.settings.servers.len();
        self.hubs.lives.resize_with(count, Live::default);
        let name = clean_name(&self.settings.interface.nickname);
        for (index, saved) in self.settings.servers.iter().enumerate() {
            let live = &mut self.hubs.lives[index];
            let (None, Ok(address), Some(seed)) =
                (&live.client, saved.address.parse::<Address>(), self.seed)
            else {
                continue;
            };
            if let Some(me) = Key::from_seed(seed).filter(|_| !name.is_empty()) {
                let code = Some(std::mem::take(&mut self.hubs.code)).filter(|it| !it.is_empty());
                let known = saved.key.parse().ok();
                live.client = Some(Client::open(address, me, name.clone(), known, code));
            }
        }
        let mut has_changed = false;
        for index in 0..count {
            has_changed |= self.follow_hub(index);
        }
        if has_changed {
            self.persist();
        }
    }

    /// Verdadeiro quando há algo novo para salvar.
    fn follow_hub(&mut self, index: usize) -> bool {
        let is_shown = self.is_talk_shown(index);
        let live = &mut self.hubs.lives[index];
        let Some(client) = &live.client else { return false };
        client.refresh(&mut live.state);
        let events: Vec<_> = std::iter::from_fn(|| client.poll()).collect();
        let saved = &mut self.settings.servers[index];
        let before = saved.clone();
        if !live.state.server.is_empty() {
            saved.name.clone_from(&live.state.server);
        }
        if let Some(key) = live.state.key.filter(|_| live.state.phase == Phase::Open) {
            saved.key = key.to_string();
        }
        let ids = || live.state.channels.iter().map(|channel| channel.id);
        if live.channel.is_none_or(|id| ids().all(|known| known != id)) {
            live.channel = ids().next();
        }
        if live.state.phase == Phase::Open {
            saved.seen.retain(|id, _| ids().any(|known| known.to_string() == *id));
        }
        if let Some(id) = live.channel.filter(|_| is_shown && live.state.phase == Phase::Open) {
            if !live.opened.contains(&id) {
                live.ask(Ask::History { channel: id, before: None });
                live.opened.push(id);
            }
            let last = live.state.channels.iter().find(|it| it.id == id).map_or(0, |it| it.last);
            if saved.seen.get(&id.to_string()).copied().unwrap_or(0) < last {
                saved.seen.insert(id.to_string(), last);
            }
        }
        let has_changed = *saved != before;
        for event in events {
            self.hear_hub(index, &event);
        }
        has_changed
    }

    fn hear_hub(&mut self, index: usize, event: &Event) {
        let t = &self.t().hub;
        let live = &self.hubs.lives[index];
        match event {
            Event::Said(said) => {
                if !self.is_talk_shown(index) || live.channel != Some(said.post.channel) {
                    self.is_calling |= !self.focused;
                    self.play(Cue::MessageGroup);
                }
            }
            Event::Knocked(name) => {
                let words = (t.knocked)(name, &live.state.server);
                self.news = Some((words, Instant::now()));
                self.play(Cue::JoinRequest);
            }
            Event::Trouble(trouble) => {
                let most = live.state.limits.map_or(0, |limits| limits.file);
                let words = match trouble {
                    Trouble::NotAllowed => t.not_allowed.to_owned(),
                    Trouble::Gone => t.gone.to_owned(),
                    Trouble::TooBig => (t.too_big)(&size(most, self.t())),
                    Trouble::Full => t.full.to_owned(),
                    Trouble::TooFast => t.too_fast.to_owned(),
                    Trouble::Broken => t.broken.to_owned(),
                };
                self.news = Some((words, Instant::now()));
            }
        }
    }

    /// Esquece as ligações: a lista ou quem eu sou mudou.
    pub(super) fn reopen_hubs(&mut self) {
        self.hubs.lives.clear();
    }

    fn say_in_hub(&mut self, index: usize, channel: i64, text: String, files: Vec<Attached>) {
        let (Some(live), Some(me)) =
            (self.hubs.lives.get_mut(index), self.seed.and_then(Key::from_seed))
        else {
            return;
        };
        let Some(server) = live.state.key else { return };
        live.tickets += 1;
        let ticket = live.tickets;
        let post = Post::write(&me, server, (channel, journal::now()), text, files);
        live.ask(Ask::Say { ticket, post });
    }

    pub(super) fn hub(&mut self, message: HubMessage) -> Task<Message> {
        // O que se faz com o servidor à vista.
        let shown = self.shown();
        let ask = |app: &Self, ask: Ask| {
            if let Some(live) = shown.and_then(|index| app.hubs.lives.get(index)) {
                live.ask(ask);
            }
        };
        match message {
            HubMessage::Go(page) => {
                self.hubs.page = page;
                (self.hubs.dropping, self.hubs.dropping_voice) = (None, None);
                self.hubs.giving = None;
                (self.hubs.name, self.hubs.search) = Default::default();
                if let Some(index) = self.shown() {
                    let saved = &self.settings.servers[index];
                    self.hubs.address.clone_from(&saved.address);
                    self.hubs.name.clone_from(&saved.name);
                    self.hubs.lives[index].state.found = None;
                }
            }
            HubMessage::Name(name) => self.hubs.name = name,
            HubMessage::Create => {
                let owner = self.identity.as_ref().map(|identity| identity.key());
                let is_full = self.settings.servers.len() >= SavedServer::MOST;
                let Ok(setup) = Setup::new(&self.hubs.name, owner) else { return Task::none() };
                if is_full || owner.is_none() {
                    return Task::none();
                }
                let key = setup.key().map(|key| key.public().to_string()).unwrap_or_default();
                self.settings.servers.push(SavedServer {
                    name: setup.name.clone(),
                    key,
                    setup: setup.text(),
                    ..SavedServer::default()
                });
                self.hubs.lives.push(Live::default());
                self.persist();
                let index = self.settings.servers.len() - 1;
                return self.hub(HubMessage::Go(Some(HubPage::Manage(index))));
            }
            HubMessage::Address(address) => self.hubs.address = address,
            HubMessage::SaveAddress => {
                let address = self.hubs.address.parse::<Address>();
                if let (Some(index), Ok(address)) = (shown, address) {
                    self.settings.servers[index].address = address.to_string();
                    self.hubs.lives[index] = Live::default();
                    self.persist();
                    self.follow_hubs();
                }
            }
            HubMessage::Code(code) => self.hubs.code = code,
            HubMessage::Enter => {
                let Ok(address) = self.hubs.address.parse::<Address>() else {
                    return Task::none();
                };
                let address = address.to_string();
                let servers = &mut self.settings.servers;
                let known = servers.iter().position(|server| server.address == address);
                let index = known.unwrap_or_else(|| {
                    // Até ele contar o nome, vale o endereço.
                    let name = address.clone();
                    servers.push(SavedServer { address, name, ..SavedServer::default() });
                    servers.len() - 1
                });
                self.invite.clear();
                self.persist();
                // Já na lista, mas agora com o código de dono: precisa se apresentar de novo.
                if !self.hubs.code.trim().is_empty()
                    && let Some(live) = self.hubs.lives.get_mut(index)
                {
                    *live = Live::default();
                }
                self.follow_hubs();
                return self.hub(HubMessage::Go(Some(HubPage::Talk(index))));
            }
            HubMessage::Export => {
                let setup = shown.and_then(|index| self.setup_of(index));
                let Some(setup) = setup.map(Arc::new) else {
                    return self.hub(HubMessage::Exported(Some(false)));
                };
                let chosen = dialog(self.main, |dialog| dialog.pick_folder());
                return chosen.and_then(move |folder| {
                    let (folder, setup) = (folder.path().to_owned(), setup.clone());
                    in_background(move || write_kit(&folder, &setup).is_ok())
                        .map(|done| Message::Hub(HubMessage::Exported(done)))
                });
            }
            HubMessage::Exported(done) => {
                let t = &self.t().hub;
                let words = if done == Some(true) { t.exported } else { t.export_failed };
                self.news = Some((words.to_owned(), Instant::now()));
            }
            HubMessage::Channel(id) => {
                if let Some(live) = shown.and_then(|index| self.hubs.lives.get_mut(index)) {
                    live.channel = Some(id);
                    live.state.found = None;
                }
                self.follow_hubs();
            }
            HubMessage::Draft(text) => {
                if let Some(live) = shown.and_then(|index| self.hubs.lives.get_mut(index)) {
                    live.draft = text;
                }
            }
            HubMessage::Attach => {
                let chosen = dialog(self.main, |dialog| dialog.pick_files());
                return chosen.and_then(|files| {
                    let files = files.iter().map(|file| file.path().to_owned()).collect();
                    Task::done(Message::Hub(HubMessage::Chosen(files)))
                });
            }
            HubMessage::Chosen(files) => {
                let Some(index) = shown else { return Task::none() };
                let live = &mut self.hubs.lives[index];
                let most = live.state.limits.map_or(0, |limits| limits.file);
                let len = |path: &PathBuf| std::fs::metadata(path).map_or(0, |it| it.len());
                let (fit, big): (Vec<_>, Vec<_>) =
                    files.into_iter().partition(|path| (1..=most).contains(&len(path)));
                live.files.extend(fit);
                live.files.truncate(Post::MOST_FILES);
                if !big.is_empty() {
                    self.hear_hub(index, &Event::Trouble(Trouble::TooBig));
                }
            }
            HubMessage::Detach(at) => {
                if let Some(live) = shown.and_then(|index| self.hubs.lives.get_mut(index))
                    && at < live.files.len()
                {
                    live.files.remove(at);
                }
            }
            HubMessage::Send => return self.send_in_hub(),
            HubMessage::Uploaded(index, channel, text, files) => {
                let Some(live) = self.hubs.lives.get_mut(index) else { return Task::none() };
                live.sending = None;
                if let Some(files) = files {
                    live.files.clear();
                    self.say_in_hub(index, channel, text, files);
                } else {
                    // Fica tudo como estava, para tentar de novo.
                    live.draft = text;
                    let words = self.t().hub.send_failed.to_owned();
                    self.news = Some((words, Instant::now()));
                }
            }
            HubMessage::Older => {
                if let Some(live) = shown.and_then(|index| self.hubs.lives.get(index))
                    && let Some(channel) = live.channel
                    && let Some(oldest) =
                        live.state.pages.get(&channel).and_then(|it| it.all.first())
                {
                    live.ask(Ask::History { channel, before: Some(oldest.id) });
                }
            }
            HubMessage::Delete(id) => ask(self, Ask::Delete { id }),
            HubMessage::Download(file) => return self.get_from_hub(file),
            HubMessage::Downloaded(name) => {
                let t = &self.t().hub;
                let words = name.map_or_else(|| t.get_failed.to_owned(), |name| (t.saved)(&name));
                self.news = Some((words, Instant::now()));
            }
            HubMessage::Search(text) => {
                self.hubs.search = text;
                if self.hubs.search.trim().is_empty()
                    && let Some(live) = shown.and_then(|index| self.hubs.lives.get_mut(index))
                {
                    live.state.found = None;
                }
            }
            HubMessage::Find => {
                let text = self.hubs.search.trim().to_owned();
                if !text.is_empty() {
                    ask(self, Ask::Search { text });
                }
            }
            HubMessage::NewChannel(name) => self.hubs.new_channel = name,
            HubMessage::AddChannel => {
                let name = std::mem::take(&mut self.hubs.new_channel);
                ask(self, Ask::NewChannel { name });
            }
            HubMessage::AskDrop(id) => self.hubs.dropping = id,
            HubMessage::Drop(id) => {
                self.hubs.dropping = None;
                ask(self, Ask::DropChannel { id });
            }
            HubMessage::Keep(channel) => ask(self, Ask::ChangeChannel(channel)),
            HubMessage::EnterVoice(id) => {
                if let Some(index) = shown {
                    self.enter_voice(index, id);
                }
            }
            HubMessage::NewVoice(name) => self.hubs.new_voice = name,
            HubMessage::AddVoice => {
                let name = std::mem::take(&mut self.hubs.new_voice);
                ask(self, Ask::NewVoice { name });
            }
            HubMessage::AskDropVoice(id) => self.hubs.dropping_voice = id,
            HubMessage::DropVoice(id) => {
                self.hubs.dropping_voice = None;
                ask(self, Ask::DropVoice { id });
            }
            HubMessage::Rename => {
                let name = self.hubs.name.clone();
                ask(self, Ask::RenameServer { name });
            }
            HubMessage::Admit(key, yes) => ask(self, Ask::Admit { key, yes }),
            HubMessage::SetRole(key, role) => ask(self, Ask::SetRole { key, role }),
            HubMessage::AskGive(key) => self.hubs.giving = key,
            HubMessage::Give(key) => {
                self.hubs.giving = None;
                ask(self, Ask::SetRole { key, role: Role::Owner });
            }
            HubMessage::Ban(key) => ask(self, Ask::Ban { key, on: true }),
            HubMessage::Leave { erase } => {
                ask(self, Ask::Leave { erase });
                // Dá tempo de o pedido sair antes de a ligação acabar.
                if let Some(live) = shown.and_then(|index| self.hubs.lives.get_mut(index))
                    && let Some(client) = live.client.take()
                {
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_secs(3));
                        drop(client);
                    });
                }
                return self.hub(HubMessage::Remove);
            }
            HubMessage::Remove => {
                if let Some(index) = shown {
                    self.settings.servers.remove(index);
                    self.hubs.lives.remove(index);
                    self.hubs.page = None;
                    self.persist();
                }
            }
        }
        Task::none()
    }

    pub(super) fn setup_of(&self, index: usize) -> Option<Setup> {
        let saved = self.settings.servers.get(index)?;
        let mut setup = Setup::parse(&saved.setup).ok()?;
        setup.name.clone_from(&saved.name);
        Some(setup)
    }

    fn send_in_hub(&mut self) -> Task<Message> {
        let Some(index) = self.shown() else { return Task::none() };
        let live = &mut self.hubs.lives[index];
        let text = clean_text(&live.draft);
        let (Some(channel), Some(server)) = (live.channel, live.state.key) else {
            return Task::none();
        };
        if live.sending.is_some() || (text.is_empty() && live.files.is_empty()) {
            return Task::none();
        }
        live.draft.clear();
        if live.files.is_empty() {
            self.say_in_hub(index, channel, text, Vec::new());
            return Task::none();
        }
        let address = self.settings.servers[index].address.parse::<Address>();
        let (Ok(address), Some(me)) = (address, self.seed.and_then(Key::from_seed)) else {
            return Task::none();
        };
        let (files, progress) = (live.files.clone(), Arc::new(AtomicU32::new(0)));
        live.sending = Some(progress.clone());
        in_background(move || {
            let count = files.len();
            let sent = files.iter().enumerate().map(|(at, path)| {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                let name = clean_file_name(&name);
                #[allow(
                    clippy::cast_precision_loss,
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss
                )]
                let step = |part: f32| {
                    let percent = (at as f32 + part) / count as f32 * 100.0;
                    progress.store(percent as u32, Ordering::Relaxed);
                    true
                };
                upload((&address, &me, server), path, name, step).ok()
            });
            sent.collect::<Option<Vec<_>>>()
        })
        .map(move |files| {
            Message::Hub(HubMessage::Uploaded(index, channel, text.clone(), files.flatten()))
        })
    }

    fn get_from_hub(&self, file: Attached) -> Task<Message> {
        let saved = self.shown().and_then(|index| self.settings.servers.get(index));
        let place = saved.and_then(|saved| {
            Some((saved.address.parse::<Address>().ok()?, saved.key.parse::<PublicKey>().ok()?))
        });
        let (Some((address, server)), Some(seed)) = (place, self.seed) else {
            return Task::none();
        };
        // O nome veio de outra pessoa.
        let name = clean_file_name(&file.name);
        let suggested = name.clone();
        let chosen = dialog(self.main, move |dialog| dialog.set_file_name(&suggested).save_file());
        chosen.and_then(move |chosen| {
            let (path, address, file) = (chosen.path().to_owned(), address.clone(), file.clone());
            let name = name.clone();
            in_background(move || {
                let me = Key::from_seed(seed)?;
                download((&address, &me, server), &file, &path, |_| true).ok()?;
                bandolargo_window::reveal(&path);
                Some(name)
            })
            .map(|name| Message::Hub(HubMessage::Downloaded(name.flatten())))
        })
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use bandolargo_server::Server;

    use super::super::tests::{app, until};
    use super::*;

    fn say(app: &mut App, text: &str) {
        let _ = app.update(Message::Hub(HubMessage::Draft(text.into())));
        let _ = app.update(Message::Hub(HubMessage::Send));
    }

    fn texts(app: &App) -> Vec<&str> {
        let live = &app.hubs.lives[0];
        let pages = live.channel.and_then(|id| live.state.pages.get(&id));
        pages.map_or_else(Vec::new, |it| it.all.iter().map(|it| it.post.text.as_str()).collect())
    }

    /// Ana cria e hospeda, Leo entra pelo endereço, e os dois conversam.
    #[test]
    fn a_server_is_made_here_and_friends_enter_by_its_address() {
        let hub = |app: &mut App, message| drop(app.handle(Message::Hub(message)));
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        hub(&mut ana, HubMessage::Go(Some(HubPage::Create)));
        hub(&mut ana, HubMessage::Name("Toca do bando".into()));
        hub(&mut ana, HubMessage::Create);
        assert_eq!(ana.hubs.page, Some(HubPage::Manage(0)));

        // A pasta que ela exporta é a que o servidor usa.
        let folder = std::env::temp_dir().join(format!("bando-kit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let data = folder.join("dados");
        let setup = Setup { port: 0, ..ana.setup_of(0).unwrap() };
        setup.write(&data).unwrap();
        let read = Setup::read(&data).unwrap();
        assert_eq!(read, setup);
        let server = Server::start(&data, &read, &[Ipv4Addr::LOCALHOST.into()]).unwrap();
        assert!(server.code.is_none(), "a dona já vem na configuração");
        let address = format!("127.0.0.1:{}", server.address.port());

        hub(&mut ana, HubMessage::Address("isto não".into()));
        hub(&mut ana, HubMessage::SaveAddress);
        assert!(ana.settings.servers[0].address.is_empty());
        hub(&mut ana, HubMessage::Address(address.clone()));
        hub(&mut ana, HubMessage::SaveAddress);
        hub(&mut ana, HubMessage::Go(Some(HubPage::Talk(0))));

        // Pelo mesmo campo do convite, e com o aviso antes.
        let _ = leo.update(Message::Pasted(Some(address)));
        assert!(!leo.bad_invite);
        let _ = leo.update(Message::PrepareJoin);
        assert!(leo.hubs.page == Some(HubPage::Enter) && leo.settings.servers.is_empty());
        hub(&mut leo, HubMessage::Enter);
        until([&mut ana, &mut leo], "Leo esperar", |ana, leo| {
            leo.hubs.lives[0].state.phase == Phase::Waiting
                && ana.hubs.lives[0].state.waiting.len() == 1
        });
        assert!(ana.news.as_ref().is_some_and(|(words, _)| words.contains("Leo")));
        assert_eq!(leo.settings.servers[0].name, "Toca do bando");
        let key = ana.hubs.lives[0].state.waiting[0].key;
        hub(&mut ana, HubMessage::Admit(key, true));
        until([&mut ana, &mut leo], "Leo entrar", |ana, leo| {
            [ana, leo].iter().all(|app| {
                app.hubs.lives[0].state.phase == Phase::Open
                    && app.hubs.lives[0].channel.is_some()
                    && app.hubs.lives[0].opened.len() == 1
            })
        });

        say(&mut leo, "cheguei <3");
        until([&mut ana, &mut leo], "a conversa", |ana, leo| {
            texts(ana) == ["cheguei <3"] && texts(leo) == ["cheguei <3"]
        });
        // Lida, porque está à vista. Fora dela, fica por ler.
        assert_eq!(ana.hubs.lives[0].unread(&ana.settings.servers[0]), 0);
        // O botão de voltar do mouse também sai do servidor, e o de avançar volta a ele.
        let _ = ana.handle(Message::Go(false));
        assert_ne!(ana.hubs.page, Some(HubPage::Talk(0)));
        let _ = ana.handle(Message::Go(true));
        assert_eq!(ana.hubs.page, Some(HubPage::Talk(0)));
        hub(&mut ana, HubMessage::Go(None));
        say(&mut leo, "alguém?");
        until([&mut ana, &mut leo], "por ler", |ana, _| {
            ana.hubs.lives[0].unread(&ana.settings.servers[0]) == 1
        });
        // A chave só fica com quem criou.
        assert!(leo.settings.servers[0].setup.is_empty());
        assert_eq!(leo.settings.servers[0].key, ana.settings.servers[0].key);
        let _ = leo.update(Message::Hub(HubMessage::Leave { erase: false }));
        assert!(leo.settings.servers.is_empty() && leo.hubs.page.is_none());
        until([&mut ana, &mut leo], "Leo sair", |ana, _| {
            ana.hubs.lives[0].state.members.len() == 1
        });
        drop((ana, leo, server));
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Entrar sem o código e só depois lembrar dele também faz de alguém o dono.
    #[test]
    fn the_owner_code_works_on_a_second_try() {
        let hub = |app: &mut App, message| drop(app.handle(Message::Hub(message)));
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        let folder = std::env::temp_dir().join(format!("bando-codigo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let setup = Setup { port: 0, ..Setup::new("Toca", None).unwrap() };
        let server = Server::start(&folder, &setup, &[Ipv4Addr::LOCALHOST.into()]).unwrap();
        let address = format!("127.0.0.1:{}", server.address.port());
        let enter = |app: &mut App, code: &str| {
            let _ = app.update(Message::Pasted(Some(address.clone())));
            let _ = app.update(Message::PrepareJoin);
            hub(app, HubMessage::Code(code.into()));
            hub(app, HubMessage::Enter);
        };
        enter(&mut ana, "");
        until([&mut ana, &mut leo], "esperar", |ana, _| {
            ana.hubs.lives[0].state.phase == Phase::Waiting
        });
        enter(&mut ana, server.code.as_ref().unwrap());
        until([&mut ana, &mut leo], "ser dona", |ana, _| {
            let state = &ana.hubs.lives[0].state;
            state.phase == Phase::Open && state.role == Role::Owner
        });
        assert!(ana.settings.servers.len() == 1 && ana.hubs.code.is_empty());
        drop((ana, leo, server));
        std::fs::remove_dir_all(folder).unwrap();
    }

    fn press(app: &mut App, message: HubMessage) {
        drop(app.handle(Message::Hub(message)));
    }

    /// Ana, a dona, e Leo, com foto, em um servidor com um canal de voz.
    fn toca(name: &str) -> (App, App, Server, PathBuf) {
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        let owner = ana.identity.as_ref().map(|it| it.key());
        let folder = std::env::temp_dir().join(format!("bando-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let setup = Setup { port: 0, approval: false, ..Setup::new("Toca", owner).unwrap() };
        let server = Server::start(&folder, &setup, &[Ipv4Addr::LOCALHOST.into()]).unwrap();
        let photo = image::RgbImage::from_pixel(64, 64, image::Rgb([200, 40, 90]));
        let mut file = std::io::Cursor::new(Vec::new());
        photo.write_to(&mut file, image::ImageFormat::Jpeg).unwrap();
        leo.portraits.set(None, Some(file.into_inner().into()), None);
        for app in [&mut ana, &mut leo] {
            press(app, HubMessage::Address(format!("127.0.0.1:{}", server.address.port())));
            press(app, HubMessage::Enter);
        }
        until([&mut ana, &mut leo], "ver o canal", |ana, leo| {
            [ana, leo].iter().all(|it| {
                let state = &it.hubs.lives[0].state;
                state.voices.len() == 1 && state.members.len() == 2
            })
        });
        (ana, leo, server, folder)
    }

    /// A conversa era de quem entrou primeiro. Banido, ela recomeça sem ele, e ninguém clica em nada.
    #[test]
    fn the_talk_goes_on_when_the_first_one_is_banned() {
        use crate::app::Stage;
        use crate::app::tests::call;
        let (mut ana, mut leo, server, folder) = toca("banido");
        let channel = ana.hubs.lives[0].state.voices[0].id;
        press(&mut leo, HubMessage::EnterVoice(channel));
        until([&mut ana, &mut leo], "Leo abrir", |_, leo| call(leo).snapshot.is_host);
        press(&mut ana, HubMessage::EnterVoice(channel));
        until([&mut ana, &mut leo], "conversar", |ana, _| {
            let people = &call(ana).snapshot.people;
            people.len() == 1 && people[0].identity.is_some()
        });
        press(&mut ana, HubMessage::Go(Some(HubPage::Manage(0))));
        press(&mut ana, HubMessage::Ban(leo.identity.as_ref().unwrap().key()));
        press(&mut ana, HubMessage::Go(None));
        until([&mut ana, &mut leo], "Ana ficar no canal, sem Leo", |ana, leo| {
            let Stage::Call(call) = &ana.stage else { return false };
            let state = &ana.hubs.lives[0].state;
            matches!(leo.stage, Stage::Home)
                && call.snapshot.is_host
                && call.snapshot.people.is_empty()
                && state.voices[0].people.len() == 1
        });
        drop((ana, leo, server));
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Um clique, e os dois conversam no mesmo canal, com a foto de cada um na lista.
    #[test]
    fn a_voice_channel_is_one_click_away() {
        use crate::app::Stage;
        use crate::app::tests::call;
        let hub = press;
        let (mut ana, mut leo, server, folder) = toca("canal");
        let key = leo.identity.as_ref().unwrap().key();
        until([&mut ana, &mut leo], "a foto", |ana, _| ana.portraits.of_member(key).is_some());

        let channel = ana.hubs.lives[0].state.voices[0].id;
        hub(&mut ana, HubMessage::EnterVoice(channel));
        assert!(ana.hubs.page.is_none() && ana.voice_place() == Some((0, channel)));
        until([&mut ana, &mut leo], "Leo ver Ana no canal", |ana, leo| {
            matches!(ana.stage, Stage::Call(_))
                && leo.hubs.lives[0].state.voices[0].people.len() == 1
        });
        until([&mut ana, &mut leo], "Ana abrir", |ana, _| call(ana).snapshot.key.is_some());
        hub(&mut leo, HubMessage::EnterVoice(channel));
        until([&mut ana, &mut leo], "conversar", |ana, leo| {
            [ana, leo].iter().all(|app| {
                let people = &call(app).snapshot.people;
                people.len() == 1 && people[0].connected && people[0].identity.is_some()
            })
        });
        // O servidor à vista durante a chamada, com mensagens. Voltar, ou clicar no canal, leva
        // de volta a ela.
        hub(&mut leo, HubMessage::Go(Some(HubPage::Talk(0))));
        say(&mut leo, "da chamada");
        until([&mut ana, &mut leo], "a mensagem", |_, leo| texts(leo) == ["da chamada"]);
        hub(&mut leo, HubMessage::EnterVoice(channel));
        assert!(leo.hubs.page.is_none() && matches!(leo.stage, Stage::Call(_)));
        // Não vira uma sala salva, e a senha não vai para a lista.
        assert!(ana.settings.rooms.is_empty() && leo.settings.rooms.is_empty());

        // A senha muda quando alguém deixa o servidor. Quem está na chamada nem percebe.
        let eve = Key::from_seed([9; 32]).unwrap();
        let address: Address = leo.settings.servers[0].address.parse().unwrap();
        let eve = Client::open(address, eve, "Eva".into(), None, None);
        until([&mut ana, &mut leo], "Eva", |ana, _| ana.hubs.lives[0].state.members.len() == 3);
        let old = call(&ana).snapshot.invite.clone().unwrap().secret;
        eve.ask(Ask::Leave { erase: false });
        until([&mut ana, &mut leo], "a senha nova", |ana, leo| {
            let new = &ana.hubs.lives[0].state.voices[0].secret;
            let is_new =
                |app: &App| call(app).snapshot.invite.as_ref().is_some_and(|it| it.secret == *new);
            *new != old && is_new(ana) && is_new(leo) && call(ana).snapshot.people[0].connected
        });

        // Banido, sai da chamada na hora, e a de quem fica continua.
        hub(&mut ana, HubMessage::Go(Some(HubPage::Manage(0))));
        hub(&mut ana, HubMessage::Ban(key));
        hub(&mut ana, HubMessage::Go(None));
        until([&mut ana, &mut leo], "Leo sair", |ana, leo| {
            matches!(leo.stage, Stage::Home) && call(ana).snapshot.people.is_empty()
        });
        assert!(leo.voice.is_none());
        let _ = ana.update(Message::Leave);
        assert_eq!(ana.hubs.page, Some(HubPage::Talk(0)));
        until([&mut ana, &mut leo], "o canal vazio", |ana, _| {
            ana.hubs.lives[0].state.voices[0].people.is_empty()
        });
        drop((ana, leo, eve, server));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_exported_folder_has_all_that_hosting_needs() {
        let folder = std::env::temp_dir().join(format!("bando-pasta-{}", std::process::id()));
        let setup = Setup::new("Toca: do/bando", None).unwrap();
        write_kit_files(&folder, &setup).unwrap();
        let kit = std::fs::read_dir(&folder).unwrap().next().unwrap().unwrap().path();
        assert_eq!(Setup::read(&kit.join("dados")).unwrap(), setup);
        let compose = std::fs::read_to_string(kit.join("compose.yml")).unwrap();
        assert!(compose.contains("./dados:/dados") && compose.contains("47800:47800"));
        for name in ["LEIA-ME.txt", "atualizar.sh", "atualizar.bat"] {
            assert!(kit.join(name).exists(), "{name}");
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
