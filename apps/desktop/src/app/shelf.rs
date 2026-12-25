//! O que vai junto com as mensagens de um servidor: imagens, vídeos, arquivos e prévias de links.
//!
//! A conversa é mostrada com as mesmas peças da chamada. Aqui, cada arquivo do servidor vira um
//! deles: o que falta baixar aparece como oferecido, e o que está vindo, como andamento.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use iced::Task;
use nekoyobu_audio::Cue;
use nekoyobu_hub::{Address, Ask, Attached, Key, LinkPreview, Said, download, fetch, upload_bytes};
use nekoyobu_network::{FileId, PeerId, Preview, PublicKey, Snapshot, Transfer, TransferState};

use super::alerts::Topic;
use super::circle::to_other;
use super::hubs::Live;
use super::{App, HubMessage, Message, in_background};
use crate::chat::{Author, FileCard, Line};
use crate::friends::{Other, Talk};
use crate::pictures::{self, Picture, is_picture};
use crate::preview::{self, LinkCard};

/// Dono dos arquivos de um servidor. Nenhuma pessoa tem este número.
pub const HUB: PeerId = PeerId(1);
/// Uma imagem maior que isto espera um clique, como qualquer arquivo.
const LARGEST: u64 = 10 * 1024 * 1024;
/// Imagens vindo ao mesmo tempo.
const TOGETHER: usize = 3;
/// O que se guarda no disco para não baixar de novo, até fechar o programa.
const STOCK: u64 = 1024 * 1024 * 1024;
/// E abertas, na memória. As de longe se abrem de novo ao chegar à vista.
const MEMORY: usize = 64 * 1024 * 1024;
/// Espera para tentar de novo a imagem de uma prévia.
const AGAIN: Duration = Duration::from_secs(60);

#[derive(Debug)]
struct Load {
    path: PathBuf,
    /// Para mostrar aqui, e não onde a pessoa escolheu.
    passing: bool,
    held: bool,
    done: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    /// Se deu certo, quando acabar.
    over: Arc<Mutex<Option<bool>>>,
}

#[derive(Default)]
pub struct Shelf {
    /// Só os arquivos, no formato que a conversa da chamada entende.
    pub snapshot: Snapshot,
    files: HashMap<FileId, Attached>,
    numbers: HashMap<String, u32>,
    /// Os que eu mandei daqui, pelo resumo.
    mine: HashMap<String, PathBuf>,
    loads: HashMap<FileId, Load>,
    /// Imagens à vista que ainda vão começar a vir.
    queue: VecDeque<FileId>,
    /// Da que está fora da vista há mais tempo à última.
    seen: VecDeque<FileId>,
    stock: VecDeque<(FileId, PathBuf, u64)>,
    /// De que estado são as linhas de agora.
    drawn: Option<(u64, Option<i64>, bool)>,
    cards: HashMap<i64, LinkCard>,
    asked: HashMap<i64, Instant>,
    arrived: Arc<Mutex<Vec<(i64, LinkCard)>>>,
}

fn partial(path: &Path) -> PathBuf {
    let mut partial = path.as_os_str().to_owned();
    partial.push(".parte");
    partial.into()
}

impl Shelf {
    pub fn is_busy(&self) -> bool {
        !self.queue.is_empty() || self.loads.values().any(|load| !load.held)
    }

    fn transfer(&mut self, id: FileId) -> Option<&mut Transfer> {
        self.snapshot.transfers.iter_mut().find(|it| it.id == id)
    }

    fn card(&mut self, file: &Attached, from: &str) -> FileCard {
        let next = u32::try_from(self.numbers.len()).unwrap_or(u32::MAX);
        let number = *self.numbers.entry(file.sha256.clone()).or_insert(next);
        let id = FileId { owner: Some(HUB), number };
        if self.files.insert(id, file.clone()).is_none() {
            let state = TransferState::Offered;
            let transfer = Transfer { id, peer: HUB, done: 0, state, partial: None, path: None };
            self.snapshot.transfers.push(transfer);
        }
        let is_shown = is_picture(&file.name) && file.size <= LARGEST;
        FileCard {
            id,
            name: file.name.clone(),
            size: file.size,
            from: from.to_owned(),
            picture: is_shown.then_some(Picture::Waiting),
            mine: self.mine.get(&file.sha256).cloned(),
            passing: self.loads.get(&id).is_some_and(|load| load.passing)
                || self.stock.iter().any(|(kept, ..)| *kept == id),
        }
    }

    /// Solta do disco as mais antigas, menos a que está tocando.
    fn fit_disk(&mut self, playing: Option<FileId>) {
        let mut used: u64 = self.stock.iter().map(|(_, _, size)| size).sum();
        while used > STOCK && self.stock.len() > 1 {
            let at = self.stock.iter().position(|(id, ..)| Some(*id) != playing);
            let Some((id, path, size)) = at.and_then(|at| self.stock.remove(at)) else { return };
            used -= size;
            let _ = std::fs::remove_file(path);
            if let Some(transfer) = self.transfer(id) {
                (transfer.state, transfer.path, transfer.done) = (TransferState::Offered, None, 0);
            }
        }
    }
}

impl Live {
    /// As mensagens à vista: as do canal, ou as que a busca achou.
    pub fn visible(&self) -> &[Said] {
        if let Some((_, found)) = &self.state.found {
            return found;
        }
        let pages = self.channel.and_then(|id| self.state.pages.get(&id));
        pages.map_or(&[], |pages| &pages.all)
    }

    /// Põe as mensagens à vista na conversa, se algo mudou.
    pub fn arrange(&mut self, me: Option<PublicKey>) {
        /// Cada mensagem tem a sua hora, para se saber qual foi copiada.
        static START: LazyLock<Instant> = LazyLock::new(Instant::now);
        let now = (self.state.version, self.channel, self.state.found.is_some());
        if self.shelf.drawn.replace(now) == Some(now) {
            return;
        }
        let old = std::mem::take(&mut self.talk.chat.lines).into_iter();
        let mut pictures: HashMap<_, _> =
            old.flat_map(|line| line.files).map(|file| (file.id, file.picture)).collect();
        let all = self.visible().to_vec();
        let shelf = &mut self.shelf;
        let lines = all.iter().map(|said| {
            let mut files: Vec<_> =
                said.post.files.iter().map(|file| shelf.card(file, &said.name)).collect();
            for file in &mut files {
                if let Some(picture) = pictures.get(&file.id) {
                    file.picture.clone_from(picture);
                }
            }
            let number = u32::try_from(said.id).unwrap_or(u32::MAX);
            Line {
                author: if Some(said.author) == me {
                    Author::Me(number)
                } else {
                    Author::Peer(HUB)
                },
                name: said.name.clone(),
                private: false,
                text: said.text().to_owned(),
                time: None,
                since: None,
                at: *START + Duration::from_micros(u64::from(number)),
                files,
                number,
                preview: shelf
                    .cards
                    .get(&said.id)
                    .filter(|card| said.text().contains(&card.link))
                    .cloned(),
                waits_for: None,
                seems_late: None,
            }
        });
        self.talk.chat.lines = lines.collect();
        pictures.clear();
        let chat = &self.talk.chat;
        self.shelf.seen.retain(|id| chat.file(*id).is_some());
        self.shelf.queue.retain(|id| chat.file(*id).is_some());
    }

    /// Esta imagem ficou à vista: traz, ou abre de novo.
    pub fn see(&mut self, id: FileId) {
        let Self { talk, shelf, .. } = self;
        shelf.seen.retain(|seen| *seen != id);
        shelf.seen.push_back(id);
        let Some(card) = talk.chat.file(id) else { return };
        if !matches!(card.picture, Some(Picture::Waiting)) {
            return;
        }
        let here = card.here(&shelf.snapshot).filter(|path| path.exists());
        if let Some(path) = here.map(Path::to_owned) {
            if talk.arrived.iter().all(|(arrived, _)| *arrived != id) {
                talk.arrived.push((id, path));
            }
        } else if !shelf.loads.contains_key(&id) && !shelf.queue.contains(&id) {
            shelf.queue.push_back(id);
        }
    }

    /// Fecha as imagens que estão longe da vista, se já pesam demais.
    fn fit_memory(&mut self, keep: FileId) {
        let Self { talk, shelf, .. } = self;
        let mut used = HashMap::new();
        for file in talk.chat.lines.iter().flat_map(|line| &line.files) {
            used.insert(file.id, file.picture.as_ref().map_or(0, Picture::weight));
        }
        let mut total: usize = used.values().sum();
        let order: Vec<_> = shelf.seen.iter().copied().filter(|id| *id != keep).collect();
        for id in order {
            if total <= MEMORY {
                return;
            }
            total -= used.get(&id).copied().unwrap_or(0);
            shelf.seen.retain(|seen| *seen != id);
            talk.chat.draw(id, Some(&Picture::Waiting));
        }
    }
}

impl App {
    pub(super) fn hub_index(&self, key: PublicKey) -> Option<usize> {
        self.hubs.lives.iter().position(|live| live.state.key == Some(key))
    }

    pub(super) fn hub_place(&self, key: PublicKey) -> Option<(usize, Address, Key)> {
        let index = self.hub_index(key)?;
        let address = self.place_of(index)?;
        Some((index, address, Key::from_seed(self.seed?)?))
    }

    /// Começa a trazer um arquivo, ou continua de onde parou.
    pub(super) fn load_from_hub(
        &mut self,
        key: PublicKey,
        id: FileId,
        path: PathBuf,
        passing: bool,
    ) {
        let Some((index, address, me)) = self.hub_place(key) else { return };
        let shelf = &mut self.hubs.lives[index].shelf;
        let Some(file) = shelf.files.get(&id).cloned() else { return };
        let load = Load {
            path: path.clone(),
            passing,
            held: false,
            done: Arc::default(),
            stop: Arc::default(),
            over: Arc::default(),
        };
        let (done, stop, over) = (load.done.clone(), load.stop.clone(), load.over.clone());
        shelf.queue.retain(|queued| *queued != id);
        if let Some(old) = shelf.loads.insert(id, load) {
            old.stop.store(true, Ordering::Relaxed);
        }
        if let Some(transfer) = shelf.transfer(id) {
            (transfer.state, transfer.path) = (TransferState::Running, None);
            transfer.partial = Some(partial(&path));
        }
        std::thread::spawn(move || {
            #[allow(
                clippy::cast_precision_loss,
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss
            )]
            let step = |part: f32| {
                done.store((f64::from(part) * file.size as f64) as u64, Ordering::Relaxed);
                !stop.load(Ordering::Relaxed)
            };
            let is_done = download((&address, &me, key), &file, &path, step).is_ok();
            *over.lock().unwrap_or_else(PoisonError::into_inner) = Some(is_done);
        });
    }

    /// Desiste de um arquivo que estava vindo.
    pub(super) fn drop_load(&mut self, key: PublicKey, id: FileId) {
        let Some(index) = self.hub_index(key) else { return };
        let shelf = &mut self.hubs.lives[index].shelf;
        let Some(load) = shelf.loads.get_mut(&id) else { return };
        load.held = false;
        load.stop.store(true, Ordering::Relaxed);
    }

    pub(super) fn hold_load(&mut self, key: PublicKey, id: FileId, on: bool) {
        let Some(index) = self.hub_index(key) else { return };
        let Some(load) = self.hubs.lives[index].shelf.loads.get_mut(&id) else { return };
        if on {
            load.held = true;
            load.stop.store(true, Ordering::Relaxed);
        } else if load.held {
            let (path, passing) = (load.path.clone(), load.passing);
            self.load_from_hub(key, id, path, passing);
        }
    }

    /// Uma imagem abriu. `fit_memory` olha para a conversa, que agora está em `talk`.
    pub(super) fn drawn_in_hub(&mut self, key: PublicKey, id: FileId) {
        if let Some(index) = self.hub_index(key) {
            std::mem::swap(&mut self.talk, &mut self.hubs.lives[index].talk);
            self.hubs.lives[index].fit_memory(id);
            std::mem::swap(&mut self.talk, &mut self.hubs.lives[index].talk);
        }
    }

    /// Lembra onde está o que mandei, para não baixar de volta.
    pub(super) fn keep_mine(&mut self, index: usize, sent: &[Attached], paths: Vec<PathBuf>) {
        if let Some(live) = self.hubs.lives.get_mut(index) {
            let all = sent.iter().map(|file| file.sha256.clone()).zip(paths);
            live.shelf.mine.extend(all);
        }
    }

    pub(super) fn follow_shelves(&mut self) -> Task<Message> {
        let mut tasks = Vec::new();
        for index in 0..self.hubs.lives.len() {
            let Some(key) = self.hubs.lives[index].state.key else { continue };
            self.follow_loads(index);
            let shelf = &mut self.hubs.lives[index].shelf;
            let running = shelf.loads.values().filter(|load| load.passing && !load.held).count();
            for _ in running..TOGETHER {
                let live = &mut self.hubs.lives[index];
                let Some(id) = live.shelf.queue.pop_front() else { break };
                let name = live.talk.chat.file(id).map(|card| card.name.clone());
                let place = name.and_then(|name| live.talk.album.place(id, &name));
                if let Some(place) = place {
                    self.load_from_hub(key, id, place, true);
                    self.hubs.lives[index].talk.chat.set_passing(id, true);
                }
            }
            self.follow_previews(index, key);
            if self.hubs.lives[index].talk.is_busy() {
                let other = Other::Hub(key);
                let task = self.with_other(other, |app| {
                    Task::batch([app.follow_files(), app.open_pictures()])
                });
                tasks.push(task.map(move |message| to_other(other, message)));
            }
        }
        Task::batch(tasks)
    }

    fn follow_loads(&mut self, index: usize) {
        let Live { shelf, talk, .. } = &mut self.hubs.lives[index];
        let (mut is_kept, mut is_lost) = (false, false);
        for transfer in &mut shelf.snapshot.transfers {
            let Some(load) = shelf.loads.get(&transfer.id) else { continue };
            let id = transfer.id;
            transfer.done = load.done.load(Ordering::Relaxed).max(transfer.done);
            let over = load.over.lock().unwrap_or_else(PoisonError::into_inner).take();
            match over {
                None => continue,
                Some(true) => {
                    let path = load.path.clone();
                    (transfer.state, transfer.partial) = (TransferState::Kept, None);
                    transfer.path = Some(path.clone());
                    if talk.chat.file(id).is_some_and(|card| card.picture.is_some()) {
                        talk.arrived.push((id, path.clone()));
                    }
                    if load.passing {
                        let size = shelf.files.get(&id).map_or(0, |file| file.size);
                        shelf.stock.push_back((id, path, size));
                    } else {
                        is_kept = true;
                    }
                }
                Some(false) if load.held => {
                    transfer.state = TransferState::Paused { by_me: true };
                    continue;
                }
                Some(false) => {
                    if load.stop.load(Ordering::Relaxed) {
                        let _ = std::fs::remove_file(partial(&load.path));
                    } else {
                        is_lost = true;
                    }
                    (transfer.state, transfer.done) = (TransferState::Offered, 0);
                    transfer.partial = None;
                    talk.chat.set_passing(id, false);
                    // Uma imagem que não veio vira um arquivo comum, para a pessoa tentar.
                    talk.chat.draw(id, None);
                    if talk.chat.wanted == Some(id) {
                        talk.chat.wanted = None;
                    }
                }
            }
            shelf.loads.remove(&id);
        }
        shelf.fit_disk(talk.showing.as_ref().map(|showing| showing.id));
        if is_kept {
            self.play(Cue::FileComplete);
        }
        if is_lost {
            self.news = Topic::Trouble.tell(self.t().hub.get_failed);
        }
    }

    /// Monta as prévias que vieram com as mensagens. A imagem de cada uma também vem do servidor.
    fn follow_previews(&mut self, index: usize, key: PublicKey) {
        let Some((_, address, me)) = self.hub_place(key) else { return };
        let Live { shelf, talk, state, channel, .. } = &mut self.hubs.lives[index];
        let list =
            std::mem::take(&mut *shelf.arrived.lock().unwrap_or_else(PoisonError::into_inner));
        for (id, card) in list {
            let number = u32::try_from(id).unwrap_or(u32::MAX);
            let mut lines = talk.chat.lines.iter_mut();
            // A mensagem pode ter mudado enquanto a imagem vinha.
            let is_it = |it: &&mut Line| it.number == number && it.text.contains(&card.link);
            if let Some(line) = lines.find(is_it) {
                line.preview = Some(card.clone());
            }
            shelf.cards.insert(id, card);
        }
        let pages = channel.and_then(|id| state.pages.get(&id)).map_or(&[][..], |it| &it.all);
        let found = state.found.as_ref().map_or(&[][..], |(_, found)| found);
        let mut missing = Vec::new();
        for said in pages.iter().chain(found) {
            let Some(preview) = &said.preview else { continue };
            let is_waiting = shelf.asked.get(&said.id).is_some_and(|at| at.elapsed() < AGAIN);
            match shelf.cards.get(&said.id) {
                Some(card) if card.link == preview.link => continue,
                // De outro link, que saiu dela.
                Some(_) => drop(shelf.cards.remove(&said.id)),
                None if is_waiting => continue,
                None => {}
            }
            shelf.asked.insert(said.id, Instant::now());
            missing.push((said.id, preview.clone(), said.text().to_owned()));
        }
        if missing.is_empty() {
            return;
        }
        let arrived = shelf.arrived.clone();
        std::thread::spawn(move || {
            for (id, LinkPreview { link, title, picture, .. }, text) in missing {
                let place = (&address, &me, key);
                let picture =
                    picture.and_then(|it| fetch(place, &it, LinkPreview::MOST_PICTURE).ok());
                let preview = Preview { link, title, picture: picture.map(Arc::from) };
                if let Some(card) = LinkCard::new(&preview, &text) {
                    arrived.lock().unwrap_or_else(PoisonError::into_inner).push((id, card));
                }
            }
        });
    }

    /// Abre a página do primeiro link do que acabei de escrever, e manda a prévia depois.
    pub(super) fn look_for_hub(&self, key: PublicKey, of: String, text: &str) -> Task<Message> {
        let wants = self.settings.interface.link_previews;
        let place = self.hub_place(key);
        let link = preview::first(text).filter(|_| wants);
        let (Some((_, address, me)), Some(link)) = (place, link) else { return Task::none() };
        in_background(move || {
            let Preview { link, title, picture } = preview::look(link)?;
            let picture =
                picture.and_then(|picture| upload_bytes((&address, &me, key), &picture).ok());
            let title = title.chars().take(LinkPreview::MOST_TITLE).collect();
            let preview = LinkPreview::write(&me, (key, &of), link, title, picture);
            Some(Box::new(Ask::Preview { of, preview }))
        })
        .and_then(move |ask| match ask {
            Some(ask) => Task::done(Message::Hub(HubMessage::Looked(key, ask))),
            None => Task::none(),
        })
    }

    /// Ampliada, a imagem é aberta de novo no tamanho dela.
    pub(super) fn open_whole(&self, key: PublicKey, id: FileId) -> Task<Message> {
        let shelf = self.hub_index(key).map(|index| &self.hubs.lives[index].shelf);
        let card = self.talk.chat.file(id);
        let is_reduced = card.is_some_and(|card| match card.picture.as_ref() {
            Some(Picture::Ready(_, (width, height))) => *width.max(height) == pictures::LIGHT,
            _ => false,
        });
        let path = card.zip(shelf).and_then(|(card, shelf)| card.here(&shelf.snapshot));
        let Some(path) = path.filter(|_| is_reduced).map(Path::to_owned) else {
            return Task::none();
        };
        in_background(move || pictures::load(&path)).and_then(move |picture| match picture {
            Some(picture) => {
                Task::done(Message::Chat(crate::chat::ChatMessage::Drawn(id, Some(picture))))
            }
            None => Task::none(),
        })
    }

    pub(super) fn hub_talk(&self, key: PublicKey) -> Option<&Talk> {
        self.hub_index(key).map(|index| &self.hubs.lives[index].talk)
    }
}
