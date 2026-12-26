//! Entrada na sala e conexão direta entre todas as pessoas dela.
//!
//! O anfitrião recebe quem chega e apresenta cada um aos demais. A voz vai direto entre os
//! computadores, sem passar por ele. Se ele sair ou cair, outra pessoa assume. Uma única
//! thread cuida de todas as conexões.

use std::sync::Arc;

mod band;
mod entrance;
mod feed;
mod flood;
mod friends;
mod holes;
mod identity;
mod luggage;
mod meeting;
mod node;
mod offset;
mod pace;
mod peer;
mod photo;
mod proof;
mod relay;
mod room;
mod seal;
mod snapshot;
mod sockets;
mod stamp;
mod trace;
mod traversal;
mod tunnel;
mod wire;

pub use feed::{Each, Feed};
pub use friends::{Book, Contact, Door, FriendEvent, Friends, read_code};
pub use identity::{Identity, code};
pub use luggage::{open_own, pack, seal_own, unpack};
pub use meeting::{Online, check as check_meeting, is_open};
pub use nekoyobu_domain::{Action, Role};
pub use nekoyobu_protocol::{
    Codec, GAME_ICON, Invite, Keeping, Lent, Linked, MAX_PHRASE, MAX_TEXT_LETTERS, Mood, Pair,
    PeerId, PublicKey, Refusal, Roster, Stream, Ticket, clean_name, clean_phrase, clean_text,
};
/// A capa de uma faixa, em bytes, como ela vai aos amigos.
pub const MOST_COVER: usize = nekoyobu_protocol::Tune::MOST_COVER;
pub use nekoyobu_transfer::{FileTrouble, clean_file_name, is_program, size_of};
pub use stamp::{STAMP_KEY, Stamp, hash, link, stamp};

pub use proof::{Content, Proof, Statement};
pub use relay::{RelayPass, relay_answers};
pub use room::{MediaSender, Room};
pub use snapshot::{
    About, Arrival, End, Event, FileId, Key, Listening, Path, Person, Phase, Playing, Reach,
    Snapshot, Standing, Transfer, TransferState, Why,
};

pub use trace::trace_to;
pub use traversal::{Nat, check_nat};
pub use tunnel::{Admission, Gate, Tunnel, Way};

/// JPEG quadrado e pequeno, ou nada.
pub type Photo = Option<Arc<[u8]>>;
/// Uma foto cabe em uma mensagem, sem atrasar o resto.
pub const MOST_PHOTO: usize = 24 * 1024;
/// A versão animada, com todos os quadros. Vai em partes, sem pressa.
pub const MOST_MOTION: usize = 256 * 1024;
/// Uma imagem do perfil, parada e, se for animada, com os quadros. Os mesmos limites da foto.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Look {
    pub still: Photo,
    pub motion: Photo,
}

/// O mesmo para a imagem de um link.
pub const MOST_PREVIEW: usize = 40 * 1024;

/// O que há em um link do chat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    pub link: String,
    pub title: String,
    pub picture: Photo,
}

/// Os pontos de encontro do projeto, com o principal na frente. O código deles está em
/// `meeting-point`.
pub const MEETING_POINTS: [&str; 2] =
    ["bandolargo-servidor.gmaier.com.br", "bandolargo-reserva.gmaier.com.br"];
/// Servidor público que só conta qual é o nosso endereço.
pub const STUN: &str = "stun.cloudflare.com:3478";
/// Responde o mesmo, de outro endereço. A diferença entre os dois diz como é a rede.
pub const STUN_TOO: &str = "turn.cloudflare.com:3478";

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Para onde vai o que chega de uma pessoa. `captured_at` está no relógio deste computador.
pub trait Sink: Send {
    /// Devolve quantos pacotes de voz faltaram antes deste.
    fn voice(&mut self, sequence: u64, packet: &[u8], captured_at: u64) -> u32;

    /// Som que acompanha a tela.
    fn sound(&mut self, _sequence: u64, _packet: &[u8], _captured_at: u64) {}

    /// Quadro da tela ou da câmera.
    fn picture(&mut self, _feed: Feed, _picture: Picture) {}
}

/// Quadro de uma tela ou câmera, ainda codificado.
#[derive(Debug, Clone)]
pub struct Picture {
    pub codec: Codec,
    pub data: Arc<[u8]>,
    /// Imagem completa, que não depende das anteriores.
    pub is_keyframe: bool,
    /// Nada se perdeu desde a anterior.
    pub contiguous: bool,
    pub captured_at: u64,
}

/// Cria a saída de cada pessoa que chega.
pub type Rosters = std::collections::HashMap<PublicKey, Roster>;
pub type Sinks = Box<dyn Fn(PeerId) -> Box<dyn Sink> + Send>;

/// Como esta pessoa se liga aos outros.
#[derive(Debug, Clone, Default)]
pub struct Network {
    /// Quem eu sou, para os outros me reconhecerem da próxima vez. Sem ela, entro sem provar nada.
    pub identity: Option<Arc<Identity>>,
    /// Quem não entra nas salas que eu abrir.
    pub blocked: Vec<PublicKey>,
    /// Quem já conheço: entra nas salas que eu abrir sem esperar, e pode receber [`Self::wary`].
    pub known: Vec<PublicKey>,
    /// Nas salas que eu abrir, quem não conheço espera a minha resposta.
    pub approval: bool,
    /// Volto a uma sala: só fico se quem a abriu for conhecido. Senão, [`End::Stranger`].
    pub wary: bool,
    /// A minha foto, já pequena. Veja [`MOST_PHOTO`].
    pub photo: Photo,
    /// A versão animada dela, se houver. Quem a monta e abre é o aplicativo.
    pub motion: Photo,
    /// A imagem larga que fica atrás da foto no perfil.
    pub banner: Look,
    /// O efeito em volta da foto.
    pub effect: Look,
    /// Quanto reduzi o meu áudio total, em porcentagem.
    pub reduced: u8,
    /// `servidor:porta` que contam qual é o nosso endereço público. Com dois se descobre se a
    /// rede troca de porta conforme o destino.
    pub stun: Vec<String>,
    /// Pontos de encontro, que apresentam quem chega: o principal e os de reserva. O anfitrião
    /// atende em todos, e quem entra usa o que responder.
    pub meeting: Vec<String>,
    /// Para testes: um roteador de mentira por onde tudo passa.
    pub gateway: Option<std::net::SocketAddr>,
    /// Conversa só entre dois amigos: ninguém mais entra, e acaba quando um deles sai.
    pub pair: bool,
    /// A porta do amigo para quem liguei, no lugar da sala.
    pub door: Option<Arc<Door>>,
    /// Em um canal de um servidor, só estas pessoas entram, e precisam provar quem são.
    pub only: Option<Vec<PublicKey>>,
    /// O repasse pelo servidor, para quando a ligação direta não se forma.
    pub relay: Option<RelayPass>,
    /// Tudo passa pelo repasse, e ninguém fica sabendo o endereço de ninguém. Sem repasse, a
    /// conexão não se forma.
    pub hidden: bool,
    /// Com quem me ligo direto mesmo escondido, se a pessoa também quiser: amigos e quem conferi.
    pub close: Vec<PublicKey>,
    /// O servidor por onde passa a sala que eu criar, e a senha dela. Vai no convite.
    pub lent: Option<Lent>,
    /// Como apareço para os amigos.
    pub presence: Standing,
    /// Este computador, se a conta tiver uma lista dos que podem usá-la.
    pub linked: Option<Arc<Linked>>,
    /// As listas que já conheço, de outras contas. Quem não estiver na dela não é ela.
    pub rosters: Rosters,
    /// A frase do meu perfil. Vazia, não há.
    pub phrase: String,
}

impl Network {
    /// Se a sala passa por um servidor, é só por ele que se fala nela.
    pub(crate) fn through(mut self, lent: Option<&Lent>) -> Self {
        if let (Some(lent), Ok(ticket)) = (lent, Ticket::random()) {
            let (server, pass) = (lent.server.clone(), Some(lent.pass));
            self.relay = Some(RelayPass { server, ticket, lent: pass, is_ample: true });
            (self.hidden, self.lent) = (true, Some(lent.clone()));
        }
        self
    }
}
