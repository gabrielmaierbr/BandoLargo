//! Os amigos em funcionamento: quem está online, e a conversa com cada um.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use nekoyobu_network::{
    FileId, Friends, Listening, Look, Mood, PeerId, Person, Playing, PublicKey, Room, Snapshot,
};

use crate::chat::{Author, Chat};
use crate::film::Showing;
use crate::journal::Journal;
use crate::past::Past;
use crate::pictures::{Album, Picture};
use crate::portraits::Portraits;

/// De quanto em quanto tempo olhar se alguém chegou ou escreveu, fora de uma chamada.
pub const SLOW: Duration = Duration::from_millis(500);
/// Com uma conversa aberta.
pub const QUICK: Duration = Duration::from_millis(100);
/// Dono dos arquivos de uma ligação que já acabou. Nenhuma pessoa tem este número.
pub const PAST: PeerId = PeerId(0);

/// Com quem é uma conversa que não é a da sala.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Other {
    Friend(PublicKey),
    /// No canal à vista deste servidor.
    Hub(PublicKey),
}

/// Uma conversa: o que foi escrito, e o que veio junto.
#[derive(Default)]
pub struct Talk {
    /// O vídeo que está tocando. Vem primeiro para soltar o arquivo antes de a pasta ser apagada.
    pub showing: Option<Showing>,
    pub chat: Chat,
    /// Imagens que chegaram.
    pub album: Album,
    /// Chegou, e falta abrir.
    pub arrived: Vec<(FileId, PathBuf)>,
    /// Para onde copiar o que ainda está chegando.
    pub saves: Vec<(FileId, PathBuf)>,
    pub journal: Journal,
    /// Arquivos de ligações anteriores.
    past: u32,
}

impl Talk {
    /// Uma conversa vazia, que anota no mesmo registro.
    pub fn new(journal: Journal) -> Self {
        Self { journal, ..Self::default() }
    }

    /// Alguma imagem animada está na conversa.
    pub fn is_moving(&self) -> bool {
        let sent = self.chat.lines.iter().flat_map(|line| &line.files).map(|file| &file.picture);
        let mut all = sent.chain(self.chat.files.iter().map(|file| &file.picture)).flatten();
        all.any(Picture::is_moving)
    }

    /// Um vídeo, que pede a tela a cada quadro.
    pub fn is_playing(&self) -> bool {
        self.showing.as_ref().is_some_and(|it| it.screen().is_some())
    }

    /// Há algo a acompanhar além do texto.
    pub fn is_busy(&self) -> bool {
        self.showing.is_some()
            || self.chat.recorder.is_some()
            || self.chat.wanted.is_some()
            || !(self.arrived.is_empty() && self.saves.is_empty())
    }

    /// A ligação acabou, e a próxima vai contar tudo do começo. O que já foi escrito continua à
    /// vista, e o que não chegou a `name` espera por ela.
    fn settle(&mut self, snapshot: &Snapshot, name: &str) {
        self.showing = None;
        self.arrived.clear();
        self.saves.clear();
        (self.chat.wanted, self.chat.enlarged) = (None, None);
        for line in &mut self.chat.lines {
            if let Author::Me(number) = line.author {
                let is_late = snapshot.undelivered.iter().any(|(late, _)| *late == number);
                if is_late && !line.text.is_empty() {
                    line.waits_for = Some(name.to_owned());
                }
                line.author = Author::Me(0);
            }
            for file in &mut line.files {
                if file.is_past() {
                    continue;
                }
                file.mine = file.here(snapshot).map(Into::into);
                self.past += 1;
                file.id = FileId { owner: Some(PAST), number: self.past };
                if matches!(file.picture, Some(Picture::Waiting)) {
                    file.picture = None;
                }
            }
        }
    }
}

/// O que se sabe de um amigo agora.
#[derive(Default)]
pub struct Live {
    pub talk: Talk,
    pub link: Option<(u64, Room)>,
    /// Só com ele, e só depois de provar quem é.
    pub snapshot: Snapshot,
    /// Quem ele é nesta ligação.
    pub peer: Option<PeerId>,
}

impl Live {
    /// Quem está invisível conta como fora.
    pub fn is_online(&self) -> bool {
        self.mood().is_some_and(Mood::is_visible)
    }

    /// Como aparece agora. `None` sem ligação.
    pub fn mood(&self) -> Option<Mood> {
        self.snapshot.people.iter().find(|person| person.connected).map(|person| person.mood)
    }

    pub fn playing(&self) -> Option<&Playing> {
        let person = self.snapshot.people.first()?;
        person.playing.as_ref().filter(|_| self.is_online())
    }

    /// O que ele ouve no Spotify.
    pub fn listening(&self) -> Option<&Listening> {
        let person = self.snapshot.people.first()?;
        person.listening.as_ref().filter(|_| self.is_online())
    }

    /// A frase do perfil dele. De quem está invisível, contaria que está aqui.
    pub fn phrase(&self) -> Option<&str> {
        let person = self.snapshot.people.first().filter(|_| self.is_online())?;
        Some(person.phrase.as_str()).filter(|phrase| !phrase.is_empty())
    }

    /// Troca a ligação, ou fica sem nenhuma.
    pub fn relink(&mut self, link: Option<(u64, Room)>, name: &str) {
        self.talk.settle(&self.snapshot, name);
        (self.link, self.snapshot, self.peer) = (link, Snapshot::default(), None);
    }
}

/// Por que não deu para adicionar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trouble {
    BadId,
    OwnId,
    Already,
    Full,
}

/// O que precisa de confirmação.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Doubt {
    Remove,
    Block,
    /// A conversa.
    Erase,
}

/// Uma pasta da lista ganhando nome.
#[derive(Debug, Clone, Default)]
pub struct Naming {
    pub name: String,
    /// O nome de antes. Sem ele, é uma pasta nova.
    pub old: Option<String>,
    /// Quem vai para ela, pelo ID.
    pub friend: Option<String>,
}

#[derive(Default)]
pub struct Circle {
    /// `None` com a lista desligada.
    pub desk: Option<Friends>,
    pub lives: HashMap<PublicKey, Live>,
    /// A conversa aberta.
    pub open: Option<PublicKey>,
    /// No meio da tela, e não no lugar da lista.
    pub is_large: bool,
    /// O que se conversou antes de o programa abrir.
    pub past: HashMap<PublicKey, Past>,
    /// As conversas apagadas desde então.
    pub erased: HashSet<PublicKey>,
    /// Alguém fora da lista com quem abri uma conversa. Só entra nela quando eu escrever.
    pub stranger: Option<(PublicKey, String)>,
    /// O ID que a pessoa está escrevendo.
    pub draft: String,
    pub trouble: Option<Trouble>,
    pub copied: Option<Instant>,
    /// Pedidos que já chegaram a quem eu pedi.
    pub delivered: HashSet<String>,
    /// Pedidos que chegaram agora e a pessoa ainda não viu, pelo ID.
    pub fresh: Vec<String>,
    /// O pedido aberto no meio da tela.
    pub considering: Option<String>,
    pub naming: Option<Naming>,
    /// Pelo ID.
    pub asking: Option<(String, Doubt)>,
    /// Amigos cujas mensagens não avisam agora.
    pub quiet: HashSet<PublicKey>,
    /// O nome com que me apresento.
    pub name: String,
}

impl Circle {
    pub fn talk(&self, key: PublicKey) -> Option<&Talk> {
        self.lives.get(&key).map(|live| &live.talk)
    }

    pub fn line(&self, key: PublicKey) -> Option<(Option<&Room>, &Snapshot)> {
        let live = self.lives.get(&key)?;
        Some((live.link.as_ref().map(|(_, room)| room), &live.snapshot))
    }

    /// De quanto em quanto tempo olhar. `None` quando não há o que esperar.
    pub fn pace(&self) -> Option<Duration> {
        self.desk.as_ref()?;
        let is_busy = self.lives.values().any(|live| live.talk.is_busy());
        Some(if self.open.is_some() || is_busy { QUICK } else { SLOW })
    }

    pub fn is_showing(&self) -> bool {
        self.lives.values().any(|live| live.talk.is_playing())
    }

    pub fn people(&self) -> impl Iterator<Item = &Person> {
        self.lives.values().flat_map(|live| &live.snapshot.people)
    }

    /// Mensagens por ler, de todos os que não silenciei.
    pub fn unread(&self) -> usize {
        let loud = self.lives.iter().filter(|(key, _)| !self.quiet.contains(key));
        loud.map(|(_, live)| live.talk.chat.unread).sum()
    }

    pub fn set_me(&mut self, name: &str, portraits: &Portraits) {
        name.clone_into(&mut self.name);
        let ((still, motion), banner) = (portraits.mine(), portraits.my_banner());
        let effect = portraits.my_effect();
        for (_, room) in self.lives.values().filter_map(|live| live.link.as_ref()) {
            room.set_photo(still.clone(), motion.clone());
            room.set_banner(banner.clone());
            room.set_effect(effect.clone());
        }
        if let Some(desk) = &self.desk {
            desk.set_me(name, Look { still, motion }, banner, effect);
        }
    }

    /// Fica offline. Cada thread termina quando a despedida chegar, em um instante.
    pub fn close(&mut self) -> Vec<JoinHandle<()>> {
        self.desk = None;
        let links = self.lives.drain().filter_map(|(_, live)| live.link);
        links.map(|(_, room)| std::thread::spawn(move || room.leave())).collect()
    }
}
