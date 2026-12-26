//! Preferências gravadas ao lado do programa, em `Data/Settings`.
//!
//! Das chamadas, guarda só o que é preciso para voltar às salas, com as senhas cifradas.

pub mod pin;
pub mod place;
pub mod profiles;
mod record;
mod secret;

pub use record::Record;

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

/// Versão do formato dos arquivos. Na 2, o ponto de encontro passou a vir preenchido.
const VERSION: u32 = 2;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    #[default]
    Dark,
    Light,
    /// Como o escuro, com o fundo todo preto.
    Oled,
    Contrast,
    System,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Interface {
    pub nickname: String,
    /// `None` segue o idioma do sistema.
    pub language: Option<String>,
    pub theme: ThemeChoice,
    /// Baixa versões novas sem perguntar.
    pub auto_update: bool,
    /// Última pasta em que um arquivo recebido foi guardado. `None` usa a de downloads.
    pub download_folder: Option<PathBuf>,
    /// Fechar a janela deixa o programa ao lado do relógio.
    pub close_to_tray: bool,
    /// A pessoa já sabe que ele fica lá.
    pub knows_tray: bool,
    /// A sala que eu crio fica guardada, e os outros também podem abri-la.
    pub keep_rooms: bool,
    pub guests_reopen: bool,
    /// Buscar o título e a imagem dos links que mando no chat.
    pub link_previews: bool,
    /// Mostrar aos amigos quando estou online, e receber pedidos e mensagens deles.
    pub friends: bool,
    /// Nas salas que eu abrir, quem não conheço espera a minha resposta.
    pub approval: bool,
    /// Nos canais de voz da tela inicial, mostrar só quem é amigo.
    pub only_friends: bool,
    /// Desfoca as conversas recentes até o mouse chegar.
    pub blur_talks: bool,
    /// Os últimos emojis usados, o mais novo primeiro.
    pub emojis: Vec<String>,
    /// Como apareço para os outros, e até quando, em segundos desde 1970.
    pub mood: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mood_until: Option<u64>,
    /// Mostrar quem fala por cima do jogo, em que canto dele e com quanta opacidade, em porcentagem.
    pub overlay: bool,
    pub overlay_corner: String,
    pub overlay_opacity: u8,
    /// A frase do perfil. Vazia, não há.
    pub phrase: String,
    /// Os amigos veem o jogo que estou jogando.
    pub show_game: bool,
    /// E o que ouço no Spotify.
    pub show_music: bool,
    /// Entrar direto, sem a tela que confere o som e a câmera.
    pub skip_lobby: bool,
    /// Última versão dos termos de uso que a pessoa aceitou.
    pub terms: u32,
    /// O perfil mais novo que já vi em um servidor.
    pub look_at: u64,
    /// Como a janela estava da última vez.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowPlace>,
    /// Volta a esta sala ao abrir, depois de trocar de versão no meio da chamada.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resume: Option<Resume>,
    /// Quando cada parte do meu perfil mudou, para a mais nova valer em todos os meus computadores.
    pub looks: BTreeMap<String, Stamp>,
}

/// De quando é uma parte do perfil.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub at: u64,
    /// O resumo do valor. Se ele mudou, a pessoa mexeu.
    pub is: String,
}

/// A janela fora do modo maximizado, e se ela estava nele.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowPlace {
    /// Em pontos da tela, sem descontar a escala.
    pub x: i32,
    pub y: i32,
    /// Já descontada a escala.
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

/// Uma chamada interrompida para trocar de versão.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resume {
    /// Posição em [`Settings::rooms`].
    pub room: usize,
    pub muted: bool,
    pub deafened: bool,
}

impl Default for Interface {
    fn default() -> Self {
        let (nickname, language, theme) = Default::default();
        Self {
            nickname,
            language,
            theme,
            auto_update: true,
            download_folder: None,
            close_to_tray: true,
            knows_tray: false,
            keep_rooms: true,
            guests_reopen: false,
            link_previews: true,
            friends: true,
            approval: true,
            only_friends: false,
            blur_talks: false,
            emojis: Vec::new(),
            mood: String::new(),
            mood_until: None,
            overlay: false,
            overlay_corner: "cima-esquerda".into(),
            overlay_opacity: 70,
            phrase: String::new(),
            show_game: true,
            show_music: true,
            skip_lobby: false,
            terms: 0,
            look_at: 0,
            window: None,
            resume: None,
            looks: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Audio {
    /// `None` segue o dispositivo padrão do sistema.
    pub input: Option<String>,
    pub output: Option<String>,
    pub join_muted: bool,
    /// Entrar sem ouvir nada, como o botão ao lado do meu nome deixou.
    pub join_deafened: bool,
    /// De 0 a 200. Com o ganho automático, 100 é o volume ideal.
    pub input_volume: u16,
    pub auto_gain: bool,
    /// Traz as vozes dos outros ao mesmo volume.
    pub even_voices: bool,
    /// Tira do microfone o que sai das caixas de som.
    pub cancel_echo: bool,
    pub reduce_noise: bool,
    /// Volume, em decibéis, abaixo do qual o microfone não envia nada. `None` envia tudo.
    pub threshold: Option<i16>,
    /// De 0 a 200, para tudo que vem da chamada.
    pub output_volume: u16,
    /// Permite passar de [`Audio::USUAL_LIMIT`].
    pub boost: bool,
    /// Volume de cada pessoa, pelo apelido. Só os diferentes de 100.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub people: BTreeMap<String, u16>,
}

impl Default for Audio {
    fn default() -> Self {
        Self {
            input: None,
            output: None,
            join_muted: false,
            join_deafened: false,
            input_volume: 100,
            auto_gain: true,
            even_voices: true,
            cancel_echo: true,
            reduce_noise: true,
            threshold: None,
            output_volume: 100,
            boost: false,
            people: BTreeMap::new(),
        }
    }
}

impl Audio {
    /// O maior volume, em porcentagem.
    pub const USUAL_LIMIT: u16 = 200;
    /// O mesmo, para quem pediu mais.
    pub const BOOST_LIMIT: u16 = 250;

    /// Onde fica o limite do microfone, em decibéis, e onde ele começa.
    pub const THRESHOLDS: std::ops::RangeInclusive<i16> = -60..=0;
    pub const FIRST_THRESHOLD: i16 = -45;

    pub const fn limit(&self) -> u16 {
        if self.boost { Self::BOOST_LIMIT } else { Self::USUAL_LIMIT }
    }

    /// Sem a permissão, o que estava acima volta ao limite de sempre.
    pub fn set_boost(&mut self, on: bool) {
        self.boost = on;
        self.fit();
    }

    pub fn volume_of(&self, name: &str) -> u16 {
        self.people.get(name).copied().unwrap_or(100)
    }

    pub fn set_volume_of(&mut self, name: &str, volume: u16) {
        if volume == 100 {
            self.people.remove(name);
        } else {
            self.people.insert(name.to_owned(), volume);
        }
    }

    fn fit(&mut self) {
        let limit = self.limit();
        for volume in [&mut self.input_volume, &mut self.output_volume]
            .into_iter()
            .chain(self.people.values_mut())
        {
            *volume = (*volume).min(limit);
        }
    }

    fn checked(mut self) -> Self {
        self.fit();
        let ends = Self::THRESHOLDS;
        self.threshold = self.threshold.map(|it| it.clamp(*ends.start(), *ends.end()));
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sounds {
    pub enabled: bool,
    /// De 0 a 100.
    pub volume: u8,
    /// Os sons que o grupo toca nas chamadas. Em zero, nenhum.
    pub group: u8,
    /// A música dos bots.
    pub music: u8,
}

impl Default for Sounds {
    fn default() -> Self {
        Self { enabled: true, volume: 75, group: 60, music: 50 }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VideoFormat {
    #[default]
    Automatic,
    Av1,
    H264,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Encoder {
    /// A placa dedicada, se houver.
    #[default]
    Automatic,
    Processor,
    /// A placa com este nome.
    Card(String),
}

/// Que som vai junto com a tela.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SharedSound {
    Nothing,
    /// Só da janela compartilhada.
    #[default]
    Window,
    Computer,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Video {
    /// Linhas da imagem. Zero é o tamanho da própria tela.
    pub height: u32,
    pub fps: u32,
    pub format: VideoFormat,
    pub encoder: Encoder,
    /// Limite de envio do vídeo, em Mbps, somando todos que assistem.
    pub upload: u32,
    /// Taxa da tela para cada pessoa, em kbps. Até a 0.14.0 era em Mbps, e zero deixava o
    /// programa escolher.
    pub bitrate: u32,
    pub sound: SharedSound,
    /// Identificador da webcam. `None` usa a primeira.
    pub camera: Option<String>,
    pub camera_height: u32,
    pub camera_fps: u32,
    /// Oferecer a janela do jogo aberto, durante uma chamada.
    pub suggest_games: bool,
    /// Programas que a pessoa disse que não são jogos, sem `.exe`.
    pub not_games: Vec<String>,
}

impl Video {
    pub const CAMERA_HEIGHTS: [(u32, &'static str); 3] =
        [(1080, "1080p"), (720, "720p"), (480, "480p")];
    pub const CAMERA_RATES: [(u32, &'static str); 2] = [(60, "60 FPS"), (30, "30 FPS")];
    pub const HEIGHTS: [u32; 5] = [0, 2160, 1440, 1080, 720];
    pub const RATES: [u32; 5] = [90, 75, 60, 30, 15];
    pub const UPLOAD: std::ops::RangeInclusive<u32> = 5..=200;
    pub const BITRATE: std::ops::RangeInclusive<u32> = 1000..=20_000;
    /// O máximo de antes, em Mbps.
    const OLD_BITRATE: u32 = 80;

    /// Troca pelo padrão o que alguém tenha escrito errado no arquivo.
    fn checked(mut self) -> Self {
        let default = Self::default();
        if !Self::HEIGHTS.contains(&self.height) {
            self.height = default.height;
        }
        if !Self::RATES.contains(&self.fps) {
            self.fps = default.fps;
        }
        if Self::CAMERA_HEIGHTS.iter().all(|(height, _)| *height != self.camera_height) {
            self.camera_height = default.camera_height;
        }
        if Self::CAMERA_RATES.iter().all(|(fps, _)| *fps != self.camera_fps) {
            self.camera_fps = default.camera_fps;
        }
        self.bitrate = match self.bitrate {
            0 => default.bitrate,
            old @ 1..=Self::OLD_BITRATE => old * 1000,
            now => now,
        };
        self.bitrate = self.bitrate.clamp(*Self::BITRATE.start(), *Self::BITRATE.end());
        self.upload = self.upload.clamp(*Self::UPLOAD.start(), *Self::UPLOAD.end());
        self
    }
}

impl Default for Video {
    fn default() -> Self {
        Self {
            height: 1080,
            fps: 60,
            format: VideoFormat::default(),
            encoder: Encoder::default(),
            upload: 40,
            // Fica boa em 1440p a 60 FPS com AV1.
            bitrate: 8000,
            sound: SharedSound::default(),
            camera: None,
            camera_height: 720,
            camera_fps: 30,
            suggest_games: true,
            not_games: Vec::new(),
        }
    }
}

/// Sala em que esta pessoa esteve e à qual pode voltar.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedRoom {
    pub name: String,
    /// Apelidos de quem já esteve nela, os últimos primeiro.
    pub people: Vec<String>,
    /// Chaves de quem já esteve nela, os últimos primeiro, para chamar de novo os que são amigos.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<String>,
    /// Última vez, em segundos desde 1970.
    pub last: u64,
    /// Convite e senha. Em memória, o texto. No arquivo, cifrado.
    pub key: String,
    /// Fixada: fica até a pessoa tirar, e nunca dá lugar a outra.
    pub favorite: bool,
    /// Chave de quem a criou.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    /// Só quem a criou pode abri-la. Para os outros, `key` vem sem a senha.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub only_owner: bool,
    /// Guardada só até voltar de uma atualização no meio da chamada.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub passing: bool,
}

impl SavedRoom {
    /// No lugar da senha, quando esta pessoa não pode abrir a sala.
    pub const LOCKED: &str = "-";

    /// Só dá para entrar com ela já aberta.
    pub fn is_locked(&self) -> bool {
        self.key.ends_with(" -")
    }

    /// Quantas salas recentes, e quantas pessoas de cada uma. As fixadas não têm limite.
    pub const MOST: usize = 12;
    pub const MOST_PEOPLE: usize = 14;
}

/// Alguém com quem esta pessoa já falou, em `people.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KnownPerson {
    /// Chave pública, em hexadecimal.
    pub key: String,
    /// O último apelido.
    pub name: String,
    /// Última vez, em segundos desde 1970.
    pub last: u64,
    pub volume: u16,
    /// Não a ouço, não a leio e não a vejo.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub blocked: bool,
    /// Não a ouço, sem perder o volume que escolhi.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub silenced: bool,
    /// Comparei o código com ela por outro meio.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub checked: bool,
}

impl KnownPerson {
    pub const MOST: usize = 200;
}

impl Default for KnownPerson {
    fn default() -> Self {
        Self {
            key: String::new(),
            name: String::new(),
            last: 0,
            volume: 100,
            blocked: false,
            silenced: false,
            checked: false,
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct PeopleFile {
    people: Vec<KnownPerson>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    quiet: BTreeMap<String, u64>,
}

/// Em que pé está uma amizade.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Bond {
    #[default]
    Friends,
    /// Pedi, e a pessoa ainda não aceitou.
    Asked,
    /// Ela pediu, e ainda não respondi.
    Wants,
    /// Não quis. Fica anotado para o pedido não voltar a cada vez.
    Refused,
}

/// Alguém da lista de amigos, em `friends.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Friend {
    /// O ID, que sai da chave.
    pub code: String,
    /// Chaves públicas, em hexadecimal. Vazias até a pessoa aceitar o pedido, a não ser a primeira
    /// quando o pedido saiu de um servidor em que estamos os dois.
    pub key: String,
    pub mailbox: String,
    /// O último apelido. Vazio enquanto só se conhece o ID.
    pub name: String,
    pub bond: Bond,
    /// O que escrevi e ainda espera por ela. Cifrado no arquivo.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub waiting: Vec<String>,
    /// Até quando as mensagens dela não avisam, em segundos desde 1970.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quiet_until: Option<u64>,
    /// Fica no alto da lista.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// A pasta em que está, pelo nome dela. Vazia, nenhuma.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub folder: String,
    /// Avisa quando ela ficar online.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub tells: bool,
}

/// Uma mensagem que pedi para lembrar, em `reminders.toml`. Vai cifrada: é um pedaço de conversa.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Reminder {
    /// Quando avisar, em segundos desde 1970.
    pub at: u64,
    pub name: String,
    pub text: String,
    /// A chave do servidor em que ela está, e o canal. Sem ela, a conversa é com um amigo.
    pub server: String,
    pub channel: i64,
    pub friend: String,
}

impl Reminder {
    pub const MOST: usize = 50;
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct RemindersFile {
    hidden: String,
}

/// Um grupo de amigos na lista.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Folder {
    pub name: String,
    pub folded: bool,
}

impl Folder {
    pub const MOST: usize = 20;
}

impl Friend {
    /// Mensagens que podem esperar por alguém.
    pub const MOST_WAITING: usize = 20;
    /// Silenciada até eu mudar de ideia. O arquivo não guarda números maiores.
    pub const FOREVER: u64 = i64::MAX.cast_unsigned();

    /// Contando os pedidos. Cada um custa uma consulta ao servidor ao abrir o programa.
    pub const MOST: usize = 100;
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct FriendsFile {
    friends: Vec<Friend>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    folders: Vec<Folder>,
}

/// Servidor de um grupo, em `servers.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedServer {
    /// Vazio enquanto quem o criou não o hospedou.
    pub address: String,
    pub name: String,
    /// Chave pública dele, em hexadecimal. Vazia antes da primeira visita.
    pub key: String,
    /// A configuração, com a chave, se foi criado aqui. Em memória, o texto. No arquivo, cifrada.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub setup: String,
    /// Fica neste computador, e funciona enquanto o programa estiver aberto.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub here: bool,
    /// Onde estão os dados dele, se já ficou neste computador. Sem ela, na pasta do programa.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<PathBuf>,
    /// A última mensagem lida de cada canal.
    pub seen: BTreeMap<String, i64>,
    /// Os canais que não avisam, ou [`Self::WHOLE`], e até quando, em segundos desde 1970.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub quiet: BTreeMap<String, u64>,
    /// As categorias fechadas na lista de canais.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub folded: Vec<i64>,
    /// Os canais de voz recolhidos: não mostram quem está neles, nem quantos.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub shut: Vec<i64>,
    /// As cópias automáticas de um que fica aqui.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup: Option<SavedBackup>,
}

/// Onde e quando copiar um servidor que fica neste computador.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedBackup {
    pub folder: PathBuf,
    pub hours: u32,
    /// Quantas cópias manter.
    pub keep: u32,
    /// O que abre as cópias.
    pub code: String,
    /// O código não fica junto delas.
    pub locked: bool,
}

impl Default for SavedBackup {
    fn default() -> Self {
        Self { folder: PathBuf::new(), hours: 24, keep: 7, code: String::new(), locked: false }
    }
}

impl SavedServer {
    pub const MOST: usize = 20;
    /// Em `quiet`, no lugar do canal: o servidor inteiro.
    pub const WHOLE: &str = "*";

    /// Este canal não avisa, por ele ou por causa do servidor.
    pub fn is_quiet(&self, channel: i64) -> bool {
        self.is_all_quiet() || self.quiet.contains_key(&channel.to_string())
    }

    pub fn is_all_quiet(&self) -> bool {
        self.quiet.contains_key(Self::WHOLE)
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct ServersFile {
    servers: Vec<SavedServer>,
}

/// `identity.toml`. Uma pasta levada a outro computador não abre lá: ele ganha outra, e a
/// primeira continua aqui para quando voltar.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct IdentityFile {
    secrets: Vec<String>,
}

/// `device.toml`.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct DeviceFile {
    hidden: String,
}

/// Um computador da conta, como a pessoa o vê. Os outros só conhecem a chave.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Computer {
    /// A chave pública dele, em hexadecimal.
    pub key: String,
    pub name: String,
    /// Em segundos desde 1970.
    pub since: u64,
}

/// O que este computador sabe dos que podem usar a conta.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Links {
    /// Os segredos, em hexadecimal: o deste computador e, só no principal, o que assina a lista.
    pub device: String,
    pub keeper: Option<String>,
    /// A lista assinada, em JSON.
    pub roster: String,
    pub computers: Vec<Computer>,
}

/// Sem os segredos, que não podem parar em um registro.
impl std::fmt::Debug for Links {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Links({} computadores)", self.computers.len())
    }
}

/// `links.toml`.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct LinksFile {
    hidden: String,
    /// A conta não vale mais aqui.
    unlinked: bool,
}

/// A lista de outra conta, em `rosters.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KnownRoster {
    pub key: String,
    /// Em JSON.
    pub roster: String,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct RostersFile {
    rosters: Vec<KnownRoster>,
}

/// Atalhos que valem com qualquer programa na frente, em `hotkeys.toml`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shortcuts {
    /// A voz só sai com a tecla `talk` apertada.
    pub push_to_talk: bool,
    pub talk: Option<String>,
    pub toggle_mic: Option<String>,
    pub toggle_deafen: Option<String>,
}

/// `rooms.toml`, a mais recente primeiro.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct RoomsFile {
    rooms: Vec<SavedRoom>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    pub interface: Interface,
    pub audio: Audio,
    pub sounds: Sounds,
    pub video: Video,
    pub shortcuts: Shortcuts,
    pub rooms: Vec<SavedRoom>,
    /// As últimas primeiro.
    pub people: Vec<KnownPerson>,
    /// Quem não é amigo e não avisa, pela chave, e até quando, em segundos desde 1970.
    pub quiet: BTreeMap<String, u64>,
    /// Na ordem em que chegaram à lista.
    pub friends: Vec<Friend>,
    /// As pastas da lista de amigos, na ordem.
    pub folders: Vec<Folder>,
    pub servers: Vec<SavedServer>,
    pub reminders: Vec<Reminder>,
}

impl Settings {
    /// Fixadas no topo, cada grupo na ordem em que estava. Só as recentes têm limite.
    pub fn sort_rooms(&mut self) {
        self.rooms.sort_by_key(|room| !room.favorite);
        let fixed = self.rooms.iter().filter(|room| room.favorite).count();
        self.rooms.truncate(fixed + SavedRoom::MOST);
    }
}

/// `audio.toml`: aparelhos e avisos sonoros juntos.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct AudioFile {
    #[serde(flatten)]
    audio: Audio,
    alerts: Option<Sounds>,
}

/// Onde os avisos sonoros ficavam antes de irem para `audio.toml`.
const OLD_SOUNDS: &str = "sons";
/// O que havia para configurar da rede até a 0.9.0.
const OLD_NETWORK: &str = "network";

/// Arquivo com a versão na frente.
#[derive(Serialize, Deserialize)]
struct Versioned<T> {
    version: u32,
    #[serde(flatten)]
    content: T,
}

/// Pasta das preferências.
#[derive(Debug, Clone)]
pub struct Store(PathBuf);

impl Store {
    /// Na pasta da pessoa. Ver [`place`].
    pub fn open() -> io::Result<Self> {
        Ok(Self::at(&place::data().ok_or(io::ErrorKind::NotFound)?))
    }

    pub fn at(data: &Path) -> Self {
        Self(data.join("Settings"))
    }

    /// A pasta `Data`, com tudo o que o programa guarda.
    pub fn folder(&self) -> Option<PathBuf> {
        self.0.parent().map(Path::to_owned)
    }

    /// Arquivo ausente vira o padrão. Um que não dá para ler é guardado com outro nome, para
    /// não ser sobrescrito.
    pub fn load(&self) -> Settings {
        let AudioFile { audio, alerts } = self.read("audio");
        let PeopleFile { people, quiet } = self.read("people");
        let (friends, folders) = self.read_friends();
        let mut settings = Settings {
            interface: self.read("interface"),
            audio: audio.checked(),
            sounds: alerts.unwrap_or_else(|| self.read(OLD_SOUNDS)),
            video: self.read::<Video>("video").checked(),
            shortcuts: self.read("hotkeys"),
            rooms: self.read_rooms(),
            people,
            quiet,
            friends,
            folders,
            servers: self.read_servers(),
            reminders: self.read_reminders(),
        };
        settings.sounds.volume = settings.sounds.volume.min(100);
        settings
    }

    pub fn save(&self, settings: &Settings) -> io::Result<()> {
        fs::create_dir_all(&self.0)?;
        self.write("interface", &settings.interface)?;
        let (audio, alerts) = (settings.audio.clone(), Some(settings.sounds.clone()));
        self.write("audio", &AudioFile { audio, alerts })?;
        // Já está em `audio.toml`. Se não der para apagar, só sobra um arquivo sem uso.
        let _ = fs::remove_file(self.path(OLD_SOUNDS, "toml"));
        self.write("video", &settings.video)?;
        self.write("hotkeys", &settings.shortcuts)?;
        // Tinha a senha de um retransmissor, que o programa não usa mais.
        let _ = fs::remove_file(self.path(OLD_NETWORK, "toml"));
        let has_people = !settings.people.is_empty() || !settings.quiet.is_empty();
        if has_people || self.path("people", "toml").exists() {
            let (people, quiet) = (settings.people.clone(), settings.quiet.clone());
            self.write("people", &PeopleFile { people, quiet })?;
        }
        if !settings.friends.is_empty() || self.path("friends", "toml").exists() {
            self.write_friends(&settings.friends, &settings.folders)?;
        }
        self.write_servers(&settings.servers)?;
        self.write_reminders(&settings.reminders)?;
        self.write_rooms(&settings.rooms)
    }

    fn read_reminders(&self) -> Vec<Reminder> {
        let file: RemindersFile = self.read("reminders");
        serde_json::from_str(&secret::unprotect(&file.hidden)).unwrap_or_default()
    }

    fn write_reminders(&self, all: &[Reminder]) -> io::Result<()> {
        // A cifra sai diferente a cada vez: só regrava se algo mudou.
        if self.read_reminders() == all {
            return Ok(());
        }
        let hidden = secret::protect(&serde_json::to_string(all)?);
        self.write("reminders", &RemindersFile { hidden })
    }

    /// O segredo da identidade deste computador, ou o de `new`, que passa a ser o dele. `None`
    /// quando não há como guardar.
    pub fn identity(&self, new: &str) -> Option<String> {
        let mut file: IdentityFile = self.read("identity");
        let mut known = file.secrets.iter().map(|hidden| secret::unprotect(hidden));
        if let Some(known) = known.find(|secret| !secret.is_empty()) {
            return Some(known);
        }
        // Há uma, atrás de um PIN: outra por cima a perderia.
        if file.secrets.iter().any(|hidden| secret::is_locked(hidden)) {
            return None;
        }
        let hidden = secret::protect(new);
        if hidden.is_empty() {
            return None;
        }
        file.secrets.push(hidden);
        fs::create_dir_all(&self.0).ok()?;
        self.write("identity", &file).ok()?;
        Some(new.to_owned())
    }

    /// O segredo da identidade em uso. `None` antes da primeira.
    pub fn secret(&self) -> Option<String> {
        let file: IdentityFile = self.read("identity");
        let mut known = file.secrets.iter().map(|hidden| secret::unprotect(hidden));
        known.find(|secret| !secret.is_empty())
    }

    /// O que faz um servidor reconhecer este computador. Não sai daqui nem quando a conta é levada a
    /// outro: lá, a segunda verificação precisa ser pedida.
    pub fn device(&self) -> Option<String> {
        let file: DeviceFile = self.read("device");
        let known = secret::unprotect(&file.hidden);
        if !known.is_empty() {
            return Some(known);
        }
        if secret::is_locked(&file.hidden) {
            return None;
        }
        let mut bytes = [0_u8; 32];
        aws_lc_rs::rand::fill(&mut bytes).ok()?;
        let new: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        let hidden = secret::protect(&new);
        if hidden.is_empty() {
            return None;
        }
        fs::create_dir_all(&self.0).ok()?;
        self.write("device", &DeviceFile { hidden }).ok()?;
        Some(new)
    }

    /// Os computadores da conta. `None` enquanto não se vinculou nenhum.
    pub fn links(&self) -> Option<Links> {
        let file: LinksFile = self.read("links");
        serde_json::from_str(&secret::unprotect(&file.hidden)).ok()
    }

    /// `None` esquece a lista, junto com o aviso de que a conta não vale aqui.
    pub fn save_links(&self, links: Option<&Links>) -> io::Result<()> {
        let hidden = match links {
            Some(links) => {
                let hidden = secret::protect(&serde_json::to_string(links)?);
                if hidden.is_empty() {
                    return Err(io::ErrorKind::PermissionDenied.into());
                }
                hidden
            }
            None if !self.path("links", "toml").exists() => return Ok(()),
            None => String::new(),
        };
        fs::create_dir_all(&self.0)?;
        self.write("links", &LinksFile { hidden, unlinked: false })
    }

    /// A conta deixou de valer neste computador.
    pub fn is_unlinked(&self) -> bool {
        self.read::<LinksFile>("links").unlinked
    }

    pub fn set_unlinked(&self) -> io::Result<()> {
        let file: LinksFile = self.read("links");
        fs::create_dir_all(&self.0)?;
        self.write("links", &LinksFile { unlinked: true, ..file })
    }

    /// As listas das outras contas.
    pub fn rosters(&self) -> Vec<KnownRoster> {
        self.read::<RostersFile>("rosters").rosters
    }

    pub fn save_rosters(&self, rosters: Vec<KnownRoster>) -> io::Result<()> {
        fs::create_dir_all(&self.0)?;
        self.write("rosters", &RostersFile { rosters })
    }

    /// Passa a usar a identidade deste segredo. A que estava em uso continua guardada, atrás dela.
    pub fn adopt(&self, new: &str) -> io::Result<()> {
        let mut file: IdentityFile = self.read("identity");
        file.secrets.retain(|hidden| secret::unprotect(hidden) != new);
        let hidden = secret::protect(new);
        if hidden.is_empty() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        file.secrets.insert(0, hidden);
        fs::create_dir_all(&self.0)?;
        self.write("identity", &file)
    }

    /// O nome desta pessoa, sem ler o resto.
    pub fn nickname(&self) -> String {
        self.read::<Interface>("interface").nickname
    }

    /// A foto desta pessoa, pequena, em JPEG.
    pub fn photo(&self) -> Option<Vec<u8>> {
        self.picture("photo", "jpg")
    }

    /// A versão animada da foto, se houver.
    pub fn motion(&self) -> Option<Vec<u8>> {
        self.picture("photo", "anim")
    }

    /// A imagem larga do perfil, e a versão animada dela.
    pub fn banner(&self) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
        (self.picture("banner", "jpg"), self.picture("banner", "anim"))
    }

    fn picture(&self, name: &str, kind: &str) -> Option<Vec<u8>> {
        fs::read(self.path(name, kind)).ok()
    }

    pub fn save_photo(&self, photo: Option<&[u8]>, motion: Option<&[u8]>) -> io::Result<()> {
        self.save_picture("photo", "jpg", photo)?;
        self.save_picture("photo", "anim", motion)
    }

    /// O efeito em volta da foto: uma amostra parada, e os quadros.
    pub fn effect(&self) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
        (self.picture("effect", "jpg"), self.picture("effect", "anim"))
    }

    pub fn save_effect(&self, still: Option<&[u8]>, motion: Option<&[u8]>) -> io::Result<()> {
        self.save_picture("effect", "jpg", still)?;
        self.save_picture("effect", "anim", motion)
    }

    pub fn save_banner(&self, still: Option<&[u8]>, motion: Option<&[u8]>) -> io::Result<()> {
        self.save_picture("banner", "jpg", still)?;
        self.save_picture("banner", "anim", motion)
    }

    fn save_picture(&self, name: &str, kind: &str, picture: Option<&[u8]>) -> io::Result<()> {
        let path = self.path(name, kind);
        match picture {
            Some(photo) => {
                fs::create_dir_all(&self.0)?;
                fs::write(path, photo)
            }
            None if path.exists() => fs::remove_file(path),
            None => Ok(()),
        }
    }

    fn read_friends(&self) -> (Vec<Friend>, Vec<Folder>) {
        let FriendsFile { mut friends, folders } = self.read("friends");
        for friend in &mut friends {
            let open = friend.waiting.iter().map(|text| secret::unprotect(text));
            friend.waiting = open.filter(|text| !text.is_empty()).collect();
        }
        (friends, folders)
    }

    fn write_friends(&self, friends: &[Friend], folders: &[Folder]) -> io::Result<()> {
        // A cifra só muda quando a mensagem muda.
        let saved =
            self.read::<FriendsFile>("friends").friends.into_iter().flat_map(|it| it.waiting);
        let saved: Vec<_> = saved.map(|hidden| (secret::unprotect(&hidden), hidden)).collect();
        let hide = |text: &String| {
            let known = saved.iter().find(|(open, _)| open == text);
            known.map_or_else(|| secret::protect(text), |(_, hidden)| hidden.clone())
        };
        let hidden = friends.iter().map(|friend| {
            // Sem um cofre do sistema, ela só espera enquanto o programa estiver aberto.
            let waiting = friend.waiting.iter().map(hide).filter(|text| !text.is_empty());
            Friend { waiting: waiting.collect(), ..friend.clone() }
        });
        self.write("friends", &FriendsFile { friends: hidden.collect(), folders: folders.to_vec() })
    }

    /// Sem as que vieram de outro computador, que aqui não abrem.
    fn read_rooms(&self) -> Vec<SavedRoom> {
        let RoomsFile { mut rooms } = self.read("rooms");
        for room in &mut rooms {
            room.key = secret::unprotect(&room.key);
        }
        rooms.retain(|room| !room.key.is_empty());
        rooms
    }

    fn write_rooms(&self, rooms: &[SavedRoom]) -> io::Result<()> {
        // Como a senha acima: a cifra só muda quando a sala muda.
        let saved = self.read::<RoomsFile>("rooms").rooms.into_iter().map(|room| room.key);
        let saved: Vec<_> = saved.map(|hidden| (secret::unprotect(&hidden), hidden)).collect();
        let hide = |key: &str| {
            let known = saved.iter().find(|(open, _)| open == key);
            known.map_or_else(|| secret::protect(key), |(_, hidden)| hidden.clone())
        };
        let hidden = rooms.iter().map(|room| SavedRoom { key: hide(&room.key), ..room.clone() });
        // Sem um cofre do sistema, a sala não é guardada.
        let rooms: Vec<_> = hidden.filter(|room| !room.key.is_empty()).collect();
        if rooms.is_empty() && !self.path("rooms", "toml").exists() {
            return Ok(());
        }
        self.write("rooms", &RoomsFile { rooms })
    }

    fn read_servers(&self) -> Vec<SavedServer> {
        let ServersFile { mut servers } = self.read("servers");
        for server in &mut servers {
            server.setup = secret::unprotect(&server.setup);
        }
        servers
    }

    fn write_servers(&self, servers: &[SavedServer]) -> io::Result<()> {
        if servers.is_empty() && !self.path("servers", "toml").exists() {
            return Ok(());
        }
        // A cifra só muda quando a configuração muda.
        let saved = self.read::<ServersFile>("servers").servers.into_iter().map(|it| it.setup);
        let saved: Vec<_> = saved.map(|hidden| (secret::unprotect(&hidden), hidden)).collect();
        let hide = |setup: &str| {
            if setup.is_empty() {
                return Ok(String::new());
            }
            let known = saved.iter().find(|(open, _)| open == setup);
            let hidden = known.map_or_else(|| secret::protect(setup), |(_, it)| it.clone());
            // Sem como cifrar, a chave do servidor não pode ficar à mostra, nem sumir calada.
            if hidden.is_empty() { Err(io::ErrorKind::PermissionDenied) } else { Ok(hidden) }
        };
        let servers = servers
            .iter()
            .map(|server| Ok(SavedServer { setup: hide(&server.setup)?, ..server.clone() }));
        self.write("servers", &ServersFile { servers: servers.collect::<io::Result<_>>()? })
    }

    fn path(&self, name: &str, extension: &str) -> PathBuf {
        self.0.join(name).with_extension(extension)
    }

    fn read<T: DeserializeOwned + Default>(&self, name: &str) -> T {
        self.read_versioned(name).1
    }

    /// O conteúdo e a versão do formato em que estava.
    fn read_versioned<T: DeserializeOwned + Default>(&self, name: &str) -> (u32, T) {
        let path = self.path(name, "toml");
        let Ok(text) = fs::read_to_string(&path) else { return (VERSION, T::default()) };
        match toml::from_str::<Versioned<T>>(&text) {
            Ok(file) if file.version <= VERSION => (file.version, file.content),
            _ => {
                let _ = fs::rename(&path, self.path(name, "invalid.toml"));
                (VERSION, T::default())
            }
        }
    }

    /// Escreve ao lado e troca de uma vez: uma queda de energia não deixa meio arquivo.
    fn write<T: Serialize>(&self, name: &str, content: &T) -> io::Result<()> {
        let text =
            toml::to_string(&Versioned { version: VERSION, content }).map_err(io::Error::other)?;
        let path = self.path(name, "toml");
        if fs::read_to_string(&path).is_ok_and(|current| current == text) {
            return Ok(());
        }
        let temporary = self.path(name, "tmp");
        fs::write(&temporary, text)?;
        fs::rename(temporary, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("nekoyobu-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        path
    }

    #[test]
    fn settings_survive_a_restart() {
        let data = folder("grava");
        let store = Store::at(&data);
        assert_eq!(store.load(), Settings::default());
        let settings = Settings {
            interface: Interface {
                look_at: 7,
                looks: [("frase".to_owned(), Stamp { at: 5, is: "ab".into() })].into(),
                nickname: "Zé “Aspas” \\ 🐱".into(),
                language: Some("es".into()),
                theme: ThemeChoice::System,
                auto_update: false,
                download_folder: Some("D:\\Coisas “X”".into()),
                close_to_tray: false,
                knows_tray: true,
                keep_rooms: false,
                guests_reopen: true,
                link_previews: false,
                approval: false,
                only_friends: true,
                blur_talks: true,
                emojis: vec!["🔥".into()],
                mood: "ocupado".into(),
                mood_until: Some(1_800_000_000),
                overlay: true,
                overlay_corner: "baixo-direita".into(),
                overlay_opacity: 45,
                phrase: "Já volto “rápido”".into(),
                show_game: false,
                show_music: false,
                skip_lobby: true,
                friends: false,
                window: Some(WindowPlace {
                    x: -7,
                    y: 30,
                    width: 1000,
                    height: 700,
                    maximized: true,
                }),
                terms: 1,
                resume: Some(Resume { room: 2, muted: true, deafened: false }),
            },
            audio: Audio {
                input: Some("{0.0.1}".into()),
                output: None,
                join_muted: true,
                join_deafened: true,
                input_volume: 150,
                auto_gain: false,
                even_voices: false,
                cancel_echo: false,
                reduce_noise: false,
                threshold: Some(-38),
                output_volume: 80,
                boost: true,
                people: BTreeMap::from([("Zé “Aspas”".into(), 240)]),
            },
            sounds: Sounds { enabled: false, volume: 30, group: 45, music: 35 },
            video: Video {
                height: 0,
                fps: 15,
                format: VideoFormat::H264,
                encoder: Encoder::Card("Placa “X”".into()),
                bitrate: 4500,
                upload: 5,
                sound: SharedSound::Computer,
                camera: Some("\\\\?\\usb#vid".into()),
                camera_height: 480,
                camera_fps: 60,
                suggest_games: false,
                not_games: vec!["planilha".into()],
            },
            shortcuts: Shortcuts {
                push_to_talk: true,
                talk: Some("05".into()),
                toggle_mic: Some("ctrl+4D".into()),
                toggle_deafen: None,
            },
            rooms: vec![SavedRoom {
                name: "Sala “X”".into(),
                people: vec!["Bia".into()],
                keys: vec!["ab".into()],
                last: 1_790_000_000,
                key: "BANDO-SEGREDO SENHA".into(),
                favorite: true,
                owner: Some("aa".into()),
                only_owner: true,
                passing: true,
            }],
            people: vec![KnownPerson {
                key: "aa".into(),
                name: "Bia".into(),
                last: 3,
                volume: 140,
                blocked: true,
                silenced: true,
                checked: true,
            }],
            quiet: [("cd".repeat(32), 1_800_000_000)].into(),
            servers: vec![SavedServer {
                address: "turma.exemplo.com".into(),
                here: true,
                folder: Some("D:\\Toca “X”".into()),
                name: "Toca".into(),
                key: "ab".into(),
                setup: "key = \"segredo\"\n".into(),
                seen: [("1".into(), 9)].into(),
                quiet: [("7".to_owned(), Friend::FOREVER)].into(),
                folded: vec![2],
                shut: vec![3, 8],
                backup: Some(SavedBackup { folder: "D:/copias".into(), ..SavedBackup::default() }),
            }],
            friends: vec![Friend {
                code: "AAAA-BBBB-CCCC".into(),
                key: "aa".into(),
                mailbox: "bb".into(),
                name: "Bia".into(),
                bond: Bond::Wants,
                waiting: vec!["até “amanhã”".into()],
                quiet_until: Some(Friend::FOREVER),
                pinned: true,
                folder: "Time".into(),
                tells: true,
            }],
            reminders: vec![Reminder {
                at: 1_800_000_000,
                name: "Leo".into(),
                text: "levar “o mapa”".into(),
                server: "ab".into(),
                channel: 3,
                friend: String::new(),
            }],
            folders: vec![Folder { name: "Time".into(), folded: true }],
        };
        fs::create_dir_all(&store.0).unwrap();
        fs::write(store.path(OLD_NETWORK, "toml"), "turn_password = \"x\"").unwrap();
        store.save(&settings).unwrap();
        assert!(!store.path(OLD_NETWORK, "toml").exists());
        let rooms = || fs::read_to_string(store.path("rooms", "toml")).unwrap();
        let first = rooms();
        assert!(first.contains("Bia") && !first.contains("SEGREDO"), "{first}");
        store.save(&settings).unwrap();
        assert_eq!(rooms(), first, "regravou sem mudar");
        assert_eq!(store.load(), settings);
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn fixed_rooms_never_give_way() {
        let room = |number: usize, favorite| SavedRoom {
            name: number.to_string(),
            favorite,
            ..SavedRoom::default()
        };
        let rooms = (0..60).map(|number| room(number, number % 3 == 0)).collect();
        let mut settings = Settings { rooms, ..Settings::default() };
        settings.sort_rooms();
        let names = |rooms: &[SavedRoom]| -> Vec<usize> {
            rooms.iter().map(|room| room.name.parse().unwrap()).collect()
        };
        let (fixed, recent) = settings.rooms.split_at(20);
        assert_eq!(names(fixed), (0..60).step_by(3).collect::<Vec<_>>());
        assert_eq!(names(recent), (0..60).filter(|it| it % 3 != 0).take(12).collect::<Vec<_>>());
        // Muitas recentes depois, continuam as mesmas, na mesma ordem.
        for number in 100..200 {
            settings.rooms.insert(0, room(number, false));
            settings.sort_rooms();
        }
        assert_eq!(names(&settings.rooms[..20]), (0..60).step_by(3).collect::<Vec<_>>());
        assert_eq!(settings.rooms.len(), 20 + SavedRoom::MOST);
    }

    #[test]
    fn identity_is_kept_and_hidden() {
        let data = folder("identidade");
        let store = Store::at(&data);
        assert_eq!(store.identity("primeiro").unwrap(), "primeiro");
        assert_eq!(store.identity("segundo").unwrap(), "primeiro");
        let path = store.path("identity", "toml");
        assert!(!fs::read_to_string(&path).unwrap().contains("primeiro"));
        // Veio de outro computador: não abre aqui, mas não se perde.
        fs::write(&path, "version = 2\nsecrets = [\"abcd\"]").unwrap();
        assert_eq!(store.identity("segundo").unwrap(), "segundo");
        assert!(fs::read_to_string(&path).unwrap().contains("abcd"));
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn broken_or_newer_files_are_kept_aside() {
        let data = folder("quebra");
        let store = Store::at(&data);
        store.save(&Settings::default()).unwrap();
        fs::write(store.path("audio", "toml"), "isto não é toml").unwrap();
        fs::write(store.path("hotkeys", "toml"), "version = 99\ntalk = \"x\"").unwrap();
        assert_eq!(store.load(), Settings::default());
        assert!(store.path("audio", "invalid.toml").exists());
        assert!(store.path("hotkeys", "invalid.toml").exists());
        // Sem a permissão, ninguém passa do limite.
        let mut loud = Audio { input_volume: 250, boost: true, ..Audio::default() };
        loud.set_volume_of("Bia", 230);
        assert_eq!(loud.clone().checked(), loud);
        loud.set_boost(false);
        assert_eq!((loud.input_volume, loud.volume_of("Bia")), (200, 200));
        // Campo que falta usa o padrão, sem perder o resto.
        fs::write(store.path("audio", "toml"), "version = 1\n[alerts]\nvolume = 200").unwrap();
        assert_eq!(
            store.load().sounds,
            Sounds { enabled: true, volume: 100, group: 60, music: 50 }
        );
        fs::write(
            store.path("video", "toml"),
            "version = 1\nheight = 7\nfps = 30\nupload = 0\ncamera_fps = 7",
        )
        .unwrap();
        let video = Video { fps: 30, upload: 5, ..Video::default() };
        assert_eq!(store.load().video, video);
        // Até a 0.14.0 era em Mbps, e zero era a automática.
        for (old, now) in
            [(0, 8000), (1, 1000), (6, 6000), (80, 20_000), (2500, 2500), (99_000, 20_000)]
        {
            let words = format!("version = 1\nbitrate = {old}");
            fs::write(store.path("video", "toml"), words).unwrap();
            assert_eq!(store.load().video.bitrate, now, "{old}");
        }
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn old_sounds_file_moves_into_audio() {
        let data = folder("muda");
        let store = Store::at(&data);
        fs::create_dir_all(&store.0).unwrap();
        fs::write(store.path("audio", "toml"), "version = 1\njoin_muted = true").unwrap();
        fs::write(store.path("sons", "toml"), "version = 1\nenabled = false\nvolume = 20").unwrap();
        let settings = store.load();
        assert_eq!(settings.sounds, Sounds { enabled: false, volume: 20, group: 60, music: 50 });
        assert!(settings.audio.join_muted);
        store.save(&settings).unwrap();
        assert!(!store.path("sons", "toml").exists());
        assert_eq!(store.load(), settings);
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn photo_stays_until_it_is_removed() {
        let folder = std::env::temp_dir().join(format!("turma-foto-{}", std::process::id()));
        let store = Store::at(&folder);
        assert!(store.photo().is_none() && store.save_photo(None, None).is_ok());
        store.save_photo(Some(b"foto"), Some(b"quadros")).unwrap();
        assert_eq!(store.motion().as_deref(), Some(&b"quadros"[..]));
        assert_eq!(store.photo().as_deref(), Some(&b"foto"[..]));
        store.save_photo(Some(b"foto"), None).unwrap();
        assert!(store.motion().is_none());
        store.save_photo(None, None).unwrap();
        assert!(store.photo().is_none());
        fs::remove_dir_all(folder).unwrap();
    }
}
