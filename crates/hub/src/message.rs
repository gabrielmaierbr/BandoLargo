//! O que se diz pela ligação. Campos novos entram com valor padrão, e uma versão antiga os ignora.

use nekoyobu_protocol::{Badge, Mood, PublicKey, Roster};
use serde::{Deserialize, Serialize};

use crate::more::{Invitation, Music, Rest};

use crate::doors::Circles;
use crate::extra::Category;
use crate::{Key, Poll, Reaction, Reply, Report, Sound, Tally};

/// Muda só quando os dois lados deixam de se entender.
pub const VERSION: u32 = 1;

/// Nome de servidor ou canal, sem o que não se vê.
pub fn clean_title(title: &str) -> String {
    let title: String =
        title.chars().filter(|letter| !letter.is_control()).take(40).collect::<String>();
    title.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A primeira coisa que o programa diz.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hello {
    pub version: u32,
    pub name: String,
    pub purpose: Purpose,
    /// Entende os canais de voz. Até a 0.12.1, uma mensagem desconhecida derrubava a ligação.
    #[serde(default)]
    pub voice: bool,
    /// Entende ser levado a outro canal de voz. Desde a 0.15.2.
    #[serde(default)]
    pub moves: bool,
    /// O que mais o programa entende. Zero até a 0.15.4, e [`Hello::LEVEL`] agora.
    #[serde(default)]
    pub level: u32,
    /// Reconhece este computador, para a segunda verificação não ser pedida de novo nele.
    #[serde(default)]
    pub device: String,
    /// Como apareço desde o começo. Desde a 0.16.1.
    #[serde(default)]
    pub mood: Mood,
    /// A frase do meu perfil. Desde a 0.17.1.
    #[serde(default)]
    pub phrase: String,
    /// Que este computador é um dos que podem usar a conta. Desde a 0.17.1.
    #[serde(default)]
    pub badge: Option<Badge>,
    /// De quando é o meu perfil neste computador. Ver [`Likeness::at`]. Desde a 0.19.0.
    #[serde(default)]
    pub look: u64,
    /// Sorteada cada vez que alguém entra em um perfil. A conta fica ativa em um computador por vez.
    /// Desde a 0.19.0.
    #[serde(default)]
    pub session: String,
}

/// Como uma conta aparece, para os outros computadores dela. Só eles abrem: o servidor não sabe o
/// que há dentro.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Likeness {
    /// Só cresce. O servidor recusa uma mais antiga que a que tem.
    pub at: u64,
    pub sealed: String,
}

impl Likeness {
    pub const MOST: usize = 8 * 1024;
}

impl Hello {
    /// 7: o som ao vivo de um bot. Desde a 0.22.0.
    /// 6: em um servidor na casa de alguém, as pessoas se ligam direto. Desde a 0.21.0.
    /// 5: convites, apelidos, bots, música, canal de ausentes e quem está digitando. Desde a 0.20.0.
    /// 4: o perfil igual em todos os computadores da conta. Desde a 0.19.0.
    /// 3: respostas, fixadas, enquetes, sons e denúncias. Desde a 0.18.0.
    /// 2: a lista de computadores de uma conta. Desde a 0.17.1.
    /// 1: regras, registro, modo lento e segunda verificação. Desde a 0.16.0.
    pub const LEVEL: u32 = 7;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Purpose {
    /// Conversar. O código é o que o servidor mostra a quem o ligou, e faz desta pessoa a dona.
    Talk { code: Option<String> },
    /// Mandar um arquivo, em pedaços, depois do `Ready`.
    Upload { sha256: String, size: u64 },
    /// Receber um, a partir deste ponto.
    Download { sha256: String, from: u64 },
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    #[default]
    Member,
    /// Aceita gente, cria canais e apaga mensagens dos outros.
    Admin,
    /// Quem criou, ou recebeu a posse. Há um só, e só ele escolhe os administradores.
    Owner,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub key: PublicKey,
    pub name: String,
    pub role: Role,
    #[serde(default)]
    pub online: bool,
    /// Quem está invisível vem como fora do ar, e ninguém fica sabendo da diferença.
    #[serde(default)]
    pub mood: Mood,
    /// A frase do perfil, de quem está à vista.
    #[serde(default)]
    pub phrase: String,
    #[serde(default)]
    pub face: Option<Face>,
    /// A imagem larga do perfil.
    #[serde(default)]
    pub banner: Option<Face>,
    /// O efeito em volta da foto. Desde a 0.23.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<Face>,
    /// Os cargos que tem.
    #[serde(default)]
    pub grades: Vec<i64>,
    /// Canais de voz em que ninguém a ouve. [`Member::EVERYWHERE`] são todos.
    #[serde(default)]
    pub hushed: Vec<i64>,
    /// Usa a segunda verificação. Só para quem cuida das pessoas.
    #[serde(default)]
    pub guarded: bool,
    /// É um bot: criado aqui, ou marcado como um até a 0.19.0.
    #[serde(default)]
    pub bot: bool,
    /// Criado aqui, com a chave dele. Desde a 0.20.0, como os de baixo.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub made: bool,
    /// O nome que a pessoa usa em todo lugar, se aqui ela tem um apelido.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub real: Option<String>,
    /// A cor que ela escolheu para o nome, na lista de cores do programa.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u8>,
}

impl Member {
    pub const EVERYWHERE: i64 = 0;

    /// Se a administração a calou neste canal de voz.
    pub fn is_hushed(&self, voice: i64) -> bool {
        self.hushed.iter().any(|it| *it == voice || *it == Self::EVERYWHERE)
    }
}

/// O que um cargo deixa fazer. A administração pode tudo isto sem ter nenhum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Power {
    /// Apagar mensagens dos outros.
    Messages,
    /// Aceitar, recusar e bloquear quem não manda.
    People,
    /// Criar, mudar e apagar canais.
    Channels,
}

impl Power {
    pub const ALL: [Self; 3] = [Self::Messages, Self::People, Self::Channels];
}

/// Um cargo, criado pela administração.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grade {
    pub id: i64,
    pub name: String,
    /// Lugar na lista de cores do programa.
    pub color: u8,
    #[serde(default)]
    pub powers: Vec<Power>,
    /// Quem o tem aparece à parte na lista de membros. `None` em um pedido deixa como está. Desde a
    /// 0.18.0.
    #[serde(default)]
    pub apart: Option<bool>,
}

impl Grade {
    pub const COLORS: u8 = 8;
}

/// Quem vê um canal. A administração vê todos.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    #[default]
    Everyone,
    /// Quem tem um destes cargos. Vazio, só a administração.
    Only(Vec<i64>),
}

impl Access {
    pub fn lets(&self, role: Role, grades: &[i64]) -> bool {
        match self {
            _ if role >= Role::Admin => true,
            Self::Everyone => true,
            Self::Only(some) => some.iter().any(|grade| grades.contains(grade)),
        }
    }
}

/// A foto de perfil, pelo resumo de cada arquivo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Face {
    pub still: String,
    /// Os quadros, se ela for animada.
    #[serde(default)]
    pub motion: Option<String>,
}

impl Face {
    /// O que cada parte pode ocupar, em bytes.
    pub const MOST_STILL: u64 = 24 * 1024;
    pub const MOST_MOTION: u64 = 256 * 1024;
}

/// Onde fica uma imagem larga do servidor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sign {
    /// No alto da lista de canais.
    Server,
    /// Atrás do nome deste canal de texto.
    Text(i64),
    /// Atrás do nome deste canal de voz.
    Voice(i64),
}

/// O que alguém está fazendo em um canal de voz, para quem ainda não entrou.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Doing {
    pub screen: bool,
    pub camera: bool,
    pub muted: bool,
    /// Também não ouve ninguém. Desde a 0.15.3.
    pub deaf: bool,
    /// Quanto tirou do próprio áudio, em porcentagem. Desde a 0.21.0.
    pub reduced: u8,
}

/// Um canal de voz. As senhas abrem a chamada, que vai direto entre os programas.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceChannel {
    pub id: i64,
    pub name: String,
    /// Muda quando alguém deixa de ser membro.
    pub secret: String,
    pub pass: String,
    pub people: Vec<PublicKey>,
    #[serde(default)]
    pub access: Option<Access>,
    /// Só estas pessoas o veem, seja qual for o cargo. Desde a 0.19.0, como o de baixo.
    #[serde(default)]
    pub circle: Option<Vec<PublicKey>>,
    /// `None`: não tem PIN. Verdadeiro: falta eu digitá-lo, e nada do que há dentro vem.
    #[serde(default)]
    pub locked: Option<bool>,
    /// Todos os que podem entrar, para a chamada recusar os outros. Vazio em um servidor de antes
    /// dos cargos: qualquer membro.
    #[serde(default)]
    pub allowed: Vec<PublicKey>,
    /// Só quem está fazendo algo.
    #[serde(default)]
    pub doing: Vec<(PublicKey, Doing)>,
    /// A conversa escrita deste canal. Vem aqui, e não com os canais de texto, para um programa de
    /// antes da 0.15.2 não a mostrar como um deles.
    #[serde(default)]
    pub talk: Option<Channel>,
}

impl VoiceChannel {
    pub fn doing(&self, who: PublicKey) -> Doing {
        let found = self.doing.iter().find(|(key, _)| *key == who);
        found.map(|(_, doing)| *doing).unwrap_or_default()
    }
}

impl std::fmt::Debug for VoiceChannel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self { id, name, people, .. } = self;
        f.debug_tuple("VoiceChannel").field(id).field(name).field(people).finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Channel {
    pub id: i64,
    pub name: String,
    /// Apaga sozinho depois destes dias. `None` guarda para sempre.
    #[serde(default)]
    pub keep_days: Option<u32>,
    /// A mensagem mais nova, para saber se há algo por ler.
    #[serde(default)]
    pub last: i64,
    /// `None` em um pedido deixa como está: um programa de antes dos cargos não sabe disto.
    #[serde(default)]
    pub access: Option<Access>,
    /// Modo lento: quantos segundos cada um espera entre duas mensagens. Zero desliga, e `None` em
    /// um pedido deixa como está. Desde a 0.16.0.
    #[serde(default)]
    pub slow: Option<u32>,
    /// Quem escreve e quem lê. `None` em um pedido deixa como está. Desde a 0.18.0.
    #[serde(default)]
    pub mode: Option<Mode>,
    /// Só estas pessoas o veem, seja qual for o cargo. Desde a 0.19.0, como o de baixo.
    #[serde(default)]
    pub circle: Option<Vec<PublicKey>>,
    /// `None`: não tem PIN. Verdadeiro: falta eu digitá-lo, e nada do que há dentro vem.
    #[serde(default)]
    pub locked: Option<bool>,
}

/// Que tipo de conversa há em um canal de texto.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    /// Todos escrevem, e todos leem.
    #[default]
    Open,
    /// O que alguém escreve só ele e quem cuida das mensagens leem.
    Tickets,
    /// Só quem cuida das mensagens escreve.
    Notices,
    /// De um servidor mais novo que este programa.
    #[serde(other)]
    Other,
}

impl Channel {
    /// Seis horas.
    pub const SLOWEST: u32 = 6 * 3600;
}

/// Um arquivo em uma mensagem.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attached {
    pub sha256: String,
    pub name: String,
    pub size: u64,
}

/// O que se escreve, assinado por quem escreveu: nem quem hospeda consegue trocar uma palavra.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Post {
    pub channel: i64,
    /// Milésimos desde 1970, no relógio de quem escreveu.
    pub at: u64,
    pub text: String,
    #[serde(default)]
    pub files: Vec<Attached>,
    pub signature: String,
    /// Cada um com a própria assinatura. Desde a 0.18.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<Reply>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poll: Option<Poll>,
    /// Em um canal de atendimento, a quem quem cuida dele responde. Fora da assinatura: só o
    /// servidor usa, para saber quem lê.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<PublicKey>,
}

impl Post {
    pub const MOST_FILES: usize = 10;

    fn signed(&self, server: PublicKey) -> Vec<u8> {
        let Self { channel, at, text, files, .. } = self;
        let content = serde_json::json!([server, channel, at, text, files]);
        format!("BandoLargo servidor 1\0{content}").into_bytes()
    }

    pub fn write(
        me: &Key,
        server: PublicKey,
        (channel, at): (i64, u64),
        text: String,
        files: Vec<Attached>,
    ) -> Self {
        let signature = String::new();
        let post = Self { channel, at, text, files, signature, reply: None, poll: None, to: None };
        let signature = me.sign(&post.signed(server));
        Self { signature, ..post }
    }

    /// Em resposta à mensagem `to`, com a assinatura `of`.
    #[must_use]
    pub fn replying(self, me: &Key, server: PublicKey, to: i64, of: String) -> Self {
        let reply = Some(Reply::write(me, (server, &self.signature), to, of));
        Self { reply, ..self }
    }

    #[must_use]
    pub fn asking(self, me: &Key, server: PublicKey, poll: Poll) -> Self {
        let poll = Some(poll.sign(me, (server, &self.signature)));
        Self { poll, ..self }
    }

    /// O que vai junto também é de quem a escreveu.
    pub fn is_whole(&self, author: PublicKey, server: PublicKey) -> bool {
        let mine = self.signature.as_str();
        self.reply.as_ref().is_none_or(|it| it.is_from(author, server, mine))
            && self.poll.as_ref().is_none_or(|it| it.is_from(author, server, mine))
    }

    pub fn is_from(&self, author: PublicKey, server: PublicKey) -> bool {
        Key::is_signed(author, &self.signed(server), &self.signature)
    }
}

/// O que há no primeiro link de uma mensagem. Quem escreveu abre a página e manda isto pronto: quem
/// lê não se conecta ao site.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkPreview {
    pub link: String,
    pub title: String,
    /// O resumo da imagem, já mandada como arquivo.
    #[serde(default)]
    pub picture: Option<String>,
    pub signature: String,
}

impl LinkPreview {
    pub const MOST_TITLE: usize = 300;
    /// Da imagem, em bytes.
    pub const MOST_PICTURE: u64 = 40 * 1024;

    fn signed(&self, server: PublicKey, of: &str) -> Vec<u8> {
        let Self { link, title, picture, .. } = self;
        let content = serde_json::json!([server, of, link, title, picture]);
        format!("BandoLargo previa 1\0{content}").into_bytes()
    }

    /// `of` é a assinatura da mensagem.
    pub fn write(
        me: &Key,
        (server, of): (PublicKey, &str),
        link: String,
        title: String,
        picture: Option<String>,
    ) -> Self {
        let preview = Self { link, title, picture, signature: String::new() };
        let signature = me.sign(&preview.signed(server, of));
        Self { signature, ..preview }
    }

    pub fn is_from(&self, author: PublicKey, server: PublicKey, of: &str) -> bool {
        Key::is_signed(author, &self.signed(server, of), &self.signature)
    }
}

/// Um texto novo para uma mensagem já escrita. O primeiro continua nela, com a assinatura dele: um
/// programa de antes da 0.15.3 mostra esse.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Edit {
    pub at: u64,
    pub text: String,
    pub signature: String,
}

impl Edit {
    /// De cada mensagem.
    pub const MOST: usize = 100;

    fn signed(&self, server: PublicKey, of: &str) -> Vec<u8> {
        let content = serde_json::json!([server, of, self.at, self.text]);
        format!("BandoLargo edicao 1\0{content}").into_bytes()
    }

    /// `of` é a assinatura da mensagem.
    pub fn write(me: &Key, (server, of): (PublicKey, &str), at: u64, text: String) -> Self {
        let edit = Self { at, text, signature: String::new() };
        let signature = me.sign(&edit.signed(server, of));
        Self { signature, ..edit }
    }

    pub fn is_from(&self, author: PublicKey, server: PublicKey, of: &str) -> bool {
        Key::is_signed(author, &self.signed(server, of), &self.signature)
    }
}

/// Uma mensagem guardada.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Said {
    pub id: i64,
    pub author: PublicKey,
    /// O nome que tinha ao escrever.
    pub name: String,
    pub post: Post,
    #[serde(default)]
    pub preview: Option<LinkPreview>,
    /// O texto de agora, se quem escreveu mudou o primeiro.
    #[serde(default)]
    pub edit: Option<Edit>,
    /// A que ela responde, se ainda existir. Nunca com outra dentro.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quoted: Option<Box<Self>>,
    #[serde(default)]
    pub pinned: bool,
    /// Os votos, se ela tiver uma enquete.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tally: Option<Tally>,
    /// Só esta pessoa e quem cuida das mensagens a veem.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whose: Option<PublicKey>,
    /// Quem reagiu, e com o quê, na ordem em que cada emoji apareceu.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reactions: Vec<Reaction>,
}

impl Said {
    /// O que ela diz agora.
    pub fn text(&self) -> &str {
        self.edit.as_ref().map_or(&self.post.text, |edit| &edit.text)
    }

    /// Põe o texto novo, se for mesmo de quem a escreveu. A prévia é de um link que esteja nele.
    pub fn change(&mut self, edit: &Edit, server: PublicKey) {
        if edit.is_from(self.author, server, &self.post.signature) {
            self.preview = self.preview.take().filter(|it| edit.text.contains(&it.link));
            self.edit = Some(edit.clone());
        }
    }

    /// Tudo nela é mesmo de quem diz ser. Uma prévia trocada só some.
    #[must_use]
    pub fn proven(mut self, server: PublicKey) -> Option<Self> {
        let (author, of) = (self.author, self.post.signature.as_str());
        let is_theirs = |it: &LinkPreview| it.is_from(author, server, of);
        let preview = self.preview.take().filter(is_theirs);
        let edit = self.edit.take().filter(|it| it.is_from(author, server, of));
        if !self.post.is_from(author, server) {
            return None;
        }
        let mine = self.post.signature.clone();
        self.post.reply = self.post.reply.filter(|it| it.is_from(author, server, &mine));
        self.post.poll = self.post.poll.filter(|it| it.is_from(author, server, &mine));
        let reply = self.post.reply.as_ref();
        let is_it = |it: &Self| reply.is_some_and(|reply| reply.of == it.post.signature);
        let quoted = self.quoted.take().filter(|it| is_it(it));
        let quoted = quoted.and_then(|it| Self { quoted: None, ..*it }.proven(server));
        let tally = self.tally.take().filter(|_| self.post.poll.is_some());
        Some(Self { preview, edit, quoted: quoted.map(Box::new), tally, ..self })
    }
}

/// O que vale no servidor, para esta pessoa.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    /// O servidor consegue levar a voz.
    pub relay: bool,
    /// Tudo passa por ele, e ninguém vê o IP de ninguém, a não ser quem já é próximo. Só em uma
    /// máquina feita para servir: na casa de alguém, gastaria a internet de quem hospeda.
    pub hidden: bool,
    /// Quem tem algum poder só o usa com a segunda verificação.
    pub strict: bool,
    /// Eu uso a segunda verificação.
    pub guarded: bool,
}

/// Alguém, com o nome que tinha na hora.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    pub key: PublicKey,
    pub name: String,
}

/// Algo que ficou no registro da administração. Do que foi apagado, nunca o conteúdo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "kebab-case")]
pub enum Deed {
    Joined,
    Left,
    Admitted {
        who: Named,
    },
    TurnedAway {
        who: Named,
    },
    Banned {
        who: Named,
    },
    Unbanned {
        who: Named,
    },
    Role {
        who: Named,
        role: Role,
    },
    Granted {
        who: Named,
        grades: Vec<String>,
    },
    /// Em um canal de voz, ou em todos.
    Hushed {
        who: Named,
        place: Option<String>,
        on: bool,
    },
    Carried {
        who: Named,
        place: String,
    },
    /// Tirado de um canal de voz.
    Expelled {
        who: Named,
        place: String,
    },
    /// A mensagem de outra pessoa.
    Deleted {
        who: Named,
        place: String,
    },
    ChannelNew {
        place: String,
    },
    ChannelRenamed {
        from: String,
        to: String,
    },
    ChannelAccess {
        place: String,
    },
    ChannelKept {
        place: String,
        days: Option<u32>,
    },
    Slowed {
        place: String,
        seconds: u32,
    },
    ChannelGone {
        place: String,
    },
    Sorted,
    GradeNew {
        grade: String,
    },
    GradeChanged {
        grade: String,
    },
    GradeGone {
        grade: String,
    },
    ServerRenamed {
        to: String,
    },
    /// A imagem do servidor, ou um banner.
    Pictured {
        place: Option<String>,
    },
    Approval {
        on: bool,
    },
    Strict {
        on: bool,
    },
    Guarded {
        on: bool,
    },
    Unguarded {
        who: Named,
    },
    /// Entrou de um computador novo, com o código.
    NewDevice,
    /// Fixou ou soltou uma mensagem.
    Pinned {
        place: String,
        on: bool,
    },
    SoundNew {
        name: String,
    },
    SoundGone {
        name: String,
    },
    CategoryNew {
        name: String,
    },
    CategoryGone {
        name: String,
    },
    /// Pôs ou tirou a marca de bot.
    Bot {
        who: Named,
        on: bool,
    },
    /// Pôs ou tirou o PIN.
    Locked {
        place: String,
        on: bool,
    },
    /// Pediu que só estas pessoas vejam o canal.
    CircleAsked {
        place: String,
        people: Vec<String>,
    },
    CircleAnswered {
        place: String,
        yes: bool,
    },
    /// Todos concordaram, ou ele voltou a ser de todos.
    Circled {
        place: String,
        on: bool,
    },
    /// Encerrou uma denúncia sobre esta pessoa.
    ReportClosed {
        who: Named,
    },
    /// Criou um convite.
    Invited,
    InviteGone,
    /// Entrou por um convite desta pessoa.
    CameBy {
        who: Named,
    },
    /// O apelido desta pessoa aqui. `None`: voltou ao nome dela.
    Nicknamed {
        who: Named,
        to: Option<String>,
    },
    BotNew {
        who: Named,
    },
    BotGone {
        who: Named,
    },
    /// Para onde vai quem fica parado na voz. `None`: para lugar nenhum.
    Rested {
        place: Option<String>,
    },
    /// De um servidor mais novo que este programa.
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub id: i64,
    /// Milésimos desde 1970.
    pub at: u64,
    pub by: Named,
    pub deed: Deed,
}

impl Record {
    /// Por quantos dias fica.
    pub const DAYS: u64 = 180;
}

/// Acima de 999, ninguém quer saber o número.
pub const MOST_COUNTED: u32 = 1000;

/// O que o programa pede.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Ask {
    /// `ticket` volta na resposta, para o programa saber qual chegou.
    Say {
        ticket: u64,
        post: Post,
    },
    /// As anteriores a esta, ou as últimas.
    History {
        channel: i64,
        before: Option<i64>,
    },
    /// Quantas de outras pessoas há neste canal depois de `after` e antes de `before`, para o que falta
    /// ler não depender de tudo chegar aqui. Desde a 0.23.0.
    Count {
        channel: i64,
        after: i64,
        before: i64,
    },
    Search {
        text: String,
    },
    Delete {
        id: i64,
    },
    /// Troca o texto de uma mensagem minha. Desde a 0.15.3, como o de baixo.
    Edit {
        id: i64,
        edit: Edit,
    },
    /// Os textos que ela já teve.
    Edits {
        id: i64,
    },
    Admit {
        key: PublicKey,
        yes: bool,
    },
    /// Dar `Owner` passa a posse, a partir da 0.12.1.
    SetRole {
        key: PublicKey,
        role: Role,
    },
    /// Tira do servidor e não deixa voltar, ou deixa de novo.
    Ban {
        key: PublicKey,
        on: bool,
    },
    NewChannel {
        name: String,
    },
    ChangeChannel(Channel),
    /// Com tudo o que há nele.
    DropChannel {
        id: i64,
    },
    /// Põe um canal antes deste outro, ou no fim. Desde a 0.14.2, como os dois abaixo.
    MoveChannel {
        id: i64,
        before: Option<i64>,
    },
    MoveVoice {
        id: i64,
        before: Option<i64>,
    },
    /// Leva quem está em um canal de voz a outro. Desde a 0.15.2.
    Carry {
        key: PublicKey,
        channel: i64,
        /// A tela e a câmera dela continuam no ar. Desde a 0.15.4.
        #[serde(default)]
        keep: bool,
    },
    /// Como quero aparecer aos membros. Desde a 0.16.1.
    Mood(Mood),
    /// A frase do meu perfil. Desde a 0.17.1.
    Phrase(String),
    /// A lista dos computadores da minha conta mudou. Desde a 0.17.1.
    Badge(Badge),
    /// Fixa uma mensagem no canal, ou a solta. Desde a 0.18.0, como os de baixo até `Expel`.
    Pin {
        id: i64,
        on: bool,
    },
    /// As fixadas deste canal.
    Pins {
        channel: i64,
    },
    /// O que marco nesta enquete. Vazio, tira o meu voto.
    Vote {
        id: i64,
        options: Vec<u8>,
    },
    /// Quem fez a enquete, ou quem cuida das mensagens, encerra a votação.
    ClosePoll {
        id: i64,
    },
    /// Reage a uma mensagem, ou tira a reação.
    React {
        id: i64,
        emoji: String,
        on: bool,
    },
    /// Os grupos de canais. Desde a 0.18.0, como o que vem depois.
    NewCategory {
        name: String,
    },
    RenameCategory {
        id: i64,
        name: String,
    },
    /// Os canais dela ficam, fora de qualquer uma.
    DropCategory {
        id: i64,
    },
    MoveCategory {
        id: i64,
        before: Option<i64>,
    },
    /// Põe um canal em uma categoria, ou fora de todas.
    Place {
        room: Sign,
        category: Option<i64>,
    },
    /// Um som do grupo, já mandado como arquivo. Só o dono pode, como o de baixo.
    AddSound {
        name: String,
        sha256: String,
    },
    DropSound {
        id: i64,
    },
    /// Toca para todos no canal de voz em que estou.
    PlaySound {
        id: i64,
    },
    /// Avisa quem cuida do servidor sobre esta mensagem.
    Report {
        id: i64,
        reason: String,
    },
    /// As denúncias em aberto, a quem cuida das mensagens.
    Reports,
    CloseReport {
        id: i64,
    },
    /// Tira alguém do canal de voz em que está. Ela pode voltar. Desde a 0.16.0.
    Expel(PublicKey),
    /// Ninguém ouve mais esta pessoa neste canal de voz, ou em todos. Desde a 0.15.2.
    Hush {
        key: PublicKey,
        voice: Option<i64>,
        on: bool,
    },
    /// Se alguém da administração precisa aceitar quem chega. Sem isso, quem espera entra.
    Approval(bool),
    /// Uma sala minha, fora do servidor, passa por ele: a senha dela, em hexadecimal. Só o dono pode.
    /// Desde a 0.16.0.
    Lend(String),
    /// Desde a 0.16.0, como os de baixo. Exige a segunda verificação de quem tem algum poder.
    Strict(bool),
    /// Liga a minha segunda verificação: o segredo, e um código que prova que o autenticador o tem.
    Guard {
        secret: String,
        code: String,
    },
    /// Desliga a minha, com um código, ou a de alguém que perdeu o celular.
    Unguard {
        key: PublicKey,
        code: String,
    },
    /// Estou em um computador novo. Um código, ou uma das senhas de reserva.
    Code(String),
    /// O registro da administração: os anteriores a este, ou os últimos.
    Log {
        before: Option<i64>,
    },
    RenameServer {
        name: String,
    },
    /// A imagem do servidor. Os arquivos dela já foram mandados.
    Image(Option<Face>),
    /// Põe ou tira uma imagem larga. Desde a 0.15.4.
    Sign {
        of: Sign,
        picture: Option<Face>,
    },
    NewVoice {
        name: String,
    },
    DropVoice {
        id: i64,
    },
    ChangeVoice {
        id: i64,
        name: String,
        access: Access,
    },
    NewGrade {
        name: String,
    },
    ChangeGrade(Grade),
    DropGrade {
        id: i64,
    },
    /// Os cargos desta pessoa passam a ser estes.
    Grant {
        key: PublicKey,
        grades: Vec<i64>,
    },
    /// Estou neste canal de voz, ou em nenhum. O bilhete vale para o repasse.
    Voice {
        channel: Option<i64>,
        ticket: String,
        #[serde(default)]
        doing: Doing,
    },
    /// O que há no link da mensagem com esta assinatura, que eu escrevi.
    Preview {
        of: String,
        preview: LinkPreview,
    },
    /// Os arquivos dela já foram mandados.
    Face(Option<Face>),
    /// O mesmo com a imagem larga do perfil. Só para servidores desde a 0.13.6.
    Banner(Option<Face>),
    /// O efeito em volta da foto. Desde a 0.23.0.
    Effect(Option<Face>),
    /// Sai do servidor. As mensagens ficam, ou vão junto.
    Leave {
        erase: bool,
    },
    /// O meu perfil, para os meus outros computadores. Só para servidores de nível 4, como o de baixo.
    Keep(Likeness),
    /// O meu nome mudou.
    Name(String),
    /// Põe um PIN em um canal, troca ou tira. Só para servidores de nível 4, como os de baixo.
    Lock {
        of: Sign,
        pin: Option<String>,
    },
    Unlock {
        of: Sign,
        pin: String,
    },
    /// Pede que só estas pessoas vejam o canal. Vazio, desiste do pedido, ou abre o canal de novo.
    Circle {
        of: Sign,
        people: Vec<PublicKey>,
    },
    /// Diz que esta pessoa é um bot, ou que não é.
    Bot {
        key: PublicKey,
        on: bool,
    },
    /// Se concordo com este pedido. Uma recusa basta para acabar com ele.
    Agree {
        id: i64,
        yes: bool,
    },
    /// Um convite novo. Só para servidores de nível 5, como os de baixo.
    Invite {
        /// `None`: não vence.
        hours: Option<u32>,
        uses: Option<u32>,
        grade: Option<i64>,
    },
    DropInvite {
        code: String,
    },
    /// Estou escrevendo neste canal.
    Typing {
        channel: i64,
    },
    /// O apelido e a cor de alguém aqui. Os meus, ou os de quem está abaixo de mim.
    Nick {
        key: PublicKey,
        name: Option<String>,
        color: Option<u8>,
    },
    Rest(Option<Rest>),
    /// A chave pública de um bot novo. O segredo dela fica com quem o criou.
    NewBot {
        key: PublicKey,
        name: String,
        grades: Vec<i64>,
    },
    DropBot {
        key: PublicKey,
    },
    /// Só um bot toca. O arquivo já foi mandado. `at` começa a partir de um ponto.
    Play(Music),
    /// Para a música deste canal: o bot que a pôs, ou quem cuida das pessoas.
    Stop {
        voice: i64,
    },
    /// O próximo pedaço do que o bot toca ao vivo neste canal. Ver [`crate::Piece::write`].
    Sound {
        voice: i64,
        piece: String,
    },
    Ping,
}

/// O que cabe neste servidor, em bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    pub file: u64,
    pub total: u64,
    #[serde(default)]
    pub used: u64,
}

/// O que o servidor conta.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Tell {
    Welcome {
        server: String,
        role: Role,
        limits: Limits,
        channels: Vec<Channel>,
        /// Do programa que hospeda.
        #[serde(default)]
        version: String,
    },
    /// O que outro computador meu mandou por último. Vem antes do `Welcome`, só para programas de
    /// nível 4.
    Kept(Option<Likeness>),
    /// Só para a administração, em programas de nível 4.
    Circles(Circles),
    /// A conta entrou em outro computador. Só para programas de nível 4.
    Elsewhere,
    /// Um administrador precisa aceitar. A ligação continua, à espera.
    Waiting {
        server: String,
    },
    Refused(Refusal),
    /// A conta tem esta lista, e este computador não está nela. Só para programas de nível 2.
    Unlinked(Roster),
    /// Só para programas de nível 3, como os de baixo até `Members`.
    Pinned {
        id: i64,
        channel: i64,
        on: bool,
    },
    Pins {
        channel: i64,
        all: Vec<Said>,
    },
    Tallied {
        id: i64,
        channel: i64,
        tally: Tally,
    },
    Sounds(Vec<Sound>),
    Reacted {
        id: i64,
        channel: i64,
        all: Vec<Reaction>,
    },
    /// Só os canais que a pessoa vê.
    Categories(Vec<Category>),
    /// Alguém tocou um som do grupo no canal de voz em que estou.
    Played {
        id: i64,
        by: PublicKey,
    },
    Reports(Vec<Report>),
    /// Os convites que valem, a quem cuida das pessoas. Só para programas de nível 5, como os de
    /// baixo até `Members`.
    Invites(Vec<Invitation>),
    Typing {
        channel: i64,
        who: PublicKey,
    },
    Rest(Option<Rest>),
    /// O que toca em cada canal de voz que a pessoa vê.
    Musics(Vec<Music>),
    /// O próximo pedaço do que toca ao vivo no canal de voz em que estou. Só para programas de nível 7.
    Heard {
        voice: i64,
        piece: String,
    },
    Members {
        members: Vec<Member>,
        waiting: Vec<Member>,
    },
    Channels(Vec<Channel>),
    /// Só para quem disse que entende. `relay`: o servidor repassa a voz se for preciso.
    Voices {
        all: Vec<VoiceChannel>,
        relay: bool,
    },
    /// Só para quem entende, como os canais de voz.
    Grades(Vec<Grade>),
    /// A imagem do servidor.
    Image(Option<Face>),
    /// As imagens largas do servidor e dos canais que a pessoa vê. Só para quem entende.
    Signs(Vec<(Sign, Face)>),
    /// Se quem chega precisa ser aceito. Só para quem entende.
    Approval(bool),
    /// Só para programas de nível 1, como os três abaixo.
    Rules(Rules),
    /// Este computador é novo: falta um código da segunda verificação.
    Guarded {
        server: String,
    },
    /// A segunda verificação foi ligada. As senhas de reserva só aparecem agora.
    Spare(Vec<String>),
    /// Do mais novo ao mais antigo.
    Log {
        all: Vec<Record>,
        more: bool,
    },
    /// Alguém me levou a este canal de voz. Só para quem entende.
    Carried {
        channel: i64,
        by: String,
        #[serde(default)]
        keep: bool,
    },
    /// Esta pessoa me tirou do canal de voz.
    Expelled {
        by: String,
    },
    /// Os bloqueados, a quem pode desbloquear.
    Banned(Vec<Member>),
    Renamed {
        server: String,
    },
    YourRole(Role),
    Said {
        said: Box<Said>,
        ticket: Option<u64>,
    },
    /// Da mais antiga à mais nova. `more`: há outras antes.
    Page {
        channel: i64,
        all: Vec<Said>,
        more: bool,
    },
    /// Responde a [`Ask::Count`]. Nunca mais que [`MOST_COUNTED`].
    Counted {
        channel: i64,
        after: i64,
        before: i64,
        count: u32,
    },
    Found {
        text: String,
        all: Vec<Said>,
    },
    Deleted {
        id: i64,
        channel: i64,
    },
    /// Só para quem entende, como os canais de voz.
    Edited {
        id: i64,
        channel: i64,
        edit: Edit,
    },
    /// Do mais antigo ao de agora. O primeiro está na mensagem.
    Edits {
        id: i64,
        all: Vec<Edit>,
    },
    /// Só para quem entende, como os canais de voz.
    Previewed {
        id: i64,
        channel: i64,
        preview: LinkPreview,
    },
    /// O pedido não foi aceito. `ticket` se era uma mensagem.
    Sorry {
        why: Trouble,
        ticket: Option<u64>,
    },
    /// Pode mandar o arquivo a partir deste ponto. No tamanho dele, já está tudo lá.
    Ready {
        from: u64,
    },
    Done,
    Pong,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Refusal {
    Version,
    Banned,
    /// Não aceitaram, ou o servidor está cheio.
    No,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trouble {
    NotAllowed,
    /// O canal, a mensagem ou o arquivo não existe mais.
    Gone,
    TooBig,
    Full,
    /// Muitos pedidos de uma vez.
    /// Também quando se erra o código vezes demais.
    TooFast,
    /// O servidor não conseguiu gravar.
    Broken,
    /// O programa da outra pessoa ainda não entende isto. Só para quem pede algo que o tem.
    Old,
    /// Modo lento: faltam tantos segundos. Só para o nível 1, como os dois abaixo.
    Slow(u32),
    /// Este servidor só deixa com a segunda verificação ligada.
    NeedsGuard,
    WrongCode,
    /// O PIN deste canal é outro.
    WrongPin,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Com outra palavra aqui, o que já foi escrito nos servidores deixaria de valer.
    #[test]
    fn words_inside_the_math_never_change() {
        let server = PublicKey([1; 32]);
        let post = Post {
            channel: 1,
            at: 2,
            text: "oi".into(),
            files: Vec::new(),
            signature: String::new(),
            reply: None,
            poll: None,
            to: None,
        };
        let edit = Edit { at: 1, text: "oi".into(), signature: String::new() };
        let preview = LinkPreview {
            link: "a".into(),
            title: "b".into(),
            picture: None,
            signature: String::new(),
        };
        let all = [post.signed(server), edit.signed(server, "x"), preview.signed(server, "x")];
        assert_eq!(brand::print(&all.each_ref().map(Vec::as_slice)), 0xeb26_b590_93f5_18b3);
    }
}
