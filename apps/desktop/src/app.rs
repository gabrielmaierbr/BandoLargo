//! Estado do aplicativo e o que cada comando faz.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use iced::advanced::widget::operation::focusable::unfocus;
use iced::keyboard::{self, Key, key};
use iced::widget::image::Handle;
use iced::widget::operation;
use iced::{
    Element, Point, Size, Subscription, Task, Theme, clipboard, futures, system, theme::Mode,
    window,
};
use nekoyobu_audio::note::{self, Recorder};
use nekoyobu_audio::{Cue, Cues, Engine, Flow, devices};
use nekoyobu_hotkeys::Combo;
use nekoyobu_hub::{Phase as HubPhase, Sign};
use nekoyobu_i18n::{Language, Texts};
use nekoyobu_network::{
    About, Content, End, Event, Feed, FileId, Identity, Invite, Keeping, Key as RoomKey, Look,
    MEETING_POINTS, Mood, Nat, Network, Online, PeerId, Person, Proof, PublicKey, Refusal, Room,
    STUN, STUN_TOO, Snapshot, Stream, TransferState, Why, check_meeting, check_nat,
    clean_file_name, clean_name, code, is_open, size_of, trace_to,
};
use nekoyobu_session::{Change, MuteState};
use nekoyobu_storage::{Bond, Resume, SavedRoom, Settings, SharedSound, Store, ThemeChoice, place};
use nekoyobu_video::{Film, PLAYS_FILMS};
use nekoyobu_window::{Awake, Firewall, Keeper, Pasted, Tray, TrayEvent, TrayMenu};

use crate::bootstrap::{float_settings, menu_settings, window_settings};
use crate::call::Call;
use crate::camera::MyCamera;
use crate::chat::{Attachment, Author, ChatMessage, FileCard, Line, MOST_FILES, Volume};
use crate::crash;
use crate::effect::Ready;
use crate::film::{Showing, is_audio, keep_audio};
use crate::friends::{self, Circle, Other, Talk};
use crate::journal::{self, CallLog, Journal, What, Who, calls};
use crate::marks;
use crate::people::{
    Meeting, blocked, is_blocked, known, meet, set_blocked, set_checked, set_volume_of, silence,
    volume_of,
};
use crate::pictures::{self, Picture, comes_alone, is_picture, load, load_light, pixels};
use crate::ping::Pings;
use crate::portraits::{self, Cut, Draft, Made, Portraits, Shape, shape_of};
use crate::preview;
use crate::report;
use crate::sharing::Trouble;
use crate::shortcuts::{Action, active, assign, listen};
use crate::stickers::{self, Sticker};
use crate::tray;
use crate::ui::call::{CallView, Side};
use crate::ui::camera::{CameraMessage, CameraPage, explain, quality};
use crate::ui::chat::{FIELD, HIDDEN, TO_FRIEND};
use crate::ui::crop;
use crate::ui::float::{self, Float, FloatMessage};
use crate::ui::frame::{self, FrameMessage};
use crate::ui::friends::FriendsMessage;
use crate::ui::home::Home;
use crate::ui::lobby::Lobby;
use crate::ui::menu::{Menu, Target};
use crate::ui::mosaic::SIZES;
use crate::ui::pip::Spot;
use crate::ui::preferences::{NatTest, Preferences, ServersTest, Tab};
use crate::ui::reach::{behind, walk};
use crate::ui::ring::Ring;
use crate::ui::safety::{self, Draft as ReportDraft, Safety, SafetyMessage};
use crate::ui::share::{self, Page, Share, ShareMessage, SoundChoice};
use crate::ui::shell::Mini;
use crate::ui::stage::{Face, Heard, Owner, StageMessage, Tile};
use crate::ui::theme::{self, Tone};
use crate::ui::toast;
use crate::ui::tray as ui_tray;
use crate::ui::widgets::shorten;

use crate::update::{self, ADOPT, Status};
use crate::watching::next_picture;

pub use games::GameMessage;
pub use gate::{Gate, GateMessage, PinForm, PinMessage, Shown, Step};
#[cfg(test)]
pub use guide::Guide;
pub use guide::GuideMessage;
pub use window_place::Seen;

pub mod alerts;
pub mod backup;
mod carry;
mod circle;
mod clips;
mod computers;
mod doors;
pub mod extra;
mod faces;
mod games;
mod gate;
mod guide;
mod hosting;
mod hubs;
mod leaving;
mod looks;
mod mood;
mod more;
mod overlay;
pub mod picker;
mod places;
mod profile;
mod rings;
mod shelf;
mod tunes;
mod voice;
mod window_place;

use voice::Seat;

pub use alerts::Told;
use alerts::{Lead, Topic};
pub use carry::{Carry, CarryMessage};
pub use circle::{to_friend, to_other};
pub use computers::Shown as Computers;
pub use doors::DoorMessage;
use faces::Faces;
pub use hosting::{Broken, Hosted, read_place};
#[cfg(test)]
pub use hubs::Guarding;
pub use hubs::{Editing, Going, HubDialog, HubMessage, HubPage, Hubs, Live as HubLive};
pub use leaving::{Leaving, passing, slot};
pub use mood::{mood_name, my_menu};
pub use more::{HOURS, MoreMessage, USES, Which, left as invite_left};
pub use overlay::OverlayMessage;
use picker::{Making, Picker, PickerMessage};
pub use profile::ProfileMessage;
pub use rings::Called;
pub use shelf::HUB;

/// Intervalo entre as consultas ao firewall, e quanto esperar a pessoa responder à pergunta.
const FIREWALL: Duration = Duration::from_secs(2);
const PATIENCE: Duration = Duration::from_secs(120);
/// Intervalo entre as olhadas nas salas salvas, e quantas. Cada uma é uma consulta ao
/// ponto de encontro, que tem uma cota por dia para todos.
const ROOMS: Duration = Duration::from_secs(5 * 60);
const MOST_ROOMS: usize = 15;

/// Com microfone aberto a tela acompanha a voz.
const TICK: Duration = Duration::from_millis(50);
/// Muda quando os termos de uso mudam, para a pessoa aceitar de novo.
const TERMS: u32 = 4;
/// Ritmo das imagens animadas do chat.
const FRAME: Duration = Duration::from_millis(33);
/// E o das fotos de perfil, que ficam à vista o tempo todo.
const PORTRAIT: Duration = Duration::from_millis(66);
/// Quanto tempo o botão mostra “Copiado”.
const COPIED: Duration = Duration::from_secs(2);
/// Quanto tempo uma novidade da chamada fica à vista.
const NEWS: Duration = Duration::from_secs(8);

/// Quanto tempo os controles da tela cheia ficam depois que o mouse para.
const CONTROLS: Duration = Duration::from_secs(2);

/// Aparelho no seletor. Sem `id` é o padrão do sistema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceChoice {
    pub id: Option<String>,
    pub name: String,
}

impl fmt::Display for DeviceChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

/// Onde a chamada em andamento aparece.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CallPlace {
    /// Ocupa a tela.
    #[default]
    Large,
    /// No canto, em cima do meu perfil.
    Small,
}

#[derive(Debug, Clone)]
pub enum Message {
    Nickname(String),
    /// A frase do perfil, enquanto se escreve.
    Phrase(String),
    Invite(String),
    Paste,
    Pasted(Option<String>),
    PrepareRoom,
    PrepareJoin,
    /// Volta à sala guardada nesta posição.
    Reopen(usize),
    /// Pergunta antes de esquecer uma sala, ou desiste.
    AskForget(Option<usize>),
    /// Troca o nome de uma sala minha: começa ou desiste, escreve e salva.
    AskRename(Option<usize>),
    SavedName(String),
    RenameSaved,
    Forget(usize),
    /// Põe a sala no topo, ou tira.
    Favorite(usize),
    /// Nome da sala: antes de criar, e o que o anfitrião está escrevendo.
    RoomName(String),
    RenameRoom,
    /// O dono quer ser o anfitrião de novo.
    ClaimRoom,
    DismissNotice,
    /// Clicou em um aviso: vai ao lugar de que ele fala.
    Lead(Lead),
    /// Mostra o registro da parte que falhou, ou só fecha o aviso.
    Fault(bool),
    /// Um aviso que continua valendo: a pessoa já sabe.
    Dismiss(Told),
    /// Usa a conta que está ao lado do programa, ou a esquece.
    OtherAccount(bool),
    /// Aceita ou não o convite deste amigo.
    AnswerCall(PublicKey, bool),
    /// Como apareço para os outros, e por quanto tempo.
    Mood(Mood),
    KeepMood(Option<u64>),
    /// Há quanto tempo ninguém mexe no computador.
    Idle(Option<Duration>),
    /// Chama os amigos online que já estiveram nesta sala.
    CallAll,
    /// Se o repasse deste servidor meu respondeu.
    Lends(String, bool),
    /// As salas salvas com gente agora.
    RoomsOpen(HashSet<String>),
    CheckNat,
    /// A janela foi minimizada ou escondida, ou voltou.
    Away(bool),
    /// Mostra o arquivo com o registro das conexões.
    ConnectionLog,
    NatChecked(Nat),
    Carry(CarryMessage),
    Hub(HubMessage),
    /// Emojis e stickers.
    Picker(PickerMessage),
    Profile(ProfileMessage),
    /// O mouse parou em alguém, ou saiu.
    Peek(Option<crate::ui::peek::Peek>),
    /// A foto da tela já desfocada, com o número do pedido.
    Frosted(u32, Option<Handle>),
    Back,
    /// Um botão lateral do mouse: verdadeiro para avançar.
    Go(bool),
    JoinMuted(bool),
    /// Guardar a sala que vou criar.
    KeepRoom(bool),
    /// Os outros podem abrir a minha sala sem mim.
    GuestsReopen(bool),
    Photo(PhotoMessage),
    Enter,
    Input(DeviceChoice),
    Output(DeviceChoice),
    MicVolume(u16),
    AutoGain(bool),
    EvenVoices(bool),
    CancelEcho(bool),
    ReduceNoise(bool),
    /// Em decibéis. `None` deixa tudo passar.
    Threshold(Option<i16>),
    OutputVolume(u16),
    Boost(bool),
    PersonVolume(PeerId, u16),
    /// Deixa de ouvir esta pessoa, ou volta.
    Silence(PeerId, bool),
    /// Abre as opções de uma tela ou pessoa, ou fecha.
    Menu(Option<Menu>),
    /// Escolheu uma das opções: elas fecham.
    Chosen(Box<Message>),
    ToggleMic,
    ToggleDeafen,
    CopyInvite,
    RenewInvite,
    /// Sai. A sala fica com os outros.
    Leave,
    /// Abre ou fecha o menu ao lado de Sair.
    LeaveMenu,
    AudioMenu,
    ShareMenu,
    /// Ctrl está apertado, ou não.
    Ctrl(bool),
    Previews(bool),
    /// Reduz o áudio total nesta porcentagem, sem silenciar. Zero volta ao normal.
    Reduce(u8),
    /// Pergunta antes de algo sem volta.
    Ask(Question),
    /// Desiste da pergunta.
    Never,
    /// Confirma a pergunta.
    Confirm,
    /// Abre ou fecha o painel ao lado.
    ToggleSide(Side),
    Chat(ChatMessage),
    /// O mesmo, na conversa com este amigo.
    Friend(PublicKey, ChatMessage),
    Friends(FriendsMessage),
    Safety(SafetyMessage),
    Unblock(PeerId),
    /// Prepara uma denúncia contra alguém desta sala.
    Report(PeerId),
    /// Um arquivo passa por cima da janela, ou saiu.
    Dragging(bool),
    /// Um arquivo foi solto na janela.
    Dropped(PathBuf),
    Approval(bool),
    Decide(PeerId, bool),
    /// O código desta pessoa foi conferido com ela, ou deixou de valer.
    Checked(PublicKey, bool),
    /// Entrar mesmo sem conhecer quem abriu a sala.
    Stranger(bool),
    MakeHost(PeerId),
    TestServers,
    /// Se cada um respondeu, na ordem da lista.
    ServersTested(Vec<bool>),
    /// O que o firewall do Windows diz deste programa agora.
    Firewall(Firewall),
    /// A pessoa quer permitir.
    AllowFirewall,
    OpenSettings,
    OpenProfile,
    OpenVoice,
    CloseSettings,
    Tab(Tab),
    PushToTalk(bool),
    /// Começa a escolher as teclas de uma ação, ou desiste.
    Record(Action),
    Recorded(Action, Option<Combo>),
    ClearShortcut(Action),
    /// Um atalho foi apertado ou solto, talvez com outro programa na frente.
    Shortcut(Action, bool),
    /// A nossa janela ganhou ou perdeu a vez.
    Focused(window::Id, bool),
    /// Onde uma janela está, e o tamanho dela.
    Moved(window::Id, Point),
    Resized(window::Id, Size),
    Float(FloatMessage),
    Overlay(OverlayMessage),
    /// Tab: vai ao próximo controle, ou ao anterior.
    Walk {
        back: bool,
    },
    Language(Language),
    Theme(ThemeChoice),
    SystemTheme(Mode),
    SoundsEnabled(bool),
    SoundsVolume(u8),
    TryCue(Cue),
    Persist,
    /// Muda e já grava, sem esperar soltar nada.
    Settle(Box<Message>),
    Guide(GuideMessage),
    Gate(GateMessage),
    Game(GameMessage),
    /// O que toca no Spotify, ou nada.
    Heard(tunes::Heard),
    /// Os amigos veem o que ouço.
    ShowMusic(bool),
    Pin(PinMessage),
    /// Volta à escolha do perfil.
    SwitchProfile,
    /// O que fechou terminou de sair da tela.
    Left(u32),
    /// A janela parou de mudar. `None`: hora de conferir.
    WindowSettled(Option<Seen>),
    Escape,
    PlaceCall(CallPlace),
    Tick,
    CloseWindow(window::Id),
    Share(ShareMessage),
    Camera(CameraMessage),
    Stage(StageMessage),
    Frame(FrameMessage),
    /// Pedido pelo ícone ao lado do relógio, ou por quem tentou abrir outra cópia.
    Tray(TrayEvent),
    CloseToTray(bool),
    /// Nos canais de voz da tela inicial, só quem é amigo.
    OnlyFriends(bool),
    /// Um clipe ficou pronto, com quem aparece nele, ou não deu.
    Clipped(PeerId, Option<PathBuf>),
    /// Mostra o último na pasta, ou fecha o aviso.
    ShowClip(bool),
    /// Desfoca as conversas recentes da tela inicial.
    BlurTalks(bool),
    /// Entrar sem a tela que vem antes, daqui para a frente.
    SkipLobby(bool),
    StartWithSystem(bool),
    /// Abre no navegador uma das nossas páginas.
    OpenPage(&'static str),
    AutoUpdate(bool),
    LookForUpdate,
    Updated(Status),
    /// De tempos em tempos, sem ninguém pedir: procura e já baixa.
    FollowUpdates,
    DownloadUpdate,
    InstallUpdate,
    /// Chegou uma imagem nova: basta redesenhar.
    Picture,
}

/// O que precisa de confirmação.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Question {
    EndRoom,
    Remove(PeerId),
    Block(PeerId),
}

/// O que a pessoa vai fazer depois de conferir o microfone.
/// A minha foto de perfil.
#[derive(Debug, Clone)]
pub enum PhotoMessage {
    Choose,
    ChooseBanner,
    Picked(PathBuf),
    /// Aberta, à espera do recorte.
    Opened(Option<Arc<Draft>>),
    Cut(Cut),
    Cancel,
    /// Fica com a parte escolhida.
    Use,
    /// Pronta para mandar, ou não deu.
    Made(Option<Made>),
    /// O formato e o contorno do sticker, e a amostra dele.
    Look(stickers::Look),
    Sample(Option<Handle>),
    /// O sticker está na coleção, ou não deu.
    Stuck(Option<PathBuf>),
    Remove,
    RemoveBanner,
    /// Um efeito pronto em volta da foto, ou nenhum.
    Effect(Option<Ready>),
    /// Um meu: escolher o arquivo, e pronto ou não.
    ChooseEffect,
    MadeEffect(Option<Made>),
    /// Salva o modelo para criar um, e diz se deu.
    Template,
    TemplateSaved(bool),
}

/// De quem é a imagem sendo escolhida e recortada.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ImageFor {
    Me,
    /// A larga, atrás da minha foto.
    Banner,
    Server(PublicKey),
    /// Uma larga, de um servidor ou de um canal dele.
    Sign(PublicKey, Sign),
    Sticker,
}

#[derive(Clone)]
enum Goal {
    Create,
    Join(Invite),
    Reopen(RoomKey, About),
}

/// Uma sala salva que alguém desconhecido abriu, e se entro nela assim mesmo.
struct Strange {
    goal: Goal,
    name: String,
    key: PublicKey,
}

/// Antes de entrar. Sair daqui solta o microfone e a câmera.
struct Waiting {
    goal: Arc<Goal>,
    engine: Engine,
    cameras: CameraPage,
    has_looked: bool,
    /// Vai entrar com a câmera. Nunca fica lembrado: ela só liga a pedido.
    wants_camera: bool,
    camera: Option<MyCamera>,
}

enum Stage {
    Home,
    Lobby(Box<Waiting>),
    Call(Box<Call>),
}

pub struct App {
    settings: Settings,
    /// `None` quando não há onde gravar.
    store: Option<Store>,
    not_saved: bool,
    language: Language,
    system_dark: bool,
    /// O Windows está com um tema de contraste.
    system_contrast: bool,
    stage: Stage,
    tab: Option<Tab>,
    invite: String,
    bad_invite: bool,
    notice: Option<String>,
    /// Avisos que a pessoa já fechou.
    told: Vec<Told>,
    rings: rings::Rings,
    /// Salas salvas com gente, pela chave, e a última vez que olhei.
    open_rooms: HashSet<String>,
    rooms_seen: Option<Instant>,
    nat: Option<NatTest>,
    carrying: Carry,
    hubs: Hubs,
    inputs: Vec<DeviceChoice>,
    outputs: Vec<DeviceChoice>,
    copied: Option<Instant>,
    /// Colei algo no campo de convite.
    pasted: Option<Instant>,
    question: Option<Question>,
    leave_menu: bool,
    /// Onde a chamada aparece.
    call_place: CallPlace,
    audio_menu: bool,
    share_menu: bool,
    ctrl: bool,
    /// Painel à vista ao lado do palco.
    side: Option<Side>,
    /// A conversa da sala. Enquanto algo de um amigo é tratado, a dele: ver `with_friend`.
    talk: Talk,
    /// De quem é a conversa em `talk`, se não for a da sala.
    talking: Option<Other>,
    circle: Circle,
    /// Por onde a pessoa passou, para voltar e avançar.
    trail: places::Trail,
    /// Fotos de perfil.
    portraits: Portraits,
    hub_faces: Faces,
    /// O canal de voz em que estou.
    voice: Option<Seat>,
    /// Fora do canal de voz por um instante, e já voltando.
    returning: Option<voice::Returning>,
    /// O meu servidor que pode levar uma sala, e se ele responde.
    lends: Option<(String, bool)>,
    bad_photo: bool,
    /// O que há no registro, enquanto a página está aberta.
    logs: Option<Vec<CallLog>>,
    /// Denúncia sendo preparada.
    report: Option<ReportDraft>,
    /// Quem está bloqueado, para mostrar.
    blocked: Vec<(PublicKey, String)>,
    /// Foto escolhida, e a parte dela que vai ficar.
    cropping: Option<(Arc<Draft>, Cut)>,
    /// De quem é o perfil aberto por cima da tela.
    profile: Option<PublicKey>,
    /// A tela de trás de um quadro, desfocada.
    frost: Option<Handle>,
    /// O quadro espera por ela para aparecer.
    is_frosting: bool,
    frosts: u32,
    /// Para que é a imagem sendo escolhida.
    image_for: ImageFor,
    /// A janela de emojis e stickers, e em que parte ela ficou da última vez.
    picker: Option<Picker>,
    last_page: picker::Page,
    /// A coleção, depois de aberta.
    stickers: Option<Vec<Sticker>>,
    /// Desde quando a janela dela está fechada.
    stickers_closed: Option<Instant>,
    making: Making,
    /// Os outros vão poder abrir a sala que estou criando ou abrindo.
    guests_open: bool,
    /// Um arquivo está sendo arrastado sobre a janela.
    dropping: bool,
    /// Novidade da chamada, como a troca de anfitrião.
    news: Option<(String, alerts::Since)>,
    /// O último trecho salvo, enquanto o aviso está na tela.
    clip: Option<PathBuf>,
    /// Pontos de encontro. Os testes usam outros.
    servers: Vec<String>,
    /// Quantos estão com o programa aberto, pelo servidor principal.
    online: Option<Online>,
    servers_test: Option<ServersTest>,
    firewall: Firewall,
    /// Vale acompanhar o firewall: a pessoa vai se ligar a alguém. Desde a última consulta.
    firewall_watch: Option<Instant>,
    /// Aberta para o Windows perguntar, e desde quando.
    firewall_ask: Option<(TcpListener, Instant)>,
    speaking: Vec<PeerId>,
    /// Quem está na chamada e eu silenciei, só para mim.
    silenced: Vec<PeerId>,
    cues: Option<Cues>,
    /// Escolhendo o que compartilhar.
    page: Option<Page>,
    /// Placas de vídeo do computador.
    cards: Vec<String>,
    tiles: Vec<Tile>,
    faces: Vec<Face>,
    /// Escolhendo a câmera.
    camera_page: Option<CameraPage>,
    focus: Option<Owner>,
    /// Em tela cheia, desde a última vez que o mouse andou.
    full_screen: Option<Instant>,
    maximized: bool,
    /// A janela principal. Só falta nos testes.
    main: Option<window::Id>,
    /// O que esta chamada não deixa dormir. Sem o segundo, o sistema não aceitou.
    awake: Option<(Awake, Option<Keeper>)>,
    /// Ícone ao lado do relógio. `None` onde não há esse lugar.
    tray: Option<Tray>,
    /// Abre junto com o computador.
    starts: bool,
    /// O menu dele, em uma janela própria.
    tray_window: Option<window::Id>,
    /// O que o menu dizia da última vez.
    tray_menu: TrayMenu,
    float: Option<window::Id>,
    overlay: overlay::Overlay,
    /// Onde a flutuante ficou.
    float_place: Option<(Point, Size)>,
    float_hovered: bool,
    /// O que ela mostra, quando há mais de uma imagem.
    float_shows: Option<Owner>,
    /// Opções abertas de uma tela ou pessoa.
    menu: Option<Menu>,
    /// Lugar e tamanho que a pessoa deu ao que está no palco.
    order: Vec<Owner>,
    sizes: HashMap<Owner, f32>,
    /// Volume do som de cada tela, em porcentagem. Só os que mudaram.
    screen_volumes: HashMap<PeerId, u16>,
    /// As telas que ouço sem som.
    hushed_screens: HashSet<PeerId>,
    /// O quadro pequeno: onde está, e de quem é a tela.
    pip_spot: Spot,
    pip_shows: Option<Owner>,
    /// A nossa janela está na frente.
    /// Minimizada ou na bandeja.
    away: bool,
    focused: bool,
    /// Chegou mensagem com outro programa na frente.
    is_calling: bool,
    /// Escolhendo as teclas desta ação. O sinal cancela a espera.
    recording: Option<(Action, Arc<AtomicBool>)>,
    /// A ação que perdeu o atalho para outra.
    robbed: Option<Action>,
    /// Sala guardada que a pessoa talvez queira esquecer.
    forgetting: Option<usize>,
    computers: computers::Computers,
    /// Computador que a pessoa talvez queira desvincular.
    unlinking: Option<PublicKey>,
    /// A lista que passa a valer quando o arquivo dela for salvo.
    new_links: Option<nekoyobu_storage::Links>,
    /// Sala com o nome sendo trocado, e o que já foi escrito.
    renaming: Option<(usize, String)>,
    /// A sala desta chamada em `settings.rooms`, pela chave.
    saved_as: Option<String>,
    /// Quem esta pessoa é para as outras.
    identity: Option<Arc<Identity>>,
    /// O segredo dela, com que entro nos servidores de grupo.
    seed: Option<[u8; 32]>,
    /// O que só este computador tem, para os servidores o reconhecerem.
    device: String,
    /// O código dela, para comparar em voz alta.
    code: Option<String>,
    room_name: String,
    /// Quem já provou quem é nesta chamada.
    met: HashSet<PeerId>,
    pings: Pings,
    /// Destes, os que usam o nome de outra pessoa conhecida.
    doubted: HashSet<PeerId>,
    /// Conhecidas só nesta chamada, ou que ainda não provaram quem são.
    newcomers: HashSet<PeerId>,
    unproven: HashSet<PeerId>,
    /// A sala salva em que entrei, para tentar de novo.
    went: Option<Goal>,
    /// Quem abriu uma sala salva, e que não conheço.
    strange: Option<Strange>,
    /// Os que aceitei assim mesmo, desde que o programa abriu.
    vouched: Vec<PublicKey>,
    /// O convite foi copiado: a sala vale ser guardada mesmo vazia.
    invited: bool,
    /// Fui eu que criei a sala agora, e pedi para guardá-la.
    created: bool,
    /// Saindo da sala só para trocar de versão.
    updating: bool,
    update: Status,
    /// Baixar assim que achar, sem a pessoa pedir.
    downloads: bool,
    /// Alguém na sala tem outra versão: vale procurar já.
    outdated: bool,
    /// Ainda sem apelido gravado.
    /// Os primeiros passos, ou a pergunta do nome antes de entrar em algum lugar.
    guide: Option<guide::Guide>,
    /// Falta escolher quem vai usar o programa.
    gate: Option<Gate>,
    /// Todas as conversas salvas, por cima de Privacidade.
    shows_calls: bool,
    games: games::Games,
    tunes: tunes::Tunes,
    /// A miniatura de alguém, ao lado de onde o mouse parou.
    peek: Option<crate::ui::peek::Peek>,
    moods: mood::Moods,
    looks: looks::Looks,
    leaving: Leaving,
    /// Esta vez em que alguém entrou no perfil: um nome sorteado, quando, e quantas vezes insisti em
    /// ser quem atende os amigos.
    session: String,
    entered: Instant,
    claims: u8,
    /// Pôr, trocar ou tirar o PIN.
    pin_form: Option<PinForm>,
    /// A janela mudou, e o novo tamanho ainda vai ser salvo.
    window_moved: Option<Instant>,
    /// O nome de outra conta, ao lado deste programa.
    other_account: Option<String>,
}

/// Quem assiste à tela desta pessoa. Se o programa dela ainda não conta, pelo menos eu sei de mim.
fn watching(person: &Person, by_me: bool) -> Vec<Option<PeerId>> {
    let mut all = person.watchers.clone();
    all.retain(Option::is_some);
    if by_me {
        all.insert(0, None);
    }
    all
}

impl App {
    pub fn open() -> (Self, Task<Message>) {
        nekoyobu_window::follow_folder();
        // Aberto pelo sistema, só o ícone aparece. Sem lugar para ele, a janela é a única porta.
        let is_hidden = std::env::args().skip(1).any(|word| word == nekoyobu_window::HIDDEN);
        let (settings, store, gate) = gate::arrive(is_hidden);
        let cues = Cues::open(settings.audio.output.clone(), settings.sounds.volume);
        cues.set_jingles(settings.sounds.group);
        let language = settings.interface.language.as_deref().and_then(Language::from_locale);
        let tray = tray::open(language.unwrap_or_else(Language::detect).texts());
        let visible = !(is_hidden && tray.is_some());
        let (main, opening) = window::open(window::Settings {
            visible,
            ..window_settings(settings.interface.window)
        });
        let start = [
            opening.map(|_| Message::Frame(FrameMessage::Resized)),
            system::theme().map(Message::SystemTheme),
            if settings.interface.auto_update {
                Task::done(Message::FollowUpdates)
            } else {
                Task::none()
            },
        ];
        let mut app = Self::new(settings, store, Some(cues));
        app.gate = gate;
        app.main = Some(main);
        app.tray = tray;
        app.focused = visible;
        app.away = !visible;
        app.portraits.is_still = !visible;
        let start = Task::batch(start);
        if app.gate.is_some() {
            return (app, start);
        }
        let begun = app.begin_profile();
        (app, Task::batch([start, begun]))
    }

    /// O que acontece quando alguém entra, no começo ou trocando de perfil.
    fn begin_profile(&mut self) -> Task<Message> {
        self.other_account = self.look_beside();
        crash::speak(self.language);
        if self.settings.interface.terms >= TERMS {
            self.begin_guide();
        }
        self.talk.journal = Journal::open(self.servers.clone());
        if let Some(path) = self.connection_log() {
            let when = nekoyobu_window::local_moment(now()).map_or_else(String::new, |it| {
                format!("{:02}/{:02}/{} {:02}:{:02}", it.day, it.month, it.year, it.hour, it.minute)
            });
            trace_to(&path, &format!("Nekoyobu {} aberto em {when}", update::version()));
        }
        let back = self.resume();
        let past = self.recall();
        let name = self.focus_name();
        Task::batch([back.chain(name), past])
    }

    fn new(settings: Settings, store: Option<Store>, cues: Option<Cues>) -> Self {
        let (identity, seed) = identity(store.as_ref()).unzip();
        let identity = identity.map(Arc::new);
        let account = identity.as_ref().map(|it| it.key());
        let computers = computers::Computers::load(store.as_ref(), account);
        let device = store.as_ref().and_then(Store::device).or_else(|| {
            // Sem onde guardar, vale só até fechar.
            let seed = nekoyobu_hub::Key::random_seed().ok()?;
            Some(nekoyobu_hub::sha256(&seed))
        });
        let device = device.unwrap_or_default();
        let people_blocked = blocked(&settings.people);
        let mut portraits = Portraits::default();
        let motion = store.as_ref().and_then(Store::motion).map(Into::into);
        portraits.set(None, store.as_ref().and_then(Store::photo).map(Into::into), motion);
        let (still, motion) = store.as_ref().map(Store::banner).unwrap_or_default();
        let banner = Look { still: still.map(Into::into), motion: motion.map(Into::into) };
        portraits.set_banner(None, banner);
        let (still, motion) = store.as_ref().map(Store::effect).unwrap_or_default();
        let effect = Look { still: still.map(Into::into), motion: motion.map(Into::into) };
        portraits.set_effect(None, effect);
        let chosen = settings.interface.language.as_deref().and_then(Language::from_locale);
        Self {
            language: chosen.unwrap_or_else(Language::detect),
            guide: None,
            gate: None,
            shows_calls: false,
            games: games::Games::default(),
            tunes: tunes::Tunes::default(),
            peek: None,
            moods: mood::Moods::default(),
            looks: looks::Looks::default(),
            leaving: Leaving::default(),
            session: nekoyobu_hub::Key::random_seed()
                .map(|seed| nekoyobu_hub::sha256(&seed)[..32].to_owned())
                .unwrap_or_default(),
            entered: Instant::now(),
            claims: 0,
            pin_form: None,
            window_moved: None,
            other_account: None,
            settings,
            store,
            not_saved: false,
            system_dark: true,
            system_contrast: nekoyobu_window::wants_contrast(),
            stage: Stage::Home,
            tab: None,
            invite: String::new(),
            bad_invite: false,
            notice: None,
            told: Vec::new(),
            rings: rings::Rings::default(),
            open_rooms: HashSet::new(),
            rooms_seen: None,
            nat: None,
            carrying: Carry::default(),
            hubs: Hubs::default(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            copied: None,
            pasted: None,
            question: None,
            leave_menu: false,
            call_place: CallPlace::Large,
            audio_menu: false,
            share_menu: false,
            ctrl: false,
            side: None,
            talk: Talk::default(),
            talking: None,
            circle: Circle::default(),
            trail: places::Trail::default(),
            portraits,
            hub_faces: Faces::default(),
            voice: None,
            returning: None,
            lends: None,
            bad_photo: false,
            logs: None,
            report: None,
            blocked: people_blocked,
            cropping: None,
            image_for: ImageFor::Me,
            picker: None,
            last_page: picker::Page::default(),
            stickers: None,
            stickers_closed: None,
            making: Making::default(),
            profile: None,
            frost: None,
            is_frosting: false,
            frosts: 0,
            guests_open: false,
            dropping: false,
            news: None,
            clip: None,
            servers: MEETING_POINTS.map(str::to_owned).to_vec(),
            online: None,
            servers_test: None,
            firewall: Firewall::default(),
            firewall_watch: None,
            firewall_ask: None,
            speaking: Vec::new(),
            silenced: Vec::new(),
            cues,
            page: None,
            cards: Vec::new(),
            tiles: Vec::new(),
            faces: Vec::new(),
            camera_page: None,
            focus: None,
            full_screen: None,
            maximized: false,
            main: None,
            awake: None,
            tray: None,
            starts: false,
            tray_window: None,
            tray_menu: TrayMenu::new(),
            float: None,
            overlay: overlay::Overlay::default(),
            float_place: None,
            float_hovered: false,
            float_shows: None,
            menu: None,
            order: Vec::new(),
            sizes: HashMap::new(),
            screen_volumes: HashMap::new(),
            hushed_screens: HashSet::new(),
            pip_spot: Spot::default(),
            pip_shows: None,
            away: false,
            focused: true,
            is_calling: false,
            recording: None,
            robbed: None,
            forgetting: None,
            computers,
            unlinking: None,
            new_links: None,
            renaming: None,
            saved_as: None,
            code: identity.as_ref().map(|identity| code(identity.key())),
            identity,
            seed,
            device,
            room_name: String::new(),
            met: HashSet::new(),
            pings: Pings::default(),
            doubted: HashSet::new(),
            newcomers: HashSet::new(),
            unproven: HashSet::new(),
            went: None,
            strange: None,
            vouched: Vec::new(),
            invited: false,
            created: false,
            updating: false,
            update: Status::default(),
            downloads: true,
            outdated: false,
        }
    }

    const fn t(&self) -> &'static Texts {
        self.language.texts()
    }

    pub fn title(&self, _: window::Id) -> String {
        match &self.stage {
            Stage::Call(call) if !call.snapshot.room.is_empty() => {
                format!("{} · Nekoyobu", call.snapshot.room)
            }
            _ => "Nekoyobu".to_owned(),
        }
    }

    const fn tone(&self) -> Tone {
        match self.settings.interface.theme {
            ThemeChoice::Dark => Tone::Dark,
            ThemeChoice::Light => Tone::Light,
            ThemeChoice::Oled => Tone::Oled,
            ThemeChoice::Contrast => Tone::Contrast,
            ThemeChoice::System if self.system_contrast => Tone::Contrast,
            ThemeChoice::System if self.system_dark => Tone::Dark,
            ThemeChoice::System => Tone::Light,
        }
    }

    pub fn theme(&self, _: window::Id) -> Theme {
        theme::new(self.tone())
    }

    /// Como [`Self::update`], e ao trocar de tela o teclado recomeça do início.
    pub fn handle(&mut self, message: Message) -> Task<Message> {
        let screen = |app: &Self| {
            (std::mem::discriminant(&app.stage), app.tab.is_some(), app.page.is_some())
        };
        let before = screen(self);
        crash::step(&message);
        // Voltar e avançar cuidam do próprio caminho.
        let is_step = !matches!(message, Message::Go(_));
        let (place, was_in_call) = (self.place(), matches!(self.stage, Stage::Call(_)));
        let had = self.has_dialog();
        // Os quadros de um vídeo chegam a toda hora, e não abrem nem fecham nada.
        let above = (!matches!(message, Message::Picture)).then(|| self.shown_above());
        let task = self.update(message);
        let leaving = above.map_or_else(Task::none, |above| self.follow_leaving(above));
        let mut task = Task::batch([task, leaving, self.follow_frost(had)]);
        if is_step {
            self.track(place, was_in_call);
        }
        self.follow_tray();
        // A flutuante só existe durante a chamada.
        if !matches!(self.stage, Stage::Call(_))
            && let Some(float) = self.float.take()
        {
            task = Task::batch([task, window::close(float)]);
        }
        if !matches!(self.stage, Stage::Call(_)) && self.overlay.window.is_some() {
            task = Task::batch([task, self.overlay.close()]);
        }
        if before == screen(self) {
            return task;
        }
        iced::advanced::widget::operate(unfocus()).chain(task)
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        if self.gate.is_some() && !Self::passes_gate(&message) {
            return Task::none();
        }
        if self.needs_name(&message) {
            return self.ask_name(message);
        }
        match message {
            Message::Nickname(name) => self.settings.interface.nickname = name,
            Message::Phrase(text) => self.write_phrase(text),
            Message::Invite(text) => (self.invite, self.bad_invite) = (text, false),
            Message::Paste => return clipboard::read().map(Message::Pasted),
            Message::Pasted(text) => {
                if let Some(text) = text {
                    self.invite = text.trim().to_owned();
                    self.bad_invite = self.invite.parse::<Invite>().is_err();
                    self.pasted = Some(Instant::now());
                }
            }
            Message::PrepareRoom => self.begin(Goal::Create),
            Message::PlaceCall(place) => self.place_call(place),
            Message::PrepareJoin => match self.invite.parse() {
                Ok(invite) if self.is_here(&invite) => self.place_call(CallPlace::Large),
                Ok(invite) => {
                    // De uma sala guardada, o mesmo convite serve também para abri-la.
                    let goal = self.saved_goal(&invite).unwrap_or(Goal::Join(invite));
                    self.begin(goal);
                }
                Err(()) => self.bad_invite = true,
            },
            Message::Reopen(index) => {
                let room = self.settings.rooms.get(index);
                let invite = room.and_then(|room| room.key.split_whitespace().next()?.parse().ok());
                if invite.is_some_and(|invite: Invite| self.is_here(&invite)) {
                    self.place_call(CallPlace::Large);
                } else if let Some(goal) = self.settings.rooms.get(index).and_then(reopening) {
                    self.begin(goal);
                }
            }
            Message::AskForget(index) => (self.forgetting, self.renaming) = (index, None),
            Message::AskRename(index) => {
                self.forgetting = None;
                // Só quem criou a sala dá nome a ela.
                let room = index.and_then(|index| self.settings.rooms.get(index));
                let room = room.filter(|room| {
                    self.is_mine(room.owner.as_ref().and_then(|owner| owner.parse().ok()))
                });
                self.renaming = index.zip(room.map(|room| room.name.clone()));
            }
            Message::SavedName(name) => {
                if let Some((_, now)) = &mut self.renaming {
                    *now = name;
                }
            }
            Message::RenameSaved => {
                if let Some((index, name)) = self.renaming.take()
                    && let Some(room) = self.settings.rooms.get_mut(index)
                {
                    let name = clean_name(&name);
                    // Vazio, fica o que estava.
                    if !name.is_empty() && name != room.name {
                        room.name = name;
                        self.persist();
                    }
                }
            }
            Message::Forget(index) => {
                (self.forgetting, self.renaming) = (None, None);
                if index < self.settings.rooms.len() {
                    self.settings.rooms.remove(index);
                    self.persist();
                }
            }
            Message::Favorite(index) => {
                if let Some(room) = self.settings.rooms.get_mut(index) {
                    room.favorite = !room.favorite;
                    self.settings.sort_rooms();
                    (self.forgetting, self.renaming) = (None, None);
                    self.persist();
                }
            }
            Message::RoomName(name) => self.room_name = name,
            Message::RenameRoom => {
                let name = clean_name(&self.room_name);
                if !name.is_empty() {
                    self.with_room(|room| room.rename(&name));
                    self.room_name = name;
                }
            }
            Message::ClaimRoom => self.with_room(nekoyobu_network::Room::claim),
            Message::Lead(lead) => return self.follow_lead(lead),
            Message::DismissNotice => (self.notice, self.news) = (None, None),
            Message::Fault(see) => {
                crash::seen();
                if see {
                    crash::show(true);
                }
            }
            Message::Dismiss(told) => self.told.push(told),
            Message::AnswerCall(key, yes) => return self.answer_call(key, yes),
            Message::Mood(mood) => self.set_mood(mood),
            Message::KeepMood(time) => self.keep_mood(time),
            Message::Idle(idle) => self.heard_idle(idle),
            Message::CallAll => self.call_all(),
            Message::Lends(server, works) => self.lends = Some((server, works)),
            Message::RoomsOpen(open) => self.open_rooms = open,
            Message::ConnectionLog => {
                if let Some(path) = self.connection_log() {
                    nekoyobu_window::reveal(&path);
                }
            }
            Message::CheckNat => {
                self.nat = Some(NatTest::Running);
                return in_background(check_nat)
                    .and_then(|nat| Task::done(Message::NatChecked(nat)));
            }
            Message::Carry(message) => return self.carry(message),
            Message::Hub(message) => return self.hub(message),
            Message::Profile(message) => return self.profile(message),
            Message::Peek(peek) => self.peek(peek),
            Message::Frosted(number, frost) => {
                self.frosted(number, frost);
                return self.focus_name();
            }
            Message::Guide(message) => return self.guide(message),
            Message::Gate(message) => return self.gate(message),
            Message::Game(message) => return self.game(message),
            Message::Heard(heard) => self.heard_tune(heard),
            Message::ShowMusic(on) => self.show_music(on),
            Message::Pin(message) => return self.pin(message),
            Message::SwitchProfile => return self.leave_profile(),
            Message::Left(number) => self.has_left(number),
            Message::WindowSettled(last) => return self.window_settled(last),
            Message::NatChecked(nat) => self.nat = Some(NatTest::Done(nat)),
            Message::Back => self.stage = Stage::Home,
            Message::Go(forward) => return self.go(forward),
            Message::KeepRoom(on) => {
                self.settings.interface.keep_rooms = on;
                self.persist();
            }
            Message::GuestsReopen(on) => {
                self.guests_open = on;
                // A escolha de uma sala guardada é só dela.
                if matches!(&self.stage, Stage::Lobby(it) if matches!(*it.goal, Goal::Create)) {
                    self.settings.interface.guests_reopen = on;
                    self.persist();
                }
            }
            Message::Photo(message) => {
                match message {
                    PhotoMessage::Choose => self.image_for = ImageFor::Me,
                    PhotoMessage::ChooseBanner => self.image_for = ImageFor::Banner,
                    _ => {}
                }
                return self.photo(message);
            }
            Message::JoinMuted(muted) => {
                self.settings.audio.join_muted = muted;
                self.persist();
            }
            Message::Enter => self.enter(),
            Message::Input(choice) => {
                if let Some(engine) = self.engine() {
                    engine.choose_input(choice.id.clone());
                }
                self.settings.audio.input = choice.id;
                self.persist();
            }
            Message::Output(choice) => {
                if let Some(engine) = self.engine() {
                    engine.choose_output(choice.id.clone());
                }
                if let Some(cues) = &self.cues {
                    cues.choose_output(choice.id.clone());
                }
                if let Some(showing) = &self.talk.showing {
                    showing.choose_output(choice.id.clone());
                }
                self.settings.audio.output = choice.id;
                self.persist();
            }
            Message::MicVolume(volume) => {
                self.settings.audio.input_volume = volume;
                self.apply_audio();
            }
            Message::AutoGain(on) => {
                self.settings.audio.auto_gain = on;
                self.apply_audio();
                self.persist();
            }
            Message::EvenVoices(on) => {
                self.settings.audio.even_voices = on;
                self.apply_audio();
                self.persist();
            }
            Message::OpenPage(page) => nekoyobu_window::open_page(page),
            Message::CancelEcho(on) => {
                self.settings.audio.cancel_echo = on;
                self.apply_audio();
                self.persist();
            }
            Message::ReduceNoise(on) => {
                self.settings.audio.reduce_noise = on;
                self.apply_audio();
                self.persist();
            }
            Message::Threshold(limit) => {
                // Ligar e desligar grava já. Arrastar, só ao soltar.
                let is_moving = limit.is_some() && self.settings.audio.threshold.is_some();
                self.settings.audio.threshold = limit;
                self.apply_audio();
                if !is_moving {
                    self.persist();
                }
            }
            Message::OutputVolume(volume) => {
                self.settings.audio.output_volume = volume;
                self.apply_audio();
            }
            Message::Boost(on) => {
                self.settings.audio.set_boost(on);
                let limit = self.settings.audio.limit();
                if let Stage::Call(call) = &self.stage {
                    for (id, percent) in &mut self.screen_volumes {
                        *percent = (*percent).min(limit);
                        if !self.hushed_screens.contains(id) {
                            call.screen_volume(*id).set_percent(*percent);
                        }
                    }
                }
                self.apply_audio();
                self.persist();
            }
            Message::Silence(id, on) => {
                if let Stage::Call(call) = &self.stage
                    && let Some(person) = call.snapshot.people.iter().find(|p| p.id == id)
                {
                    let Settings { people, audio, .. } = &mut self.settings;
                    silence(people, audio, person, on);
                    call.set_voice_volume(id, volume_of(people, audio, person));
                    self.persist();
                }
            }
            Message::PersonVolume(id, volume) => {
                if let Stage::Call(call) = &self.stage
                    && let Some(person) = call.snapshot.people.iter().find(|p| p.id == id)
                {
                    let Settings { people, audio, .. } = &mut self.settings;
                    set_volume_of(people, audio, person, volume);
                    call.set_voice_volume(id, volume);
                }
            }
            Message::Menu(Some(Menu { target: Target::Emoji(wish), at })) => {
                return self.open_picker(wish, at);
            }
            Message::Menu(menu) => (self.menu, self.peek) = (menu, None),
            Message::Picker(message) => return self.pick(message),
            Message::Chosen(message) => {
                self.menu = None;
                return self.update(*message);
            }
            Message::ToggleMic => {
                if let Stage::Call(call) = &mut self.stage
                    && let Some(change) = call.toggle_mic()
                {
                    self.play(cue_of(change));
                } else if !matches!(self.stage, Stage::Call(_)) {
                    let mut mute = self.my_mute();
                    if let Some(change) = mute.toggle_mic() {
                        self.settings.audio.join_muted = mute.chose_silence();
                        self.play(cue_of(change));
                        self.persist();
                    }
                }
            }
            Message::ToggleDeafen => {
                if let Stage::Call(call) = &mut self.stage {
                    let change = call.toggle_deafen();
                    self.play(cue_of(change));
                } else {
                    let mut mute = self.my_mute();
                    let change = mute.toggle_deafen();
                    self.settings.audio.join_deafened = mute.is_deafened();
                    self.play(cue_of(change));
                    self.persist();
                }
            }
            Message::CopyInvite => {
                if let Stage::Call(call) = &self.stage
                    && let Some(invite) = &call.snapshot.invite
                {
                    self.copied = Some(Instant::now());
                    self.invited = true;
                    return clipboard::write(invite.to_string());
                }
            }
            Message::RenewInvite => {
                if let Stage::Call(call) = &self.stage {
                    call.room().renew_invite();
                    self.copied = None;
                }
            }
            Message::Leave => {
                self.play(Cue::CallLeaveSelf);
                self.close_call(false);
            }
            Message::LeaveMenu => self.leave_menu = !self.leave_menu,
            Message::Ctrl(on) => self.ctrl = on,
            Message::Previews(on) => {
                self.settings.interface.link_previews = on;
                self.persist();
            }
            Message::SkipLobby(on) => {
                self.settings.interface.skip_lobby = on;
                self.persist();
            }
            Message::Clipped(of, path) => self.clipped(of, path),
            Message::ShowClip(shows) => {
                if let Some(path) = self.clip.take().filter(|_| shows) {
                    nekoyobu_window::reveal(&path);
                }
            }
            Message::OnlyFriends(on) => {
                self.settings.interface.only_friends = on;
                self.persist();
            }
            Message::BlurTalks(on) => {
                self.settings.interface.blur_talks = on;
                self.persist();
            }
            Message::AudioMenu => self.audio_menu = !self.audio_menu,
            Message::ShareMenu => self.share_menu = !self.share_menu,
            Message::Reduce(cut) => {
                self.audio_menu = false;
                if let Stage::Call(call) = &mut self.stage {
                    call.reduce(cut);
                }
            }
            Message::Ask(question) => {
                self.leave_menu = false;
                self.question = Some(question);
            }
            Message::Never => self.question = None,
            Message::Confirm => match self.question.take() {
                Some(Question::EndRoom) => {
                    self.play(Cue::CallEnded);
                    self.close_call(true);
                }
                Some(Question::Remove(id)) => self.with_room(|room| room.remove(id)),
                Some(Question::Block(id)) => self.block(id, true),
                None => {}
            },
            Message::ToggleSide(side) => {
                self.side = Some(side).filter(|side| self.side != Some(*side));
                if self.side == Some(Side::People)
                    && let Stage::Call(call) = &self.stage
                {
                    self.room_name.clone_from(&call.snapshot.room);
                }
                if self.side == Some(Side::Chat) {
                    self.talk.chat.read();
                    self.open_voice_chat();
                    return operation::focus(FIELD);
                }
            }
            // Colar vale para a conversa que está à vista.
            Message::Chat(message @ ChatMessage::Paste) => {
                return match self.visible_other() {
                    Some(other) => self.write_to(other, message),
                    None => self.write(message),
                };
            }
            Message::Chat(message) => return self.write(message),
            Message::Friend(key, message) => return self.write_to(Other::Friend(key), message),
            Message::Friends(message) => return self.friends(message),
            Message::Safety(message) => return self.safety(message),
            Message::Unblock(id) => self.block(id, false),
            Message::Report(id) => {
                let about = self.talk.journal.who(id).cloned();
                return self.safety(SafetyMessage::Report(self.talk.journal.call, about));
            }
            Message::Dragging(on) => self.dropping = on,
            Message::Dropped(path) => {
                self.dropping = false;
                let picked = ChatMessage::Picked(vec![path]);
                return match self.visible_other() {
                    Some(other) => self.write_to(other, picked),
                    None if !self.is_call_large() => Task::none(),
                    None => self.write(picked),
                };
            }
            Message::Approval(on) => {
                self.settings.interface.approval = on;
                self.with_room(|room| room.set_approval(on));
                self.persist();
            }
            Message::Checked(key, on) => {
                set_checked(&mut self.settings.people, key, on);
                self.persist();
            }
            Message::Stranger(yes) => {
                if let Some(strange) = self.strange.take().filter(|_| yes) {
                    self.vouched.push(strange.key);
                    self.begin(strange.goal);
                    self.enter();
                }
            }
            Message::Decide(id, yes) => self.with_room(|room| room.decide(id, yes)),
            Message::MakeHost(id) => self.with_room(|room| room.make_host(id)),
            Message::TestServers => {
                self.servers_test = Some(ServersTest::Running);
                let servers = self.servers.clone();
                // Pode levar alguns segundos: roda fora da tela.
                return in_background(move || {
                    servers.iter().map(|server| check_meeting(server)).collect::<Vec<_>>()
                })
                .and_then(|works| Task::done(Message::ServersTested(works)));
            }
            Message::Firewall(state) => self.hear_firewall(state),
            Message::AllowFirewall => {
                if self.firewall == Firewall::Blocked {
                    nekoyobu_window::open_firewall();
                } else {
                    self.firewall_ask = None;
                    self.ask_firewall();
                }
                self.watch_firewall();
                return self.follow_firewall();
            }
            Message::ServersTested(works) => self.servers_test = Some(ServersTest::Done(works)),
            // No meio da chamada, o que se procura é o microfone.
            Message::OpenSettings if matches!(self.stage, Stage::Call(_)) => {
                self.open_settings(Tab::Voice);
            }
            Message::OpenSettings => self.open_settings(Tab::ALL[0]),
            Message::OpenVoice => self.open_settings(Tab::Voice),
            Message::OpenProfile => {
                self.close_profile();
                self.open_settings(Tab::Profile);
            }
            Message::CloseSettings => self.close_settings(),
            Message::Tab(tab) => {
                self.stop_recording();
                self.tab = Some(tab);
                if tab == Tab::Connection {
                    self.watch_firewall();
                    return self.follow_firewall();
                }
                if tab == Tab::Privacy {
                    return self.read_record();
                }
            }
            Message::PushToTalk(on) => {
                self.settings.shortcuts.push_to_talk = on;
                if let Stage::Call(call) = &mut self.stage {
                    call.set_push_to_talk(on);
                }
                self.persist();
            }
            Message::Record(action) => {
                let again = self.recording.as_ref().is_some_and(|(current, _)| *current == action);
                self.stop_recording();
                if again {
                    return Task::none();
                }
                let cancelled = Arc::new(AtomicBool::new(false));
                self.recording = Some((action, cancelled.clone()));
                return in_background(move || {
                    let combo = nekoyobu_hotkeys::record(&cancelled);
                    (!cancelled.load(Ordering::Relaxed)).then_some(combo)
                })
                .and_then(|answer| answer.map_or_else(Task::none, Task::done))
                .map(move |combo| Message::Recorded(action, combo));
            }
            Message::Recorded(action, combo) => {
                self.recording = None;
                if combo.is_some() {
                    self.robbed = assign(&mut self.settings.shortcuts, action, combo);
                    self.persist();
                }
            }
            Message::ClearShortcut(action) => {
                self.stop_recording();
                assign(&mut self.settings.shortcuts, action, None);
                self.persist();
            }
            Message::Shortcut(action, on) => return self.shortcut(action, on),
            Message::Float(message) => return self.move_float(message),
            Message::Overlay(message) => self.change_overlay(message),
            Message::Moved(id, point) => {
                if self.float == Some(id) {
                    let size = self.float_place.map_or(float::USUAL, |(_, size)| size);
                    self.float_place = Some((point, size));
                }
                if self.main == Some(id) {
                    return self.window_changed();
                }
            }
            Message::Resized(id, size) => {
                if self.float == Some(id)
                    && let Some(place) = &mut self.float_place
                {
                    place.1 = size;
                }
                if self.main == Some(id) {
                    let away = window::is_minimized(id)
                        .map(|is_minimized| Message::Away(is_minimized.unwrap_or(false)));
                    return Task::batch([away, self.window_changed()]);
                }
            }
            Message::Away(away) => self.away = away,
            // Clicar em qualquer outro lugar fecha o menu.
            Message::Focused(id, false) if self.tray_window == Some(id) => {
                return self.close_tray_menu();
            }
            Message::Focused(id, on) => {
                if self.main == Some(id) {
                    self.focused = on;
                    self.portraits.is_still = !on;
                    self.portraits.follow_focus(Instant::now());
                    if let Some(tray) = self.tray.as_ref().filter(|_| on) {
                        tray.set_news(false);
                    }
                }
                self.system_contrast = nekoyobu_window::wants_contrast();
            }
            Message::Walk { back } => {
                if self.recording.is_some() {
                    return Task::none();
                }
                // Em tela cheia, os controles aparecem para serem alcançados.
                if self.full_screen.is_some() {
                    self.full_screen = Some(Instant::now());
                }
                return iced::advanced::widget::operate(walk(back));
            }
            Message::Language(language) => {
                crash::speak(language);
                self.language = language;
                self.settings.interface.language = Some(language.code().to_owned());
                self.list_devices();
                self.persist();
            }
            Message::Theme(theme) => {
                self.settings.interface.theme = theme;
                self.persist();
            }
            Message::SystemTheme(mode) => self.system_dark = mode != Mode::Light,
            Message::SoundsEnabled(on) => {
                self.settings.sounds.enabled = on;
                self.persist();
            }
            Message::SoundsVolume(volume) => {
                self.settings.sounds.volume = volume;
                if let Some(cues) = &self.cues {
                    cues.set_volume(volume);
                }
            }
            Message::TryCue(cue) => {
                if let Some(cues) = &mut self.cues {
                    cues.play(cue);
                }
            }
            Message::Settle(message) => {
                let task = self.update(*message);
                self.persist();
                return task;
            }
            Message::Persist => self.persist(),
            Message::Escape => return self.escape(),
            Message::Tick => return self.tick(),
            Message::Share(message) => {
                self.share_menu = false;
                return self.share(message);
            }
            Message::Camera(message) => return self.camera(message),
            Message::Stage(message) => return self.stage(message),
            Message::Frame(message) => return self.frame(message),
            Message::AutoUpdate(on) => {
                self.settings.interface.auto_update = on;
                self.persist();
                if on {
                    self.downloads = true;
                    return self.look_for_update();
                }
            }
            Message::FollowUpdates => {
                self.downloads = true;
                return self.look_for_update();
            }
            // Quem pediu decide se baixa.
            Message::LookForUpdate => {
                self.downloads = false;
                return self.look_for_update();
            }
            Message::Updated(status) => {
                self.update = status;
                if self.downloads && matches!(self.update, Status::Found(_)) {
                    return self.download_update();
                }
            }
            Message::DownloadUpdate => return self.download_update(),
            Message::InstallUpdate => {
                self.persist();
                let ready = update::updater().filter(|updater| updater.ready().is_some());
                let Some(updater) = ready else {
                    self.update = Status::NotInstalled;
                    return Task::none();
                };
                // Sai da sala agora, e a versão nova volta a ela.
                self.step_out();
                self.circle.close().into_iter().for_each(|thread| _ = thread.join());
                self.stop_hosting();
                if update::install(&updater, &[]) {
                    return iced::exit();
                }
                self.update = Status::NotInstalled;
                return self.resume();
            }
            Message::OtherAccount(false) => {
                self.other_account = None;
                place::ignore_other();
            }
            Message::OtherAccount(true) => {
                update::come_back(&[ADOPT]);
                return self.quit();
            }
            Message::CloseToTray(on) => {
                self.settings.interface.close_to_tray = on;
                self.persist();
            }
            Message::StartWithSystem(on) => {
                self.not_saved |= nekoyobu_window::start_with_system(on).is_err();
                self.starts = nekoyobu_window::starts_with_system();
            }
            Message::Tray(event) => return self.choose_in_tray(event),
            Message::Picture => {}
            Message::CloseWindow(id) if self.float == Some(id) => {
                return self.move_float(FloatMessage::Toggle);
            }
            Message::CloseWindow(id) if self.tray_window == Some(id) => {
                return self.close_tray_menu();
            }
            Message::CloseWindow(id) if self.rings.window == Some(id) => {
                let first = self.rings.called.first().map(|called| called.key);
                return first.map_or_else(Task::none, |key| self.answer_call(key, false));
            }
            // Mexeu nela e fechou logo em seguida: antes, salva.
            Message::CloseWindow(id) if self.window_moved.take().is_some() => {
                return window_place::look(id).chain(Task::done(Message::CloseWindow(id)));
            }
            Message::CloseWindow(_) => return self.close_window(),
        }
        Task::none()
    }

    fn choose_in_tray(&mut self, event: TrayEvent) -> Task<Message> {
        // Escolher fecha o menu, e pedir de novo o abre em outro lugar.
        let close = self.close_tray_menu();
        let then = match event {
            TrayEvent::Open => self.come_forward(),
            // A escolha de quem está usando aparece, para entrar em outro ou deixar trancado.
            TrayEvent::LeaveProfile if self.gate.is_none() => {
                Task::batch([self.leave_profile(), self.come_forward()])
            }
            TrayEvent::LeaveProfile => Task::none(),
            TrayEvent::Menu(x, y) => {
                self.follow_tray();
                let size = ui_tray::size(&self.tray_menu);
                let (id, opening) = window::open(menu_settings((x, y), size));
                self.tray_window = Some(id);
                opening.then(window::gain_focus)
            }
            TrayEvent::ToggleMic => self.update(Message::ToggleMic),
            TrayEvent::ToggleAll => self.update(Message::ToggleDeafen),
            TrayEvent::Leave => self.update(Message::Leave),
            TrayEvent::Quit => return self.quit(),
        };
        Task::batch([close, then])
    }

    /// Mostra a janela, venha ela da bandeja ou da barra de tarefas.
    fn come_forward(&self) -> Task<Message> {
        Task::done(Message::Away(false)).chain(Task::done(self.main).and_then(|main| {
            window::set_mode(main, window::Mode::Windowed)
                .chain(window::minimize(main, false))
                .chain(window::gain_focus(main))
        }))
    }

    fn close_tray_menu(&mut self) -> Task<Message> {
        self.tray_window.take().map_or_else(Task::none, window::close)
    }

    /// O menu diz o que cada opção faz agora: silenciar, ou reativar.
    fn follow_tray(&mut self) {
        let mute = match &self.stage {
            Stage::Call(call) => Some(call.mute()),
            _ => None,
        };
        let menu = tray::menu(self.t(), mute, self.gate.is_none());
        if menu != self.tray_menu {
            self.tray_menu.clone_from(&menu);
            if let Some(tray) = &self.tray {
                tray.set_menu(menu);
            }
        }
    }

    /// Some com a janela, e o programa fica ao lado do relógio. Uma chamada continua.
    fn close_window(&mut self) -> Task<Message> {
        self.persist();
        let Some(tray) = self.tray.as_ref().filter(|_| self.settings.interface.close_to_tray)
        else {
            return self.quit();
        };
        if !std::mem::replace(&mut self.settings.interface.knows_tray, true) {
            let t = &self.language.texts().tray;
            tray.notify(t.stays, t.stays_hint);
            self.persist();
        }
        let leave = self.set_full_screen(false);
        let hide = |main| window::set_mode(main, window::Mode::Hidden);
        self.away = true;
        leave.chain(Task::done(self.main).and_then(hide))
    }

    fn quit(&mut self) -> Task<Message> {
        self.persist();
        self.remember_room(true);
        let farewell = self.circle.close();
        if let Stage::Call(call) = std::mem::replace(&mut self.stage, Stage::Home) {
            call.leave();
        }
        farewell.into_iter().for_each(|thread| _ = thread.join());
        self.stop_hosting();
        // O ícone sai junto, em vez de ficar até o mouse passar por ele.
        self.tray = None;
        iced::exit()
    }

    /// Cada passo das conexões, com os endereços pela metade.
    fn connection_log(&self) -> Option<PathBuf> {
        Some(self.store.as_ref()?.folder()?.join("conexao.log"))
    }

    /// Há uma conta com nome ao lado do programa, e não é esta?
    fn look_beside(&self) -> Option<String> {
        let other = Store::at(&place::other()?);
        let mine = self.store.as_ref().and_then(Store::secret);
        let theirs = other.secret().filter(|theirs| Some(theirs) != mine.as_ref())?;
        drop(theirs);
        Some(other.load().interface.nickname).filter(|name| !name.trim().is_empty())
    }

    /// Sai da sala por um instante, e anota como voltar.
    fn step_out(&mut self) {
        let Stage::Call(call) = &self.stage else { return };
        let mute = call.mute();
        // Vale guardar mesmo a sala em que ninguém entrou.
        (self.invited, self.updating) = (true, true);
        self.remember_room(true);
        let key = self.saved_as.as_ref();
        let room = self.settings.rooms.iter().position(|room| Some(&room.key) == key);
        self.settings.interface.resume = room.map(|room| Resume {
            room,
            muted: mute.is_mic_muted(),
            deafened: mute.is_deafened(),
        });
        self.persist();
        if let Stage::Call(call) = std::mem::replace(&mut self.stage, Stage::Home) {
            call.leave();
        }
        self.close_call(false);
        self.updating = false;
    }

    /// Volta à sala de antes da troca de versão, com o microfone como estava.
    fn resume(&mut self) -> Task<Message> {
        let Some(resume) = self.settings.interface.resume.take() else { return Task::none() };
        // Uma vez só: se algo der errado, a próxima abertura é normal.
        self.persist();
        self.tab = None;
        let usual = self.settings.audio.join_muted;
        self.settings.audio.join_muted = resume.muted || resume.deafened;
        let _ = self.update(Message::Reopen(resume.room));
        self.settings.rooms.retain(|room| !room.passing);
        self.enter();
        self.settings.audio.join_muted = usual;
        self.persist();
        if let (true, Stage::Call(call)) = (resume.deafened, &mut self.stage) {
            call.toggle_deafen();
        }
        Task::none()
    }

    fn share(&mut self, message: ShareMessage) -> Task<Message> {
        let video = &mut self.settings.video;
        match message {
            ShareMessage::Open | ShareMessage::Refresh => {
                if self.page.is_none() {
                    let Stage::Call(call) = &self.stage else { return Task::none() };
                    let current = call.sharing().map(|sharing| &sharing.choice);
                    self.page = Some(Page::new(video.sound, current));
                    self.cards = nekoyobu_video::cards();
                }
                // As miniaturas demoram um pouco: roda fora da tela.
                return in_background(share::find)
                    .and_then(|found| Task::done(Message::Share(ShareMessage::Found(found))));
            }
            ShareMessage::Choose => {
                let Some(windows) = self.page.as_ref().map(Page::wants_window) else {
                    return Task::none();
                };
                // Espera a pessoa escolher, o quanto ela demorar.
                return in_background(move || match nekoyobu_video::pick(windows) {
                    Ok(Some(_)) => Some(ShareMessage::Found(share::find())),
                    Ok(None) => None,
                    Err(error) => Some(ShareMessage::Refused(error.to_string())),
                })
                .and_then(|answer| {
                    answer.map_or_else(Task::none, |it| Task::done(Message::Share(it)))
                });
            }
            ShareMessage::Close => self.page = None,
            ShareMessage::Height(height) => video.height = height,
            ShareMessage::Rate(rate) => video.fps = rate,
            ShareMessage::Encoder(encoder) => video.encoder = encoder,
            ShareMessage::Format(format) => video.format = format,
            ShareMessage::Upload(limit) => {
                video.upload = limit;
                // Vale já para o que está no ar.
                if let Stage::Call(call) = &mut self.stage {
                    call.set_upload(limit * 1_000_000);
                }
            }
            ShareMessage::Bitrate(rate) => {
                video.bitrate = rate;
                if let Stage::Call(call) = &mut self.stage {
                    call.set_bitrate(rate * 1000);
                }
            }
            ShareMessage::Start => {
                let choice = self.page.as_ref().and_then(|page| page.choice(video));
                if let Stage::Call(call) = &mut self.stage
                    && let Some(choice) = choice
                {
                    call.share(choice);
                    self.page = None;
                    self.refresh_tiles();
                }
            }
            ShareMessage::Stop => {
                if let Stage::Call(call) = &mut self.stage {
                    call.stop_sharing();
                }
                self.page = None;
                self.play(Cue::ScreenStopSelf);
                self.refresh_tiles();
            }
            ShareMessage::ToggleSound => {
                if let Stage::Call(call) = &mut self.stage
                    && let Some(muted) = call.toggle_share_sound()
                {
                    self.play(if muted { Cue::ScreenAudioOffSelf } else { Cue::ScreenAudioOnSelf });
                }
            }
            ShareMessage::Quick(found, id) => {
                let has_it = found.sources.iter().any(|it| it.source.id == id);
                if !has_it || !matches!(self.stage, Stage::Call(_)) {
                    return Task::none();
                }
                let mut page = Page::new(self.settings.video.sound, None);
                page.update(ShareMessage::Found(found));
                page.update(ShareMessage::Pick(id));
                self.page = Some(page);
                return self.share(ShareMessage::Start);
            }
            message => {
                if let ShareMessage::Sound(sound) = &message {
                    video.sound = match sound {
                        SoundChoice::Window => SharedSound::Window,
                        SoundChoice::Computer => SharedSound::Computer,
                        // A lista de programas só vale para esta vez.
                        SoundChoice::Nothing | SoundChoice::Programs => SharedSound::Nothing,
                    };
                }
                let game = self.game_window();
                if let Some(page) = &mut self.page {
                    let is_first = matches!(message, ShareMessage::Found(_));
                    page.update(message);
                    if let (true, Some(id)) = (is_first, game) {
                        page.prefer(id);
                    }
                }
            }
        }
        // Arrastar o limite só grava ao soltar.
        self.persist();
        Task::none()
    }

    /// Uma vez, ao chegar à tela de antes de entrar. Listar não liga nenhuma câmera.
    fn look_for_cameras(&mut self) -> Task<Message> {
        match &mut self.stage {
            Stage::Lobby(waiting) if !waiting.has_looked => {
                waiting.has_looked = true;
                find_cameras()
            }
            _ => Task::none(),
        }
    }

    /// A câmera, antes de entrar.
    fn prepare_camera(&mut self, message: CameraMessage) -> Task<Message> {
        let Stage::Lobby(waiting) = &mut self.stage else { return Task::none() };
        let video = &mut self.settings.video;
        match message {
            CameraMessage::Toggle => waiting.wants_camera = !waiting.wants_camera,
            CameraMessage::Search => {
                (waiting.cameras, waiting.camera) = (CameraPage::default(), None);
                return find_cameras();
            }
            CameraMessage::Found(found) => {
                waiting.wants_camera &= !found.is_empty();
                waiting.cameras.cameras = Some(found);
            }
            CameraMessage::Pick(choice) => video.camera = Some(choice.0.id),
            CameraMessage::Height(height) => video.camera_height = height,
            CameraMessage::Rate(fps) => video.camera_fps = fps,
            CameraMessage::Start | CameraMessage::Cancel => return Task::none(),
        }
        // A anterior desliga antes: o aparelho pode ser o mesmo.
        waiting.camera = None;
        let chosen = waiting.cameras.chosen(video).filter(|_| waiting.wants_camera);
        let opened = chosen.map(|chosen| MyCamera::open(chosen.id.clone(), quality(video)));
        waiting.camera = opened;
        self.persist();
        Task::none()
    }

    fn camera(&mut self, message: CameraMessage) -> Task<Message> {
        if matches!(self.stage, Stage::Lobby(_)) {
            return self.prepare_camera(message);
        }
        let Stage::Call(call) = &mut self.stage else { return Task::none() };
        let video = &mut self.settings.video;
        match message {
            CameraMessage::Toggle if call.camera().is_some_and(|camera| camera.on_air) => {
                call.stop_camera();
                self.play(Cue::CameraOffSelf);
                self.refresh_tiles();
                return Task::none();
            }
            CameraMessage::Toggle | CameraMessage::Search => {
                self.camera_page = Some(CameraPage::default());
                return find_cameras();
            }
            CameraMessage::Cancel => {
                self.camera_page = None;
                call.stop_camera();
                return Task::none();
            }
            CameraMessage::Start => {
                self.camera_page = None;
                call.start_camera();
                self.play(Cue::CameraOnSelf);
                self.refresh_tiles();
                return Task::none();
            }
            CameraMessage::Found(found) => {
                // Pode ter desistido enquanto procurava.
                let Some(page) = &mut self.camera_page else { return Task::none() };
                page.cameras = Some(found);
            }
            CameraMessage::Pick(choice) => video.camera = Some(choice.0.id),
            CameraMessage::Height(height) => video.camera_height = height,
            CameraMessage::Rate(fps) => video.camera_fps = fps,
        }
        let chosen = self.camera_page.as_ref().and_then(|page| page.chosen(video));
        if let Some(chosen) = chosen {
            call.preview_camera(chosen.id.clone(), quality(video));
        }
        self.persist();
        Task::none()
    }

    fn look_for_update(&mut self) -> Task<Message> {
        let is_busy =
            matches!(self.update, Status::Checking | Status::Downloading(..) | Status::Ready(_));
        if is_busy {
            return Task::none();
        }
        self.update = Status::Checking;
        in_background(update::look).and_then(|status| Task::done(Message::Updated(status)))
    }

    fn download_update(&mut self) -> Task<Message> {
        let Status::Found(version) = &self.update else { return Task::none() };
        self.update = Status::Downloading(version.clone(), 0);
        in_background(update::download).and_then(|status| Task::done(Message::Updated(status)))
    }

    fn frame(&mut self, message: FrameMessage) -> Task<Message> {
        let latest = Task::done(self.main);
        match message {
            FrameMessage::Drag => latest.and_then(window::drag),
            FrameMessage::Resize(to) => latest.and_then(move |id| window::drag_resize(id, to)),
            FrameMessage::Minimize => latest.and_then(|id| window::minimize(id, true)),
            FrameMessage::ToggleMaximize => latest.and_then(window::toggle_maximize),
            FrameMessage::Menu => latest.and_then(window::show_system_menu),
            FrameMessage::Close => latest.and_then(|id| Task::done(Message::CloseWindow(id))),
            FrameMessage::Resized => latest
                .and_then(window::is_maximized)
                .map(|on| Message::Frame(FrameMessage::Maximized(on))),
            FrameMessage::Maximized(on) => {
                self.maximized = on;
                Task::none()
            }
        }
    }

    fn stage(&mut self, message: StageMessage) -> Task<Message> {
        let Stage::Call(call) = &mut self.stage else { return Task::none() };
        match message {
            StageMessage::Focus(focus) => self.focus = focus,
            StageMessage::Swap(one, other) => {
                let mut order: Vec<_> = self.tiles.iter().map(|tile| tile.owner).collect();
                let place = |owner| order.iter().position(|it| *it == owner);
                if let (Some(one), Some(other)) = (place(one), place(other)) {
                    order.swap(one, other);
                    self.order = order;
                }
            }
            StageMessage::Size(owner, size) => {
                self.sizes.insert(owner, size.clamp(SIZES.0, SIZES.1));
            }
            StageMessage::Fill(owner) => {
                self.focus = Some(owner);
                self.refresh_tiles();
                return self.set_full_screen(true);
            }
            StageMessage::Watch(feed, id, on) => {
                call.watch(feed, id, on);
                let owner = match feed {
                    Feed::Screen => Owner::Peer(id),
                    Feed::Camera => Owner::Camera(Some(id)),
                };
                if on && feed == Feed::Screen {
                    self.pip_shows = Some(owner);
                }
                if !on && self.focus == Some(owner) {
                    self.focus = None;
                }
            }
            StageMessage::FullScreen(on) => return self.set_full_screen(on),
            StageMessage::Hush(id, on) => {
                let usual = self.screen_volumes.get(&id).copied().unwrap_or(100);
                call.screen_volume(id).set_percent(if on { 0 } else { usual });
                if on {
                    self.hushed_screens.insert(id);
                } else {
                    self.hushed_screens.remove(&id);
                }
            }
            StageMessage::Keep(id) => return self.keep_moment(id),
            StageMessage::PlacePip(spot) => self.pip_spot = spot,
            StageMessage::NextPip => {
                let now = self.pip().map(|(tile, _)| tile.owner);
                self.pip_shows = float::next(&self.tiles, &[], now);
            }
            StageMessage::Volume(id, percent) => {
                // Mexer no volume é querer ouvir.
                self.hushed_screens.remove(&id);
                call.screen_volume(id).set_percent(percent);
                self.screen_volumes.insert(id, percent);
            }
            StageMessage::Who(id) => {
                let person = call.snapshot.people.iter().find(|person| Some(person.id) == id);
                let mine = || self.identity.as_ref().map(|it| it.key()).filter(|_| id.is_none());
                if let Some(key) = person.and_then(|person| person.identity).or_else(mine) {
                    return self.profile(ProfileMessage::Open(key));
                }
            }
            StageMessage::Moved => {
                if let Some(moved) = &mut self.full_screen {
                    *moved = Instant::now();
                }
            }
        }
        self.refresh_tiles();
        Task::none()
    }

    fn write(&mut self, message: ChatMessage) -> Task<Message> {
        let is_friend = matches!(self.talking, Some(Other::Friend(_)));
        let field = if is_friend { TO_FRIEND } else { FIELD };
        match message {
            ChatMessage::Draft(draft) => {
                self.talk.chat.write(&draft);
                self.tell_writing();
            }
            ChatMessage::Style(sign) => {
                let text = marks::wrap(&self.talk.chat.draft, sign);
                let end = text.chars().count();
                self.talk.chat.write(&text);
                // Sem nada escrito, o cursor fica no meio dos sinais.
                let is_new = text.len() == 2 * sign.text().len();
                let at = if is_new { end / 2 } else { end };
                return Task::batch([
                    operation::focus(field),
                    operation::move_cursor_to(field, at),
                ]);
            }
            ChatMessage::To(recipient) => {
                self.talk.chat.choose(recipient);
                return operation::focus(field);
            }
            ChatMessage::Send if matches!(self.talking, Some(Other::Hub(_))) => {
                return self.send_in_hub();
            }
            ChatMessage::Send if self.is_writing_ahead() => return self.say_later(),
            ChatMessage::Send => {
                self.witness();
                let line = line(&self.stage, (&self.circle, &self.hubs), self.talking);
                let Some((Some(room), snapshot)) = line else { return Task::none() };
                if let Some(text) = self.talk.chat.ready(snapshot) {
                    let to = self.talk.chat.to.clone();
                    let id = to.as_ref().and_then(|to| to.id);
                    let name = to.map(|to| to.name).unwrap_or_default();
                    let mut looks = Task::none();
                    // Tudo vai como uma mensagem só, com o número do texto ou do primeiro arquivo.
                    let mut number = 0;
                    if !text.is_empty() {
                        number = room.say(id, text.clone());
                        let wants = self.settings.interface.link_previews;
                        if let Some(link) = preview::first(&text).filter(|_| wants) {
                            looks = in_background(move || preview::look(link)).map(move |found| {
                                Message::Chat(ChatMessage::Looked(number, id, found.flatten()))
                            });
                        }
                    }
                    let (mut files, mut sent) = (Vec::new(), Vec::new());
                    for Attachment { path, name, size, picture } in
                        std::mem::take(&mut self.talk.chat.files)
                    {
                        let file = room.offer_file(id, path.clone(), size, number);
                        if let Some(who) = self.myself() {
                            let to = id.and_then(|id| self.talk.journal.who(id).cloned());
                            let (number, name) = (file.number, name.clone());
                            sent.push(What::File { who, to, number, name, size });
                        }
                        if number == 0 {
                            number = file.number;
                        }
                        // A prévia pode ainda não ter ficado pronta.
                        if matches!(picture, Some(Picture::Waiting)) {
                            self.talk.arrived.push((file, path.clone()));
                        }
                        let (from, mine) = (String::new(), Some(path));
                        files.push(FileCard {
                            id: file,
                            name,
                            size,
                            from,
                            picture,
                            mine,
                            passing: false,
                        });
                    }
                    let seems_late = self.hides_from_me().then(|| name.clone());
                    self.talk.chat.add(Line {
                        author: Author::Me(number),
                        private: id.is_some(),
                        name,
                        text,
                        time: nekoyobu_window::local_time(),
                        since: None,
                        at: Instant::now(),
                        files,
                        number,
                        preview: None,
                        waits_for: None,
                        seems_late,
                    });
                    self.talk.chat.draft.clear();
                    sent.into_iter().for_each(|what| self.note(what));
                    return Task::batch([looks, operation::focus(field), self.open_pictures()]);
                }
                return operation::focus(field);
            }
            ChatMessage::Copy(index) => {
                if let Some(text) = self.talk.chat.copy(index) {
                    return clipboard::write(text);
                }
            }
            ChatMessage::Link(index, link) if link.starts_with(HIDDEN) => {
                let which = link[HIDDEN.len()..].parse().ok();
                let line = self.talk.chat.lines.get(index).map(|line| line.at);
                self.talk.chat.revealed.extend(line.zip(which));
            }
            ChatMessage::Link(_, link) if self.ctrl => {
                nekoyobu_window::open_link(&link);
            }
            ChatMessage::Link(index, link) => {
                self.talk.chat.copied_link(index);
                return clipboard::write(link);
            }
            ChatMessage::OpenLink(link) => {
                nekoyobu_window::open_link(&link);
            }
            ChatMessage::Looked(number, to, Some(found)) => {
                self.talk.chat.show_preview(None, number, &found);
                self.with_line(|room| room.preview(number, to, found));
            }
            ChatMessage::Looked(_, _, None) => {}
            ChatMessage::Attach => {
                let chosen = dialog(self.main, |dialog| dialog.pick_files());
                return chosen.and_then(|files| {
                    let paths = files.iter().map(|file| file.path().to_owned()).collect();
                    Task::done(Message::Chat(ChatMessage::Picked(paths)))
                });
            }
            ChatMessage::Picked(paths) => {
                if self.talking.is_none() && !matches!(self.stage, Stage::Call(_)) {
                    return Task::none();
                }
                // O disco pode demorar a responder.
                return in_background(move || paths.into_iter().filter_map(attachment).collect())
                    .and_then(|files| Task::done(Message::Chat(ChatMessage::Attached(files))));
            }
            ChatMessage::Paste => {
                // A chamada pode estar minimizada.
                let is_covered = self.talking.is_none() && !self.is_call_large();
                let is_busy = self.tab.is_some()
                    || self.page.is_some()
                    || self.cropping.is_some()
                    || self.picker.is_some()
                    || is_covered;
                let has_chat = self.talking.is_some() || matches!(self.stage, Stage::Call(_));
                if is_busy || !has_chat {
                    return Task::none();
                }
                let Some(folder) = self.talk.album.place_pasted() else { return Task::none() };
                return in_background(move || match nekoyobu_window::paste() {
                    Some(Pasted::Files(paths)) => {
                        paths.into_iter().filter_map(attachment).collect()
                    }
                    Some(picture) => {
                        let path = pictures::keep_pasted(picture, &folder);
                        path.and_then(attachment).into_iter().collect()
                    }
                    None => Vec::new(),
                })
                .and_then(|files: Vec<Attachment>| {
                    // Sem nada além de texto, quem cola é o campo de escrever.
                    if files.is_empty() {
                        return Task::none();
                    }
                    Task::done(Message::Chat(ChatMessage::Attached(files)))
                });
            }
            ChatMessage::Attached(files) => {
                if files.is_empty() {
                    self.news = Topic::Trouble.tell(self.t().files.no_folders);
                    return Task::none();
                }
                let files = self.that_fit(files);
                let pictures = files.iter().filter(|file| file.picture.is_some());
                let sketches: Vec<_> = pictures.map(|file| file.path.clone()).collect();
                if !self.talk.chat.attach(files) {
                    self.news = Topic::Trouble.tell(self.t().files.too_many);
                }
                if self.talking.is_none() {
                    self.side = Some(Side::Chat);
                }
                self.talk.chat.read();
                let sketch = |path: PathBuf| {
                    let from = path.clone();
                    in_background(move || load(&from)).map(move |picture| {
                        let picture = picture.flatten();
                        Message::Chat(ChatMessage::Sketched(path.clone(), picture))
                    })
                };
                let sketches = Task::batch(sketches.into_iter().take(MOST_FILES).map(sketch));
                return Task::batch([sketches, operation::focus(field)]);
            }
            ChatMessage::Sketched(path, picture) => {
                for file in self.talk.chat.files.iter_mut().filter(|file| file.path == path) {
                    file.picture.clone_from(&picture);
                }
            }
            ChatMessage::Detach(index) => {
                if index < self.talk.chat.files.len() {
                    self.talk.chat.files.remove(index);
                }
            }
            ChatMessage::Show(id) => {
                let line = line(&self.stage, (&self.circle, &self.hubs), self.talking);
                let Some((Some(room), snapshot)) = line else { return Task::none() };
                // As que vieram na mesma mensagem aparecem juntas.
                for file in self.talk.chat.beside(id) {
                    if file.is_held(snapshot)
                        && let Some(place) =
                            self.talk.album.place_for(file.id, &file.name, file.size)
                    {
                        room.take_file(file.id, place, false);
                        (file.picture, file.passing) = (Some(Picture::Waiting), true);
                    }
                }
            }
            ChatMessage::Accept(id) => {
                let Some(card) = self.talk.chat.file(id) else { return Task::none() };
                let last = self.settings.interface.download_folder.clone();
                let folder = last.filter(|folder| folder.is_dir());
                let folder = folder.or_else(nekoyobu_window::downloads);
                let name = card.name.clone();
                let chosen = dialog(self.main, move |dialog| {
                    let dialog = dialog.set_file_name(&name);
                    match &folder {
                        Some(folder) => dialog.set_directory(folder),
                        None => dialog,
                    }
                    .save_file()
                });
                return chosen.and_then(move |file| {
                    let path = Some(file.path().to_owned());
                    Task::done(Message::Chat(ChatMessage::SaveTo(id, path)))
                });
            }
            ChatMessage::SaveTo(id, path) => {
                let line = line(&self.stage, (&self.circle, &self.hubs), self.talking);
                if let (Some(path), Some((room, snapshot))) = (path, line) {
                    self.settings.interface.download_folder = path.parent().map(Into::into);
                    let card = self.talk.chat.file(id);
                    let here = card.and_then(|card| card.here(snapshot)).map(Into::into);
                    let is_passing = card.is_some_and(|card| card.passing);
                    if !is_passing && here.is_none() {
                        // Se já existe, a janela de salvar perguntou se podia trocar.
                        let replaces = path.exists();
                        if let Some(room) = room {
                            room.take_file(id, path, replaces);
                        } else if let Some(Other::Hub(key)) = self.talking {
                            self.load_from_hub(key, id, path, false);
                        }
                    } else if let Some(here) = here {
                        self.persist();
                        return save(here, path);
                    } else {
                        // Já está vindo para outro lugar: copia quando terminar.
                        self.talk.saves.push((id, path));
                    }
                    self.persist();
                }
            }
            ChatMessage::Stop(id) => match self.talking {
                Some(Other::Hub(key)) => self.drop_load(key, id),
                _ => self.with_line(|room| room.stop_file(id)),
            },
            ChatMessage::Hold(id, on) => match self.talking {
                Some(Other::Hub(key)) => self.hold_load(key, id, on),
                _ => self.with_line(|room| room.hold_file(id, on)),
            },
            ChatMessage::Reveal(path) => nekoyobu_window::reveal(&path),
            ChatMessage::Drawn(id, picture) => {
                self.talk.chat.draw(id, picture.as_ref());
                if let Some(Other::Hub(key)) = self.talking {
                    self.drawn_in_hub(key, id);
                }
            }
            ChatMessage::Enlarge(id) => {
                self.talk.chat.enlarged = id;
                if let (Some(Other::Hub(key)), Some(id)) = (self.talking, id) {
                    return self.open_whole(key, id);
                }
            }
            ChatMessage::Play(id) => return self.play_film(id),
            ChatMessage::Record => self.start_recording(),
            ChatMessage::Recorded(false) => self.talk.chat.recorder = None,
            ChatMessage::Recorded(true) => {
                let Some(recorder) = self.talk.chat.recorder.take() else { return Task::none() };
                let Some(folder) = self.talk.album.place_pasted() else { return Task::none() };
                return in_background(move || {
                    let path = keep_audio(recorder, &folder);
                    path.and_then(attachment).into_iter().collect()
                })
                .and_then(|files| Task::done(Message::Chat(ChatMessage::Spoken(files))));
            }
            // Vai sozinho: o que está escrito e anexado espera.
            ChatMessage::Sticker(path) => {
                let files = self.that_fit(attachment(path).into_iter().collect());
                if files.is_empty() {
                    return Task::none();
                }
                let draft = std::mem::take(&mut self.talk.chat.draft);
                let kept = std::mem::replace(&mut self.talk.chat.files, files);
                let sent = self.write(ChatMessage::Send);
                let is_left = !self.talk.chat.files.is_empty();
                (self.talk.chat.draft, self.talk.chat.files) = (draft, kept);
                if is_left && self.news.is_none() {
                    let words = self.t().picker.not_now.to_owned();
                    self.news = Topic::Trouble.tell(words);
                }
                return sent;
            }
            ChatMessage::KeepSticker(id) => {
                let line = line(&self.stage, (&self.circle, &self.hubs), self.talking);
                let Some((_, snapshot)) = line else { return Task::none() };
                let path = self.talk.chat.file(id).and_then(|card| card.here(snapshot));
                if let Some(path) = path.map(Path::to_owned) {
                    return self.keep_sticker(path);
                }
            }
            // Se não der para mandar agora, fica como um anexo.
            ChatMessage::Spoken(files) => {
                let files = self.that_fit(files);
                if !files.is_empty() && self.talk.chat.attach(files) {
                    return self.write(ChatMessage::Send);
                }
            }
            ChatMessage::GoTo(part) => {
                if let Some(showing) = &self.talk.showing {
                    showing.go_to(part);
                }
            }
            ChatMessage::Volume(volume) => {
                self.talk.chat.volume = Volume(volume);
                if let Some(showing) = &self.talk.showing {
                    showing.set_volume(volume);
                }
            }
            ChatMessage::CopyFile(id) => {
                let line = line(&self.stage, (&self.circle, &self.hubs), self.talking);
                let Some((_, snapshot)) = line else { return Task::none() };
                let Some(card) = self.talk.chat.file(id) else { return Task::none() };
                let Some(path) = card.here(snapshot).map(Path::to_owned) else {
                    return Task::none();
                };
                // O Linux só leva uma coisa por vez, e a imagem perderia o movimento.
                let is_moving = card.picture.as_ref().is_some_and(Picture::is_moving);
                let has_picture = card.picture.is_some() && (cfg!(windows) || !is_moving);
                return in_background(move || {
                    let picture = has_picture.then(|| pixels(&path)).flatten();
                    nekoyobu_window::copy(&path, picture.as_ref())
                })
                .map(move |done| Message::Chat(ChatMessage::FileCopied(id, done == Some(true))));
            }
            ChatMessage::FileCopied(id, true) => self.talk.chat.copied_file(id),
            ChatMessage::FileCopied(_, false) => {
                self.news = Topic::Trouble.tell(self.t().files.not_copied);
            }
            ChatMessage::OpenOutside(id) => {
                let line = line(&self.stage, (&self.circle, &self.hubs), self.talking);
                let Some((_, snapshot)) = line else { return Task::none() };
                let card = self.talk.chat.file(id).filter(|card| card.is_film());
                if let Some(path) = card.and_then(|card| card.here(snapshot)) {
                    nekoyobu_window::open_file(path);
                    self.stop_film();
                }
            }
            ChatMessage::Saved(done) => {
                let t = &self.t().files;
                let text = if done { t.kept.to_owned() } else { (t.unwritable)("") };
                self.news = Topic::done(done).tell(text);
            }
        }
        Task::none()
    }

    /// Uma gravação de cada vez: o microfone é um só.
    fn start_recording(&mut self) {
        self.circle.lives.values_mut().for_each(|live| live.talk.chat.recorder = None);
        self.hubs.lives.iter_mut().for_each(|live| live.talk.chat.recorder = None);
        let audio = self.settings.audio.clone();
        let started = Recorder::start(audio.input.clone(), |engine| {
            engine.set_microphone(audio.input_volume, audio.auto_gain);
            // Não há eco a tirar: nada sai no fone.
            engine.set_cleaning(false, audio.reduce_noise);
            engine.set_threshold(audio.threshold.map(f32::from));
        });
        match started {
            Ok(recorder) => {
                self.stop_film();
                self.talk.chat.recorder = Some(recorder);
            }
            Err(_) => {
                self.news = Topic::Trouble.tell(self.t().files.record_none);
            }
        }
    }

    /// Toca, pausa ou, se o vídeo ainda não veio, pede para ele vir.
    fn play_film(&mut self, id: FileId) -> Task<Message> {
        if let Some(showing) = self.talk.showing.as_ref().filter(|showing| showing.id == id)
            && showing.state().trouble.is_none()
        {
            showing.toggle();
            return Task::none();
        }
        self.stop_film();
        let line = line(&self.stage, (&self.circle, &self.hubs), self.talking);
        let Some((room, snapshot)) = line else { return Task::none() };
        let Some(card) = self.talk.chat.file(id) else { return Task::none() };
        let state = card.arrival(snapshot).map(|transfer| &transfer.state);
        if state == Some(&TransferState::Offered) && !card.passing {
            // Vai para uma pasta que some ao sair, sem perguntar onde salvar.
            let Some(place) = self.talk.album.place(id, &card.name) else { return Task::none() };
            if let Some(room) = room {
                room.take_file(id, place, false);
            } else if let Some(Other::Hub(key)) = self.talking {
                self.load_from_hub(key, id, place, true);
            }
            if let Some(card) = self.talk.chat.file_mut(id) {
                card.passing = true;
            }
        }
        self.talk.chat.wanted = Some(id);
        self.follow_files()
    }

    fn stop_film(&mut self) {
        if let Some(showing) = self.talk.showing.take()
            && self.talk.chat.enlarged == Some(showing.id)
        {
            self.talk.chat.enlarged = None;
        }
    }

    /// O vídeo pedido começa assim que houver o que tocar, e o que era para salvar é copiado
    /// quando chega inteiro.
    fn follow_files(&mut self) -> Task<Message> {
        let line = line(&self.stage, (&self.circle, &self.hubs), self.talking);
        let Some((_, snapshot)) = line else { return Task::none() };
        let is_open = self.is_chat_open();
        let chat = &self.talk.chat;
        let is_over = |card: &FileCard| {
            card.arrival(snapshot).is_some_and(|transfer| {
                matches!(
                    transfer.state,
                    TransferState::Refused | TransferState::Cancelled | TransferState::Failed(_)
                )
            })
        };
        let mut copies = Vec::new();
        self.talk.saves.retain(|(id, path)| {
            let Some(card) = chat.file(*id) else { return false };
            let here = card.here(snapshot);
            copies.extend(here.map(|here| save(here.to_owned(), path.clone())));
            here.is_none() && !is_over(card)
        });
        let showing = self.talk.showing.as_ref();
        let is_lost = showing.is_some_and(|it| chat.file(it.id).is_none_or(is_over));
        // Com o chat fechado, o som viria de lugar nenhum.
        if let Some(showing) = showing.filter(|it| !it.state().paused)
            && !is_open
            && chat.enlarged.is_none()
        {
            showing.toggle();
        }
        let wanted = chat.wanted.map(|id| (id, chat.file(id)));
        let start = wanted.and_then(|(id, card)| {
            let card = card?;
            let path = if PLAYS_FILMS { card.so_far(snapshot) } else { card.here(snapshot) };
            let (path, is_whole) = (path?.to_owned(), card.here(snapshot).is_some());
            if card.is_audio() {
                // Pequena: espera chegar inteira.
                let sound = is_whole.then(|| std::fs::read(&path).ok())?;
                let sound = sound.and_then(|data| note::Sound::read(&data));
                return Some((id, path, sound.map(Start::Audio).ok_or_else(|| card.name.clone())));
            }
            match Film::open(&path, card.size) {
                // Acabou de chegar e mudou de nome. O novo vem na próxima vez.
                Err(_) if !is_whole => None,
                film => {
                    let film = film.map(Start::Film).map_err(|error| error.to_string());
                    Some((id, path, film))
                }
            }
        });
        let is_hopeless = wanted.is_some_and(|(_, card)| card.is_none_or(is_over));
        if start.is_some() || is_hopeless {
            self.talk.chat.wanted = None;
        }
        if is_lost {
            self.stop_film();
        }
        match start {
            Some((id, _, Ok(Start::Audio(sound)))) => {
                let output = self.settings.audio.output.clone();
                let volume = self.talk.chat.volume.0;
                self.talk.showing = Some(Showing::start_audio(id, sound, output, volume));
            }
            Some((id, _, Ok(Start::Film(film)))) if PLAYS_FILMS => {
                let output = self.settings.audio.output.clone();
                self.talk.showing = Some(Showing::start(id, film, output, self.talk.chat.volume.0));
            }
            Some((_, path, Ok(Start::Film(_)))) => nekoyobu_window::open_file(&path),
            Some((_, _, Err(error))) => {
                let text = (self.t().files.unreadable)(&error);
                self.news = Topic::Trouble.tell(text);
            }
            None => {}
        }
        Task::batch(copies)
    }

    /// Abre, fora da tela, as imagens que acabaram de chegar.
    fn open_pictures(&mut self) -> Task<Message> {
        let is_light = matches!(self.talking, Some(Other::Hub(_)));
        let open = |(id, path): (FileId, PathBuf)| {
            in_background(move || if is_light { load_light(&path) } else { load(&path) })
                .map(move |picture| Message::Chat(ChatMessage::Drawn(id, picture.flatten())))
        };
        Task::batch(std::mem::take(&mut self.talk.arrived).into_iter().map(open))
    }

    /// Mostrada no registro: a sala, ou que era uma conversa particular.
    fn record_title(&self) -> String {
        match (self.talking, &self.stage) {
            (None, Stage::Call(call)) => call.snapshot.room.clone(),
            _ => self.t().friends.room.to_owned(),
        }
    }

    fn note(&self, what: What) {
        self.talk.journal.note(&self.record_title(), what);
    }

    /// Como eu apareço no registro.
    fn myself(&self) -> Option<Who> {
        let key = self.identity.as_ref()?.key();
        let name = self.settings.interface.nickname.clone();
        Some(Who { name, key: Some(key), address: None, mine: true })
    }

    /// Também o que vem de quem está bloqueado: não aparece, mas pode servir de prova.
    fn note_said(&self, from: PeerId, private: bool, text: String, proof: Option<Box<Proof>>) {
        if let Some(who) = self.talk.journal.who(from).cloned() {
            let to = private.then(|| self.myself()).flatten();
            self.note(What::Said { who, to, text, proof });
        }
    }

    /// Lê o registro para mostrar na página.
    fn read_record(&mut self) -> Task<Message> {
        self.logs = None;
        let Some(record) = self.talk.journal.record.clone() else {
            self.logs = Some(Vec::new());
            return Task::none();
        };
        in_background(move || calls(&record))
            .and_then(|logs| Task::done(Message::Safety(SafetyMessage::Read(logs))))
    }

    fn block(&mut self, id: PeerId, on: bool) {
        let Stage::Call(call) = &self.stage else { return };
        let Some(person) = call.snapshot.people.iter().find(|person| person.id == id) else {
            return;
        };
        let Some(key) = person.identity else {
            self.news = Topic::Trouble.tell(self.t().safety.block_old);
            return;
        };
        let name = person.name.clone();
        self.set_blocked(key, &name, on);
    }

    fn set_blocked(&mut self, key: PublicKey, name: &str, on: bool) {
        set_blocked(&mut self.settings.people, (key, name), on, now());
        self.blocked = blocked(&self.settings.people);
        let keys: Vec<_> = self.blocked.iter().map(|(key, _)| *key).collect();
        self.with_room(|room| room.set_blocked(keys));
        if on {
            self.settings.friends.retain(|friend| friend.key != key.to_string());
        }
        self.sync_friends();
        self.persist();
    }

    fn safety(&mut self, message: SafetyMessage) -> Task<Message> {
        match message {
            SafetyMessage::Read(logs) => self.logs = Some(logs),
            SafetyMessage::OpenFolder => {
                if let Some(folder) = self.store.as_ref().and_then(Store::folder) {
                    nekoyobu_window::reveal(&folder);
                }
            }
            SafetyMessage::Report(call, about) => {
                let Some(record) = self.talk.journal.record.clone() else { return Task::none() };
                // Do disco, e não da tela: é o que vai para o arquivo.
                return in_background(move || {
                    calls(&record).into_iter().find(|log| log.call == call).map(Box::new)
                })
                .map(move |log| {
                    let about = about.clone();
                    Message::Safety(SafetyMessage::Prepared(log.flatten(), about))
                });
            }
            SafetyMessage::Prepared(None, _) => {
                self.news = Topic::Trouble.tell(self.t().safety.report_empty);
            }
            SafetyMessage::Prepared(Some(log), about) => {
                let others = log.others();
                let known = about.and_then(|about| others.iter().find(|who| who.is(&about)));
                if let Some(about) = known.or(others.first()).cloned() {
                    let blocks = about.key.is_some();
                    self.report = Some(ReportDraft { log: *log, about, blocks });
                }
            }
            SafetyMessage::About(about) => {
                if let Some(draft) = &mut self.report {
                    draft.blocks &= about.key.is_some();
                    draft.about = about;
                }
            }
            SafetyMessage::AlsoBlock(on) => {
                if let Some(draft) = &mut self.report {
                    draft.blocks = on && draft.about.key.is_some();
                }
            }
            SafetyMessage::Save => {
                let Some(draft) = &self.report else { return Task::none() };
                let page = report::page(self.t(), &draft.log, &draft.about, journal::now());
                let chosen = dialog(self.main, |dialog| {
                    let dialog = dialog.set_file_name("denuncia-nekoyobu.html");
                    dialog.add_filter("HTML", &["html"]).save_file()
                });
                return chosen.then(move |file| {
                    let Some(path) = file.map(|file| file.path().to_owned()) else {
                        return Task::done(Message::Safety(SafetyMessage::Saved(None)));
                    };
                    let page = page.clone();
                    in_background(move || {
                        let done = std::fs::write(&path, page).is_ok();
                        if done {
                            nekoyobu_window::reveal(&path);
                        }
                        done
                    })
                    .map(|done| Message::Safety(SafetyMessage::Saved(Some(done == Some(true)))))
                });
            }
            // Desistiu de escolher onde salvar.
            SafetyMessage::Saved(None) => {}
            SafetyMessage::Saved(Some(false)) => {
                self.news = Topic::Trouble.tell(self.t().safety.report_failed);
            }
            SafetyMessage::Saved(Some(true)) => {
                self.news = Topic::Done.tell(self.t().safety.report_saved);
                if let Some(ReportDraft { about, blocks: true, .. }) = self.report.take()
                    && let Some(key) = about.key
                {
                    self.set_blocked(key, &about.name, true);
                }
            }
            SafetyMessage::Cancel => self.report = None,
            SafetyMessage::All(on) => self.shows_calls = on,
            SafetyMessage::Unblock(key) => self.set_blocked(key, "", false),
            SafetyMessage::AcceptTerms => {
                self.settings.interface.terms = TERMS;
                self.persist();
                self.begin_guide();
            }
            SafetyMessage::RefuseTerms => return self.quit(),
        }
        Task::none()
    }

    fn hear_message(
        &mut self,
        (from, number): (PeerId, u32),
        text: String,
        private: bool,
        file: Option<(FileId, String, u64)>,
    ) {
        let line = line(&self.stage, (&self.circle, &self.hubs), self.talking);
        let Some((room, snapshot)) = line else { return };
        let person = snapshot.people.iter().find(|person| person.id == from);
        if person.is_some_and(|person| is_blocked(&self.settings.people, person)) {
            return;
        }
        let name = person.map(|person| person.name.clone()).unwrap_or_default();
        let identity = person.and_then(|person| person.identity);
        let trusted = person.is_some_and(|person| self.is_trusted(person));
        let sent = file.as_ref().map(|(_, name, _)| {
            let t = &self.t().files;
            if is_audio(name) { t.sent_audio.to_owned() } else { (t.sent_you)(name) }
        });
        let file = file.map(|(id, file, size)| {
            // Uma imagem chega sozinha e aparece na conversa. O resto espera a pessoa aceitar.
            let place = trusted.then(|| self.talk.album.place_for(id, &file, size)).flatten();
            let passing = place.is_some();
            if let Some((room, place)) = room.zip(place) {
                room.take_file(id, place, false);
            }
            let picture = (passing && comes_alone(&file, size)).then_some(Picture::Waiting);
            FileCard { id, name: file, size, from: name.clone(), picture, mine: None, passing }
        });
        let is_file = file.as_ref().is_some_and(|file| file.picture.is_none() && !file.is_audio());
        // O que faltava de uma mensagem que já apareceu não avisa de novo.
        if let Some(line) =
            self.talk.chat.recent(from, number).filter(|line| line.private == private)
        {
            match file {
                Some(file) if line.files.len() < MOST_FILES => {
                    line.files.push(file);
                    return;
                }
                None if line.text.is_empty() => {
                    line.text = text;
                    return;
                }
                Some(file) => {
                    return self.add_line((from, number), name, text, private, Some(file));
                }
                None => {}
            }
        } else {
            self.add_line((from, number), name.clone(), text.clone(), private, file);
        }
        // De quem eu silenciei, a mensagem só espera na lista.
        let is_quiet = match self.talking {
            Some(Other::Friend(key)) => self.is_quiet(key),
            _ => identity.is_some_and(|key| self.is_quiet(key)),
        };
        if !self.is_chat_open() {
            let words = sent.as_deref().unwrap_or(&text);
            let in_call = matches!(self.stage, Stage::Call(_));
            if self.talking.is_some() && in_call && !is_quiet && !self.is_busy() {
                let text = (self.t().friends.wrote)(&name, &shorten(words, 60));
                let friend = match self.talking {
                    Some(Other::Friend(key)) => Some(key),
                    _ => None,
                };
                self.news = friend.and_then(|key| Topic::Message.lead(text, Lead::Friend(key)));
            }
            let is_private = private && self.talking.is_none();
            let who = if is_private { (self.t().chat.private_from)(&name) } else { name };
            self.talk.chat.announce(who, words);
        }
        if is_quiet {
            return;
        }
        self.is_calling |= !self.focused;
        self.play(match (is_file, private) {
            (true, _) => Cue::FileOffer,
            (false, true) => Cue::MessagePrivate,
            (false, false) => Cue::MessageGroup,
        });
    }

    fn add_line(
        &mut self,
        (from, number): (PeerId, u32),
        name: String,
        text: String,
        private: bool,
        file: Option<FileCard>,
    ) {
        self.talk.chat.add(Line {
            author: Author::Peer(from),
            name,
            private,
            text,
            time: nekoyobu_window::local_time(),
            since: None,
            at: Instant::now(),
            files: file.into_iter().collect(),
            number,
            preview: None,
            waits_for: None,
            seems_late: None,
        });
    }

    /// Com outro programa na frente, o botão da barra de tarefas pisca até a pessoa voltar. Com a
    /// janela fechada não há botão, e o ícone ao lado do relógio ganha um ponto.
    fn call_attention(&mut self) -> Task<Message> {
        if !std::mem::take(&mut self.is_calling) || self.is_busy() {
            return Task::none();
        }
        if let Some(tray) = &self.tray {
            tray.set_news(true);
        }
        let blink = Some(window::UserAttention::Informational);
        Task::done(self.main).and_then(move |id| window::request_user_attention(id, blink))
    }

    fn set_full_screen(&mut self, on: bool) -> Task<Message> {
        if self.full_screen.is_some() == on {
            return Task::none();
        }
        self.full_screen = on.then(Instant::now);
        let mode = if on { window::Mode::Fullscreen } else { window::Mode::Windowed };
        Task::done(self.main).and_then(move |id| window::set_mode(id, mode))
    }

    fn move_float(&mut self, message: FloatMessage) -> Task<Message> {
        match (message, self.float) {
            (FloatMessage::Toggle, Some(id)) => {
                self.float = None;
                window::close(id)
            }
            (FloatMessage::Toggle, None) if matches!(self.stage, Stage::Call(_)) => {
                let (id, opening) = window::open(float_settings(self.float_place));
                (self.float, self.float_hovered) = (Some(id), false);
                // Quem recebe a minha tela não vê a flutuante, que pode mostrar os outros.
                opening.then(window::raw_id::<Message>).then(|window| {
                    nekoyobu_window::hide_from_capture(window);
                    Task::none()
                })
            }
            (FloatMessage::Drag, Some(id)) => window::drag(id),
            (FloatMessage::Resize(to), Some(id)) => window::drag_resize(id, to),
            (FloatMessage::Hover(on), _) => {
                self.float_hovered = on;
                Task::none()
            }
            (FloatMessage::Next, _) => {
                self.float_shows = float::next(&self.tiles, &self.faces, self.float_shows);
                Task::none()
            }
            (FloatMessage::Front, _) => Task::done(self.main)
                .and_then(|main| window::minimize(main, false).chain(window::gain_focus(main))),
            _ => Task::none(),
        }
    }

    /// O que está no palco: telas, câmeras e, sem telas, quem não ligou a câmera.
    fn refresh_tiles(&mut self) {
        self.tiles.clear();
        let Stage::Call(call) = &self.stage else { return };
        let known = &self.settings.people;
        let is_shown = |person: &&Person| !is_blocked(known, person);
        let people: Vec<_> = call.snapshot.people.iter().filter(is_shown).cloned().collect();
        let people = &people;
        self.faces.clear();
        let mine = call.camera().filter(|camera| camera.on_air);
        self.faces.extend(mine.map(|camera| Face { id: None, screen: camera.screen.clone() }));
        self.faces.extend(people.iter().filter_map(|person| {
            person.stream.camera?;
            Some(Face { id: Some(person.id), screen: call.screen(Feed::Camera, person.id)? })
        }));
        let usual = |owner, name: &str, stream| Tile {
            owner,
            name: name.to_owned(),
            stream,
            screen: None,
            picture: None,
            viewers: 0,
            watchers: Vec::new(),
            reduced: false,
            volume: None,
            hushed: false,
            size: self.sizes.get(&owner).copied().unwrap_or(1.0),
        };
        self.tiles.extend(people.iter().filter_map(|person| {
            let stream = person.stream.screen?;
            let screen = call.screen(Feed::Screen, person.id);
            let has_sound = stream.has_sound && screen.is_some();
            let volume =
                has_sound.then(|| self.screen_volumes.get(&person.id).copied().unwrap_or(100));
            let watchers = watching(person, screen.is_some());
            Some(Tile {
                screen,
                volume,
                hushed: self.hushed_screens.contains(&person.id),
                watchers,
                ..usual(Owner::Peer(person.id), &person.name, stream)
            })
        }));
        if let Some((sharing, (stream, reduced))) =
            call.sharing().and_then(|it| Some((it, it.actual()?)))
        {
            let watchers = people.iter().filter(|person| person.watches_me.screen);
            let watchers: Vec<_> = watchers.map(|person| Some(person.id)).collect();
            let viewers = watchers.len();
            self.tiles.push(Tile {
                screen: Some(sharing.mirror.clone())
                    .filter(|mirror| viewers > 0 && mirror.latest().is_some()),
                picture: sharing.choice.picture.clone(),
                viewers,
                watchers,
                reduced,
                ..usual(Owner::Me, "", stream)
            });
        }
        let nickname = &self.settings.interface.nickname;
        let has_screens = !self.tiles.is_empty();
        let volume = |person| Some(volume_of(&self.settings.people, &self.settings.audio, person));
        for face in &self.faces {
            let person = people.iter().find(|person| Some(person.id) == face.id);
            let name = person.map_or(nickname, |person| &person.name);
            let stream = person.and_then(|person| person.stream.camera);
            let stream = stream.or_else(|| mine.and_then(MyCamera::stream));
            let size = face.screen.latest().map_or((0, 0), |frame| frame.size);
            let stream = stream.unwrap_or(Stream { size, fps: 0, has_sound: false });
            self.tiles.push(Tile {
                screen: Some(face.screen.clone()),
                volume: person.and_then(volume),
                ..usual(Owner::Camera(face.id), name, stream)
            });
        }
        // Só com câmeras, quem não ligou a sua aparece ao lado. Com telas, fica embaixo.
        if !has_screens && !self.faces.is_empty() {
            let everyone = std::iter::once((None, nickname, None));
            let others = people.iter().map(|person| (Some(person.id), &person.name, Some(person)));
            for (id, name, person) in everyone.chain(others) {
                if self.faces.iter().any(|face| face.id == id) {
                    continue;
                }
                let stream = Stream { size: (0, 0), fps: 0, has_sound: false };
                let volume = person.and_then(volume);
                self.tiles.push(Tile { volume, ..usual(Owner::Person(id), name, stream) });
            }
        }
        // Quem a pessoa ainda não mudou de lugar vem depois, na ordem de sempre.
        let place = |tile: &Tile| self.order.iter().position(|owner| *owner == tile.owner);
        self.tiles.sort_by_key(|tile| place(tile).unwrap_or(usize::MAX));
        if !self.tiles.iter().any(|tile| Some(tile.owner) == self.focus) {
            self.focus = None;
        }
    }

    fn escape(&mut self) -> Task<Message> {
        if self.tray_window.is_some() {
            return self.close_tray_menu();
        }
        if self.gate.is_some() {
            return self.go(false);
        }
        // Esc desiste da escolha das teclas, e quem percebe é ela.
        if self.recording.is_some() || !self.focused {
            return Task::none();
        }
        if self.menu.take().is_some() || self.picker.take().is_some() {
            return Task::none();
        }
        if self.report.take().is_some()
            || std::mem::take(&mut self.shows_calls)
            || self.guide.take().is_some()
            || self.circle.considering.take().is_some()
            || self.cropping.take().is_some()
            || self.circle.naming.take().is_some()
            || self.forgetting.take().is_some()
            || self.unlinking.take().is_some()
            || self.renaming.take().is_some()
        {
            return Task::none();
        }
        if self.hubs.dialog.take().is_some() || self.hubs.arranging.take().is_some() {
            return Task::none();
        }
        if self.profile.is_none() && self.close_inside() {
            return Task::none();
        }
        if self.profile.is_some() {
            self.close_profile();
            return Task::none();
        }
        if self.full_screen.is_some() {
            return self.set_full_screen(false);
        }
        if self.camera_page.is_some() {
            return self.camera(CameraMessage::Cancel);
        }
        if self.leave_friend() {
            return Task::none();
        }
        if let Some(index) = self.visible_hub()
            && self.hubs.lives[index].talk.chat.enlarged.take().is_some()
        {
            return Task::none();
        }
        if let Some(index) = self.visible_hub()
            && self.hubs.lives[index].stop_rewriting()
        {
            return Task::none();
        }
        if self.talk.chat.enlarged.take().is_some()
            || self.question.take().is_some()
            || std::mem::take(&mut self.leave_menu)
            || std::mem::take(&mut self.audio_menu)
            || std::mem::take(&mut self.share_menu)
            || self.side.take().is_some()
        {
            return Task::none();
        }
        if self.tab.is_some() {
            self.close_settings();
        } else if self.page.take().is_some() || self.focus.take().is_some() {
            // Já voltou um passo.
        } else if matches!(self.stage, Stage::Lobby(..)) {
            self.stage = Stage::Home;
        } else if self.is_hub_shown() {
            return self.hub(HubMessage::Go(None));
        }
        Task::none()
    }

    /// Os campos de texto só são gravados aqui.
    fn close_settings(&mut self) {
        self.stop_recording();
        self.tab = None;
        self.servers_test = None;
        self.carrying = Carry::Idle;
        self.pin_form = None;
        self.logs = None;
        self.persist();
    }

    fn with_room(&self, run: impl FnOnce(&nekoyobu_network::Room)) {
        if let Stage::Call(call) = &self.stage {
            run(call.room());
        }
    }

    fn network(&self) -> Network {
        let (photo, motion) = self.portraits.mine();
        Network {
            identity: self.identity.clone(),
            gateway: None,
            blocked: self.blocked.iter().map(|(key, _)| *key).collect(),
            known: self.known(),
            close: self.close_ones(),
            approval: self.settings.interface.approval,
            wary: false,
            photo,
            motion,
            banner: self.portraits.my_banner(),
            effect: self.portraits.my_effect(),
            reduced: 0,
            stun: [STUN, STUN_TOO].map(str::to_owned).to_vec(),
            meeting: self.servers.clone(),
            pair: false,
            door: None,
            only: None,
            relay: None,
            hidden: false,
            lent: None,
            presence: self.standing().clone(),
            phrase: self.phrase().to_owned(),
            linked: self.computers.linked(),
            rosters: self.computers.rosters(),
        }
    }

    /// Quem não é estranho: os amigos, quem já esteve comigo, eu em outro computador, e quem aceitei.
    fn known(&self) -> Vec<PublicKey> {
        let mut all = known(&self.settings.people, &self.settings.friends);
        all.extend(self.identity.as_ref().map(|identity| identity.key()));
        all.extend(&self.vouched);
        all
    }

    /// Os amigos e quem conferi. Com eles a chamada vai direto, se também me tiverem assim, mesmo onde
    /// os outros só me alcançam pelo servidor. Entre amigos, cada um já conhece o endereço do outro.
    fn close_ones(&self) -> Vec<PublicKey> {
        let friends = self.settings.friends.iter().filter(|it| it.bond == Bond::Friends);
        let friends = friends.map(|it| &it.key);
        let checked = self.settings.people.iter().filter(|it| it.checked).map(|it| &it.key);
        let mut all: Vec<PublicKey> =
            friends.chain(checked).filter_map(|key| key.parse().ok()).collect();
        all.retain(|key| !self.blocked.iter().any(|(blocked, _)| blocked == key));
        all
    }

    /// Imagens de quem não conheço esperam um clique. Entre amigos e nos canais de um servidor, em
    /// que só entra quem foi aceito, elas aparecem.
    fn is_trusted(&self, person: &Person) -> bool {
        if self.talking.is_some() || self.voice.is_some() {
            return true;
        }
        let Some(key) = person.identity else { return false };
        let hex = key.to_string();
        let mut friends = self.settings.friends.iter();
        friends.any(|friend| friend.bond == Bond::Friends && friend.key == hex)
            || !self.newcomers.contains(&person.id)
    }

    /// Estou nesta sala.
    fn is_here(&self, invite: &Invite) -> bool {
        let Stage::Call(call) = &self.stage else { return false };
        call.snapshot.invite.as_ref().is_some_and(|here| here.secret == invite.secret)
    }

    fn heard(&self) -> Heard<'_> {
        Heard { speaking: &self.speaking, silenced: &self.silenced }
    }

    /// A chamada ocupa a tela, em vez de estar no canto.
    fn is_call_large(&self) -> bool {
        matches!(self.stage, Stage::Call(_)) && self.call_place == CallPlace::Large
    }

    /// As imagens da chamada estão à vista nesta janela.
    fn is_call_seen(&self) -> bool {
        self.tab.is_none() && self.is_call_large()
    }

    /// Amplia ou minimiza a chamada.
    fn place_call(&mut self, place: CallPlace) {
        self.call_place = place;
        (self.leave_menu, self.audio_menu, self.share_menu) = (false, false, false);
        self.side = None;
        self.hubs.page = match (place, self.voice_place()) {
            (CallPlace::Large, _) => None,
            (_, Some((index, _))) if self.hubs.page.is_none() && !self.circle.is_large => {
                Some(HubPage::Talk(index))
            }
            _ => self.hubs.page,
        };
    }

    /// Se falo e ouço agora ou, fora de uma chamada, como entro na próxima.
    fn my_mute(&self) -> MuteState {
        if let Stage::Call(call) = &self.stage {
            return call.mute();
        }
        let mut mute = MuteState::new(self.settings.audio.join_muted);
        if self.settings.audio.join_deafened {
            mute.toggle_deafen();
        }
        mute
    }

    fn mini(&self) -> Option<Mini<'_>> {
        let Stage::Call(call) = &self.stage else { return None };
        Some(Mini {
            room: &call.snapshot.room,
            people: call.snapshot.people.len() + 1,
            others: &call.snapshot.people,
            lasted: call.since.elapsed(),
            is_sharing: call.sharing().is_some(),
            place: self.voice_place(),
            is_large: self.call_place == CallPlace::Large,
            heard: self.heard(),
            am_speaking: call.am_speaking(),
        })
    }

    /// A tela inicial está à vista, também com a chamada minimizada.
    fn is_home_seen(&self) -> bool {
        let is_home = !self.is_call_large() && !matches!(self.stage, Stage::Lobby(..));
        is_home && self.hubs.page.is_none() && self.tab.is_none() && !self.away
    }

    /// Um servidor está à vista, também com a chamada minimizada.
    fn is_hub_shown(&self) -> bool {
        self.hubs.page.is_some() && self.tab.is_none() && !matches!(self.stage, Stage::Lobby(..))
    }

    pub(crate) fn home(&self) -> Home<'_> {
        Home {
            t: self.t(),
            servers: &self.settings.servers,
            hubs: &self.hubs,
            dark: self.tone().is_dark(),
            nickname: &self.settings.interface.nickname,
            portraits: &self.portraits,
            invite: &self.invite,
            bad_invite: self.bad_invite,
            pasted: self.pasted,
            rooms: &self.settings.rooms,
            now: now(),
            forgetting: self.forgetting,
            renaming: self.renaming.as_ref().map(|(index, name)| (*index, name.as_str())),
            me: self.identity.as_ref().map(|identity| identity.key()),
            open: &self.open_rooms,
            here: self.saved_as.as_deref().filter(|_| matches!(self.stage, Stage::Call(_))),
            friends: self.friends_view(),
            game: self.suggested_game().filter(|_| self.settings.video.suggest_games),
            mood: self.mood(),
            phrase: self.phrase(),
            mute: self.my_mute(),
            group_volume: self.settings.sounds.group,
            music_volume: self.settings.sounds.music,
            only_friends: self.settings.interface.only_friends,
            blurs: self.settings.interface.blur_talks,
            mini: self.mini(),
            known: &self.settings.people,
            online: self.people_online(),
            friends_leave: self.leaving.friends.is_some(),
        }
    }

    /// Desiste de escolher teclas, se estava escolhendo.
    fn stop_recording(&mut self) {
        self.robbed = None;
        if let Some((_, cancelled)) = self.recording.take() {
            cancelled.store(true, Ordering::Relaxed);
        }
    }

    fn shortcut(&mut self, action: Action, on: bool) -> Task<Message> {
        // Escrevendo aqui, uma letra é uma letra.
        let has_fields = self.side.is_some() || self.tab.is_some() || self.hubs.page.is_some();
        let is_writing = self.focused && has_fields;
        let is_letter =
            action.combo(&self.settings.shortcuts).is_some_and(|combo| combo.is_typing());
        if on && is_writing && is_letter {
            return Task::none();
        }
        match (action, on) {
            (Action::Talk, _) => {
                if let Stage::Call(call) = &mut self.stage {
                    call.hold_to_talk(on);
                }
            }
            (Action::ToggleMic, true) => return self.update(Message::ToggleMic),
            (Action::ToggleDeafen, true) => return self.update(Message::ToggleDeafen),
            (_, false) => {}
        }
        Task::none()
    }

    fn apply_audio(&self) {
        let audio = &self.settings.audio;
        if let Some(engine) = self.engine() {
            engine.set_microphone(audio.input_volume, audio.auto_gain);
            engine.set_output_volume(audio.output_volume);
            engine.set_cleaning(audio.cancel_echo, audio.reduce_noise);
            engine.set_threshold(audio.threshold.map(f32::from));
            engine.set_even_voices(audio.even_voices);
        }
    }

    const fn engine(&self) -> Option<&Engine> {
        match &self.stage {
            Stage::Home => None,
            Stage::Lobby(waiting) => Some(&waiting.engine),
            Stage::Call(call) => Some(call.engine()),
        }
    }

    fn persist(&mut self) {
        let saved = self.store.as_ref().is_some_and(|store| store.save(&self.settings).is_ok());
        self.not_saved = !saved;
    }

    /// Com o áudio total desligado, só a confirmação dele toca.
    fn play(&mut self, cue: Cue) {
        let deafened = matches!(&self.stage, Stage::Call(call) if call.mute().is_deafened());
        let is_held = self.is_busy() && interrupts(cue);
        if !self.settings.sounds.enabled || is_held || (deafened && cue != Cue::DeafenOn) {
            return;
        }
        if let Some(cues) = &mut self.cues {
            cues.play(cue);
        }
    }

    fn list_devices(&mut self) {
        let list = |flow, default: &str| {
            let default = DeviceChoice { id: None, name: default.to_owned() };
            let found = devices(flow).unwrap_or_default();
            let found = found.into_iter().map(|d| DeviceChoice { id: Some(d.id), name: d.name });
            std::iter::once(default).chain(found).collect()
        };
        let default = self.t().lobby.system_default;
        self.inputs = list(Flow::Input, default);
        self.outputs = list(Flow::Output, default);
    }

    fn open_settings(&mut self, tab: Tab) {
        self.cards = nekoyobu_video::cards();
        self.list_devices();
        self.starts = nekoyobu_window::starts_with_system();
        self.tab = Some(tab);
    }

    /// A sala guardada com este convite.
    fn saved_goal(&self, invite: &Invite) -> Option<Goal> {
        let same = |goal: &Goal| matches!(goal, Goal::Reopen(key, _) if key.invite == *invite);
        self.settings.rooms.iter().filter_map(reopening).find(same)
    }

    /// Escolhe a imagem de um servidor, com o mesmo recorte da foto de perfil.
    fn choose_image(&mut self, key: PublicKey, of: Option<Sign>) -> Task<Message> {
        self.image_for = of.map_or(ImageFor::Server(key), |of| ImageFor::Sign(key, of));
        self.photo(PhotoMessage::Choose)
    }

    /// O canal que vai ter a imagem sendo recortada, para mostrar como ele fica.
    fn cropped_channel(&self) -> Option<crop::Channel> {
        let ImageFor::Sign(key, of) = self.image_for else { return None };
        let state = &self.hubs.lives.iter().find(|it| it.state.key == Some(key))?.state;
        let (name, is_voice) = match of {
            Sign::Text(id) => (&state.channels.iter().find(|it| it.id == id)?.name, false),
            Sign::Voice(id) => (&state.voices.iter().find(|it| it.id == id)?.name, true),
            Sign::Server => return None,
        };
        Some(crop::Channel { name: name.clone(), is_voice })
    }

    fn photo(&mut self, message: PhotoMessage) -> Task<Message> {
        match message {
            PhotoMessage::Choose | PhotoMessage::ChooseBanner => {
                let chosen = dialog(self.main, |dialog| {
                    dialog.add_filter("PNG, JPEG, WebP, GIF", pictures::KINDS).pick_file()
                });
                return chosen.and_then(|file| {
                    let path = file.path().to_owned();
                    Task::done(Message::Photo(PhotoMessage::Picked(path)))
                });
            }
            // Uma animada vai como está: recortar perderia os quadros.
            PhotoMessage::Picked(path) if self.image_for == ImageFor::Sticker => {
                let data = self.store.as_ref().and_then(Store::folder);
                return in_background(move || {
                    if stickers::is_moving(&path) {
                        let kept = data.and_then(|data| stickers::keep_file(&data, &path).ok());
                        return PhotoMessage::Stuck(kept);
                    }
                    PhotoMessage::Opened(portraits::open(&path).map(Arc::new))
                })
                .map(|done| Message::Photo(done.unwrap_or(PhotoMessage::Opened(None))));
            }
            PhotoMessage::Picked(path) => {
                return in_background(move || portraits::open(&path).map(Arc::new))
                    .map(|draft| Message::Photo(PhotoMessage::Opened(draft.flatten())));
            }
            PhotoMessage::Opened(Some(draft)) => {
                self.bad_photo = false;
                let shape = match self.image_for {
                    ImageFor::Me | ImageFor::Server(_) => Shape::Square,
                    ImageFor::Banner => Shape::Wide,
                    ImageFor::Sign(_, of) => shape_of(of),
                    ImageFor::Sticker => Shape::Sticker,
                };
                let cut = Cut::new(shape);
                let is_whole = shape == Shape::Sticker;
                let cut = if is_whole { cut.whole(draft.size) } else { cut };
                self.cropping = Some((draft, cut));
                return self.sample_sticker();
            }
            PhotoMessage::Cut(cut) => {
                if let Some((_, now)) = &mut self.cropping {
                    *now = cut;
                }
                return self.sample_sticker();
            }
            PhotoMessage::Look(look) => {
                let old = std::mem::replace(&mut self.making.look, look);
                if let Some((draft, cut)) = &mut self.cropping
                    && old.form != look.form
                {
                    // Em um formato, a imagem o preenche; senão, aparece inteira.
                    let start = Cut::new(cut.shape);
                    let is_whole = look.form == stickers::Form::Whole;
                    *cut = if is_whole { start.whole(draft.size) } else { start };
                }
                return self.sample_sticker();
            }
            PhotoMessage::Sample(sample) => return self.sampled(sample),
            PhotoMessage::Stuck(path) => return self.stuck(path.as_deref()),
            PhotoMessage::Use if self.image_for == ImageFor::Sticker => {
                if let Some((draft, cut)) = self.cropping.take() {
                    return self.make_sticker(draft, cut);
                }
            }
            PhotoMessage::Cancel => self.cropping = None,
            PhotoMessage::Use => {
                let Some((draft, cut)) = self.cropping.take() else { return Task::none() };
                return in_background(move || portraits::make(&draft, cut))
                    .map(|photo| Message::Photo(PhotoMessage::Made(photo.flatten())));
            }
            PhotoMessage::Opened(None) | PhotoMessage::Made(None) => {
                self.bad_photo = true;
                self.news = Topic::Trouble.tell(self.t().settings.photo_bad);
            }
            PhotoMessage::Made(Some(made)) => match self.image_for {
                ImageFor::Server(key) => return self.send_image(key, None, made),
                ImageFor::Sign(key, of) => return self.send_image(key, Some(of), made),
                ImageFor::Me | ImageFor::Sticker => self.change_photo(Some(made)),
                ImageFor::Banner => self.change_banner(Some(made)),
            },
            PhotoMessage::Remove => self.change_photo(None),
            PhotoMessage::RemoveBanner => self.change_banner(None),
            PhotoMessage::Effect(ready) => self.change_effect(ready.and_then(Ready::made)),
            PhotoMessage::ChooseEffect => {
                let chosen = dialog(self.main, |dialog| {
                    dialog.add_filter("GIF, WebP, PNG", pictures::KINDS).pick_file()
                });
                return chosen.and_then(|file| {
                    let path = file.path().to_owned();
                    in_background(move || crate::effect::make(&path))
                        .map(|made| Message::Photo(PhotoMessage::MadeEffect(made.flatten())))
                });
            }
            PhotoMessage::MadeEffect(Some(made)) => self.change_effect(Some(made)),
            PhotoMessage::MadeEffect(None) => {
                self.news = Topic::Trouble.tell(self.t().settings.photo_bad);
            }
            PhotoMessage::Template => {
                let chosen = dialog(self.main, |dialog| {
                    dialog.set_file_name("modelo.png").add_filter("PNG", &["png"]).save_file()
                });
                return chosen.and_then(|file| {
                    let path = file.path().to_owned();
                    in_background(move || {
                        crate::effect::template().is_some_and(|it| std::fs::write(path, it).is_ok())
                    })
                    .map(|done| Message::Photo(PhotoMessage::TemplateSaved(done == Some(true))))
                });
            }
            PhotoMessage::TemplateSaved(done) => {
                let t = self.t();
                let words = if done { t.settings.effect_saved } else { t.hub.export_failed };
                self.news = Topic::done(done).tell(words);
            }
        }
        Task::none()
    }

    fn change_photo(&mut self, made: Option<Made>) {
        self.bad_photo = false;
        let (photo, motion) = made.map_or((None, None), |made| (Some(made.photo), made.motion));
        let save = |store: &Store| store.save_photo(photo.as_deref(), motion.as_deref());
        let saved = self.store.as_ref().map(save);
        self.not_saved |= saved.is_some_and(|saved| saved.is_err());
        self.portraits.set(None, photo.map(Into::into), motion.map(Into::into));
        let (photo, motion) = self.portraits.mine();
        self.with_room(|room| room.set_photo(photo.clone(), motion.clone()));
        self.circle.set_me(&self.settings.interface.nickname, &self.portraits);
    }

    fn change_banner(&mut self, made: Option<Made>) {
        self.bad_photo = false;
        let (still, motion) = made.map_or((None, None), |made| (Some(made.photo), made.motion));
        let save = |store: &Store| store.save_banner(still.as_deref(), motion.as_deref());
        let saved = self.store.as_ref().map(save);
        self.not_saved |= saved.is_some_and(|saved| saved.is_err());
        let banner = Look { still: still.map(Into::into), motion: motion.map(Into::into) };
        self.portraits.set_banner(None, banner.clone());
        self.with_room(|room| room.set_banner(banner.clone()));
        self.circle.set_me(&self.settings.interface.nickname, &self.portraits);
    }

    fn change_effect(&mut self, made: Option<Made>) {
        let (still, motion) = made.map_or((None, None), |made| (Some(made.photo), made.motion));
        let save = |store: &Store| store.save_effect(still.as_deref(), motion.as_deref());
        let saved = self.store.as_ref().map(save);
        self.not_saved |= saved.is_some_and(|saved| saved.is_err());
        let effect = Look { still: still.map(Into::into), motion: motion.map(Into::into) };
        self.portraits.set_effect(None, effect.clone());
        self.with_room(|room| room.set_effect(effect.clone()));
        self.circle.set_me(&self.settings.interface.nickname, &self.portraits);
    }

    /// Eu criei esta sala.
    fn is_mine(&self, owner: Option<PublicKey>) -> bool {
        owner.is_some() && owner == self.identity.as_ref().map(|identity| identity.key())
    }

    /// Guarda a sala desta chamada, para voltar outro dia. `leaving` marca a hora da saída.
    fn remember_room(&mut self, leaving: bool) {
        let Stage::Call(call) = &self.stage else { return };
        // Um canal de voz está no servidor dele, não entre as salas.
        if self.voice.is_some() {
            return;
        }
        let snapshot = &call.snapshot;
        let Some(key) = snapshot.key.clone() else { return };
        let is_mine = self.is_mine(snapshot.owner);
        let passing = snapshot.keeping == Keeping::Nobody;
        // Só para voltar depois de uma atualização, se quem criou não quis guardar.
        if passing && !self.updating {
            return;
        }
        // Quem não pode abrir a sala nem guarda com o que ela se abre.
        let only_owner = snapshot.keeping == Keeping::Owner;
        let pass = if only_owner && !is_mine { SavedRoom::LOCKED.to_owned() } else { key.pass };
        let key = RoomKey { pass, ..key }.to_string();
        let was_asked = is_mine && self.created;
        let rooms = &mut self.settings.rooms;
        // O mesmo convite é a mesma sala, mesmo que a regra de quem a abre tenha mudado.
        let invite = |key: &str| {
            let (invite, _) = key.rsplit_once(' ')?;
            Some(brand::bare_invite(invite).unwrap_or(invite).to_owned())
        };
        let known = |room: &SavedRoom| {
            invite(&room.key) == invite(&key) || self.saved_as.as_ref() == Some(&room.key)
        };
        let position = rooms.iter().position(known);
        // Sem um pedido para guardar, a sala em que ninguém esteve não faz falta.
        if position.is_none() && snapshot.people.is_empty() && !self.invited && !was_asked {
            return;
        }
        let old = position.map(|index| rooms[index].clone()).unwrap_or_default();
        let mut people = old.people.clone();
        for person in snapshot.people.iter().filter(|person| !old.people.contains(&person.name)) {
            people.insert(0, person.name.clone());
        }
        people.truncate(SavedRoom::MOST_PEOPLE);
        let mut keys = old.keys.clone();
        for key in snapshot.people.iter().filter_map(|person| person.identity) {
            let key = key.to_string();
            if !keys.contains(&key) {
                keys.insert(0, key);
            }
        }
        keys.truncate(SavedRoom::MOST_PEOPLE);
        let is_first = self.saved_as.is_none();
        let last = if is_first || leaving { now() } else { old.last };
        let room = SavedRoom {
            name: snapshot.room.clone(),
            people,
            keys,
            last,
            key,
            favorite: old.favorite,
            // Quem já se sabe que é o dono não muda porque outro anfitrião disse.
            owner: old.owner.clone().or_else(|| snapshot.owner.map(|key| key.to_string())),
            only_owner,
            // Fixada, ela fica mesmo que desta vez fosse só de passagem.
            passing: passing && !old.favorite,
        };
        self.saved_as = Some(room.key.clone());
        let before = rooms.clone();
        if let Some(index) = position {
            rooms.remove(index);
        }
        // Uma fixada continua no lugar dela. As recentes começam pela última.
        let place = position.filter(|_| room.favorite).unwrap_or(0);
        rooms.insert(place, room);
        self.settings.sort_rooms();
        if self.settings.rooms != before {
            self.persist();
        }
    }

    /// Vai à tela que confere o som e a câmera ou, para quem a dispensou, direto à sala.
    /// Estando em uma chamada, pergunta antes de trocar.
    fn begin(&mut self, goal: Goal) {
        if matches!(self.stage, Stage::Call(_)) {
            let name = match &goal {
                Goal::Reopen(_, about) => Some(about.name.clone()),
                Goal::Create | Goal::Join(_) => None,
            };
            return self.ask_switch(name, hubs::Place::Room(Box::new(goal)));
        }
        self.go_to(goal);
    }

    fn go_to(&mut self, goal: Goal) {
        self.prepare(goal);
        if self.settings.interface.skip_lobby && matches!(self.stage, Stage::Lobby(_)) {
            self.enter();
        }
    }

    fn prepare(&mut self, goal: Goal) {
        self.settings.interface.nickname = clean_name(&self.settings.interface.nickname);
        if self.settings.interface.nickname.is_empty() {
            return;
        }
        // Uma chamada de cada vez.
        if matches!(self.stage, Stage::Call(_)) {
            self.close_call(false);
        }
        self.hubs.page = None;
        self.persist();
        self.notice = None;
        (self.forgetting, self.renaming) = (None, None);
        self.list_devices();
        self.guests_open = match &goal {
            Goal::Reopen(_, about) => about.keeping != Keeping::Owner,
            _ => self.settings.interface.guests_reopen,
        };
        let audio = &self.settings.audio;
        match Engine::start(audio.input.clone(), audio.output.clone()) {
            Ok(engine) => {
                self.stage = Stage::Lobby(Box::new(Waiting {
                    goal: Arc::new(goal),
                    engine,
                    cameras: CameraPage::default(),
                    has_looked: false,
                    wants_camera: false,
                    camera: None,
                }));
            }
            Err(error) => self.notice = Some((self.t().end.failed)(&error.to_string())),
        }
        self.apply_audio();
        self.watch_firewall();
    }

    /// Vê em quais das salas salvas há gente, enquanto a pessoa olha para elas.
    fn follow_rooms(&mut self) -> Task<Message> {
        let is_seen = self.is_home_seen() && self.focused;
        if !is_seen || self.rooms_seen.is_some_and(|at| at.elapsed() < ROOMS) {
            return Task::none();
        }
        self.rooms_seen = Some(Instant::now());
        let keys = self.settings.rooms.iter().take(MOST_ROOMS).map(|room| room.key.clone());
        let (keys, servers): (Vec<_>, _) = (keys.collect(), self.servers.clone());
        in_background(move || {
            let is_open = |key: &String| {
                let invite = key.split_whitespace().next().and_then(|it| it.parse::<Invite>().ok());
                invite.is_some_and(|it| is_open(&servers, &it.secret) == Some(true))
            };
            keys.into_iter().filter(is_open).collect::<HashSet<_>>()
        })
        .and_then(|open| Task::done(Message::RoomsOpen(open)))
    }

    /// Passa a acompanhar o firewall, a partir da próxima volta.
    fn watch_firewall(&mut self) {
        self.firewall_watch = Instant::now().checked_sub(FIREWALL);
    }

    fn ask_firewall(&mut self) {
        self.firewall_ask = nekoyobu_window::ask_firewall().map(|door| (door, Instant::now()));
    }

    fn hear_firewall(&mut self, state: Firewall) {
        self.firewall = state;
        match state {
            // Nada mais a esperar.
            Firewall::Open => (self.firewall_watch, self.firewall_ask) = (None, None),
            // Olhar as preferências não é motivo para uma pergunta aparecer.
            Firewall::Unasked
                if self.firewall_watch.is_some()
                    && self.firewall_ask.is_none()
                    && !matches!(self.stage, Stage::Home) =>
            {
                self.ask_firewall();
            }
            _ => {}
        }
    }

    /// Consulta de tempos em tempos, até a pessoa permitir ou desistir.
    fn follow_firewall(&mut self) -> Task<Message> {
        let is_waiting =
            matches!(self.stage, Stage::Lobby(..)) || self.tab == Some(Tab::Connection);
        if self.firewall_ask.as_ref().is_some_and(|(_, since)| since.elapsed() > PATIENCE) {
            // A pergunta já apareceu, ou o Windows não a faz neste computador.
            (self.firewall_ask, self.firewall_watch) = (None, None);
        }
        if !is_waiting && self.firewall_ask.is_none() {
            return Task::none();
        }
        if self.firewall_watch.is_none_or(|at| at.elapsed() < FIREWALL) {
            return Task::none();
        }
        self.firewall_watch = Some(Instant::now());
        in_background(nekoyobu_window::firewall)
            .and_then(|state| Task::done(Message::Firewall(state)))
    }

    fn enter(&mut self) {
        self.settings.interface.nickname = clean_name(&self.settings.interface.nickname);
        let name = self.settings.interface.nickname.clone();
        if name.is_empty() {
            return;
        }
        self.persist();
        let Stage::Lobby(waiting) = std::mem::replace(&mut self.stage, Stage::Home) else {
            return;
        };
        let Waiting { goal, engine, camera, .. } = *waiting;
        let muted = self.settings.audio.join_muted;
        (self.saved_as, self.invited, self.created) = (None, false, false);
        self.talk.journal.begin();
        self.met.clear();
        self.pings = Pings::default();
        for all in [&mut self.doubted, &mut self.newcomers, &mut self.unproven] {
            all.clear();
        }
        self.strange = None;
        self.went = Some(Goal::clone(&goal)).filter(|goal| matches!(goal, Goal::Reopen(..)));
        let room_name = clean_name(&std::mem::take(&mut self.room_name));
        let call = match Arc::unwrap_or_clone(goal) {
            Goal::Join(invite) => Ok(Call::join(engine, invite, &name, muted, self.network())),
            Goal::Reopen(key, about) => {
                let mut about = about;
                if let Some(lent) = &key.invite.lent {
                    self.lend(lent);
                }
                // A regra da minha sala pode ter mudado agora.
                if self.is_mine(about.owner) && about.keeping != Keeping::Nobody {
                    about.keeping = self.keeping();
                }
                let mut network = self.call_network();
                // Em um canal, quem confere é o servidor.
                network.wary = self.voice.is_none();
                network.known.extend(about.owner);
                Ok(Call::reopen(engine, (key, about), &name, muted, network))
            }
            Goal::Create => {
                let usual = || (self.t().room.name)(&name);
                let room = if room_name.is_empty() { usual() } else { room_name };
                let keep = self.settings.interface.keep_rooms && !self.rings.is_private;
                self.created = keep;
                let keeping = if keep { self.keeping() } else { Keeping::Nobody };
                let about = About { keeping, ..room.as_str().into() };
                // Com um servidor meu que sirva, ninguém da sala vê o IP de ninguém. Entre dois
                // amigos não muda nada: os computadores deles já estão ligados direto.
                let lent = if self.rings.is_private { None } else { self.new_lent() };
                Call::host(engine, &name, about, muted, Network { lent, ..self.network() })
            }
        };
        match call {
            Ok(mut call) => {
                call.set_push_to_talk(self.settings.shortcuts.push_to_talk);
                if let Some(camera) = camera {
                    call.bring_camera(camera);
                }
                if self.settings.audio.join_deafened {
                    call.toggle_deafen();
                }
                self.stage = Stage::Call(Box::new(call));
                self.call_place = CallPlace::Large;
            }
            Err(error) => self.notice = Some((self.t().end.failed)(&error)),
        }
    }

    const fn keeping(&self) -> Keeping {
        if self.guests_open { Keeping::Everyone } else { Keeping::Owner }
    }

    /// Volta ao início. `for_all` encerra a sala dos outros também.
    fn close_call(&mut self, for_all: bool) {
        self.remember_room(true);
        self.call_off();
        self.awake = None;
        // Os outros podem ter ficado lá. O servidor leva um instante para saber.
        self.rooms_seen = (Instant::now() + Duration::from_secs(2)).checked_sub(ROOMS);
        self.told.clear();
        self.copied = None;
        self.question = None;
        self.leave_menu = false;
        self.audio_menu = false;
        self.share_menu = false;
        self.side = None;
        // O registro continua: dele ainda pode sair uma denúncia.
        let journal = std::mem::take(&mut self.talk.journal);
        self.talk = Talk::new(journal);
        self.news = None;
        self.speaking.clear();
        self.silenced.clear();
        self.menu = None;
        self.order.clear();
        self.sizes.clear();
        self.screen_volumes.clear();
        self.hushed_screens.clear();
        self.pip_shows = None;
        self.page = None;
        self.camera_page = None;
        self.focus = None;
        self.tiles.clear();
        self.faces.clear();
        if let Stage::Call(call) = std::mem::replace(&mut self.stage, Stage::Home) {
            // A despedida leva um instante. A tela não espera.
            std::thread::spawn(move || if for_all { call.close() } else { call.leave() });
        }
        self.leave_voice();
    }

    fn tick(&mut self) -> Task<Message> {
        if let Status::Downloading(_, percent) = &mut self.update {
            *percent = update::progress();
        }
        self.follow_call();
        let friends =
            Task::batch([self.follow_friends(), self.follow_firewall(), self.follow_rooms()]);
        let rings = self.follow_calls();
        self.follow_hubs();
        self.follow_looks();
        self.follow_sounds();
        self.follow_music();
        self.follow_speech();
        self.follow_reminders();
        let friends = Task::batch([
            friends,
            rings,
            self.follow_shelves(),
            self.look_for_cameras(),
            self.follow_game(),
            self.follow_tune(),
            self.follow_mood(),
            self.follow_unlinked(),
            self.follow_elsewhere(),
            self.follow_lender(),
        ]);
        self.follow_voice();
        self.follow_faces();
        self.talk.journal.stamp(false);
        self.circle.lives.values().for_each(|live| live.talk.journal.stamp(false));
        self.follow_portraits();
        self.portraits.follow_focus(Instant::now());
        self.rest_stickers();
        self.follow_profile();
        self.remember_room(false);
        self.refresh_tiles();
        self.follow_awake();
        let friends = Task::batch([friends, self.follow_overlay()]);
        let files = Task::batch([friends, self.follow_files(), self.call_attention()]);
        if std::mem::take(&mut self.outdated) {
            self.downloads = true;
            return Task::batch([files, self.look_for_update()]);
        }
        if !self.talk.arrived.is_empty() {
            return Task::batch([files, self.open_pictures()]);
        }
        // A tela que estava cheia acabou.
        if self.full_screen.is_some() && self.focus.is_none() {
            return Task::batch([files, self.set_full_screen(false)]);
        }
        files
    }

    /// As fotos de quem está na sala e dos amigos. De quem está bloqueado, nem isso aparece.
    fn follow_portraits(&mut self) {
        let known = &self.settings.people;
        let here = match &self.stage {
            Stage::Call(call) => &call.snapshot.people[..],
            _ => &[],
        };
        let here = here.iter().filter(|person| !is_blocked(known, person));
        let shown: Vec<_> = here.chain(self.circle.people()).cloned().collect();
        self.portraits.follow(&shown);
        let lives = &self.circle.lives;
        let tune = |key: &PublicKey| lives.get(key).and_then(crate::friends::Live::listening);
        for key in lives.keys() {
            let cover = tune(key).and_then(|it| it.cover.clone());
            self.portraits.set_cover(Some(*key), cover);
            let game = lives.get(key).and_then(crate::friends::Live::playing);
            self.portraits.set_icon(Some(*key), game.and_then(|game| game.icon.clone()));
        }
        self.portraits.keep_covers(|key| tune(key).is_some());
        self.portraits.keep_icons(|key| lives.contains_key(key));
    }

    /// Quem assiste ou compartilha pode passar horas sem tocar no mouse.
    fn wants_awake(&self) -> Option<Awake> {
        let Stage::Call(call) = &self.stage else { return None };
        let is_video = |tile: &Tile| tile.owner != Owner::Me && tile.screen.is_some();
        let is_playing = || {
            self.talk
                .showing
                .as_ref()
                .is_some_and(|film| film.screen().is_some() && !film.state().paused)
        };
        let is_seen = call.sharing().is_some() || self.tiles.iter().any(is_video) || is_playing();
        Some(if is_seen { Awake::Screen } else { Awake::Computer })
    }

    fn follow_awake(&mut self) {
        let wanted = self.wants_awake();
        if self.awake.as_ref().map(|(level, _)| *level) != wanted {
            // O novo pedido vem antes de soltar o antigo.
            self.awake = wanted.map(|level| (level, Keeper::new(level)));
        }
    }

    fn follow_call(&mut self) {
        if self.copied.is_some_and(|at| at.elapsed() > COPIED) {
            self.copied = None;
        }
        if self.news.as_ref().is_some_and(|(_, since)| since.at.elapsed() > NEWS) {
            self.news = None;
        }
        let has_pip = self.pip().is_some();
        let (is_seen, hushed) = ((self.is_call_seen() || has_pip) && !self.away, self.hushed());
        let Stage::Call(call) = &mut self.stage else { return };
        call.follow_key();
        // A janelinha flutuante também mostra as imagens.
        call.set_away(!is_seen && self.float.is_none());
        let events = call.refresh();
        let known = &self.settings.people;
        let hidden = call.snapshot.people.iter().filter(|person| is_blocked(known, person));
        let hidden: Vec<_> = hidden.map(|person| (person.id, person.watched)).collect();
        for (id, watched) in hidden {
            for feed in Feed::ALL.into_iter().filter(|feed| watched[*feed]) {
                call.watch(feed, id, false);
            }
        }
        call.follow_reductions();
        let trouble = call.follow_share();
        let video = &self.settings.video;
        let camera_trouble = call.follow_camera(video.upload * 1_000_000, &share::device(video));
        self.speaking.clear();
        self.silenced.clear();
        let people = &call.snapshot.people;
        self.talk.journal.follow(&call.snapshot.room, people);
        self.pings.follow(people, Instant::now());
        let mut has_new = false;
        for person in people.iter().filter(|person| person.unproven) {
            if self.unproven.insert(person.id) {
                let text = (self.language.texts().room.unproven)(&person.name);
                self.news = Topic::Trouble.tell(text);
            }
        }
        for person in people {
            if person.identity.is_none() || !self.met.insert(person.id) {
                continue;
            }
            let Settings { people, audio, .. } = &mut self.settings;
            let meeting = meet(people, person, audio, now());
            if meeting != Some(Meeting::Known) {
                self.newcomers.insert(person.id);
                has_new = true;
            }
            if meeting == Some(Meeting::SameName) {
                self.doubted.insert(person.id);
                let text = (self.language.texts().room.doubt)(&person.name);
                self.news = Topic::Trouble.tell(text);
            }
        }
        let mut unheard = HashSet::new();
        for person in people {
            // Quem entra já chega no volume de sempre. Calado pela administração, ninguém o ouve.
            let is_hushed = person.identity.is_some_and(|key| hushed.contains(&key));
            let volume = if is_hushed || is_blocked(&self.settings.people, person) {
                0
            } else {
                volume_of(&self.settings.people, &self.settings.audio, person)
            };
            call.set_voice_volume(person.id, volume);
            if volume == 0 {
                unheard.insert(person.id);
                if !is_hushed && !is_blocked(&self.settings.people, person) {
                    self.silenced.push(person.id);
                }
            }
        }
        self.speaking.extend(people.iter().map(|p| p.id).filter(|id| call.is_speaking(*id)));
        call.set_unheard(unheard);
        if has_new {
            let known = self.known();
            self.with_room(|room| room.set_known(known.clone()));
        }
        if let Some(trouble) = trouble {
            let t = &self.t().share;
            let text = match &trouble {
                Trouble::Gone => t.gone.to_owned(),
                Trouble::Failed(reason) => (t.failed)(reason),
                Trouble::Silent(reason) => (t.sound_failed)(reason),
            };
            self.news = Topic::Trouble.tell(text);
            if !matches!(trouble, Trouble::Silent(_)) {
                self.play(Cue::ScreenStopSelf);
            }
        }
        if let Some(trouble) = camera_trouble {
            self.news = Topic::Trouble.tell(explain(self.t(), &trouble));
            self.play(Cue::CameraOffSelf);
        }
        for event in events {
            match event {
                Event::ShareStarted(Feed::Screen, _) => self.play(Cue::ScreenStartPeer),
                Event::ShareEnded(Feed::Screen, _) => self.play(Cue::ScreenStopPeer),
                Event::ShareStarted(Feed::Camera, _) => self.play(Cue::CameraOnPeer),
                Event::ShareEnded(Feed::Camera, _) => self.play(Cue::CameraOffPeer),
                Event::KeyframeWanted(_) => {}
                Event::Entered => self.play(Cue::CallJoinSelf),
                Event::Joined(_) => self.play(Cue::CallJoinPeer),
                Event::Left(id) => {
                    if let Stage::Call(call) = &self.stage {
                        self.talk.journal.left(&call.snapshot.room, id);
                    }
                    self.play(Cue::CallLeavePeer);
                }
                // Quem recebia os outros deixou o servidor. A conversa recomeça sem ele.
                Event::Over(End::Closed) if self.voice_place().is_some() => {
                    let place = self.voice_place();
                    self.close_call(false);
                    if let Some((index, channel)) = place {
                        self.enter_voice(index, channel);
                    }
                    return;
                }
                Event::Over(End::Stranger { name, key: Some(key) }) => {
                    let goal = self.went.take();
                    self.play(Cue::JoinRequest);
                    self.close_call(false);
                    self.strange = goal.map(|goal| Strange { goal, name, key });
                    return;
                }
                Event::Over(end) => {
                    if end == End::Removed {
                        // O que está guardado não abre mais nada.
                        let gone = self.saved_as.take();
                        self.settings.rooms.retain(|room| Some(&room.key) != gone.as_ref());
                        if let Stage::Call(call) = &mut self.stage {
                            call.snapshot.key = None;
                        }
                        self.persist();
                    }
                    self.play(Cue::CallEnded);
                    self.notice = self.explain(&end);
                    // Pode ser que a versão antiga seja a minha.
                    self.outdated = self.settings.interface.auto_update
                        && end == End::Refused(Refusal::Version);
                    self.close_call(false);
                    return;
                }
                Event::Arrived => {
                    self.is_calling |= !self.focused;
                    self.play(Cue::JoinRequest);
                }
                // Em um canal, ninguém manda na sala.
                Event::HostChanged(_) if self.voice.is_some() => {}
                Event::HostChanged(id) => {
                    self.play(Cue::MessageGroup);
                    self.news =
                        self.new_host(id).and_then(|text| Topic::Room.lead(text, Lead::People));
                }
                event => self.hear(event),
            }
        }
    }

    /// O que chega na conversa: mensagens, arquivos e as provas deles.
    fn hear(&mut self, event: Event) {
        match event {
            Event::Listed(key, roster) => self.heard_list(key, *roster),
            Event::Unlinked(roster) => self.heard_unlinked(&roster),
            Event::Clipped { by, of } => self.heard_clip(by, of),
            Event::Typing(from) => {
                let line = line(&self.stage, (&self.circle, &self.hubs), self.talking);
                let people = line.map_or(&[][..], |(_, snapshot)| &snapshot.people);
                let who = people.iter().find(|person| person.id == from);
                let is_blocked = |key| self.blocked.iter().any(|(blocked, _)| *blocked == key);
                let who = who.filter(|person| !person.identity.is_some_and(is_blocked));
                if let Some(name) = who.map(|person| person.name.clone()) {
                    self.talk.chat.hear_writing(from, name);
                }
            }
            Event::Said { from, number, text, private, proof } => {
                self.talk.chat.stop_writing(from);
                self.note_said(from, private, text.clone(), proof);
                self.hear_message((from, number), text, private, None);
            }
            Event::Spoke { to, proof } => {
                if let (Content::Text(text), Some(who)) =
                    (proof.statement.content.clone(), self.myself())
                {
                    let to = to.and_then(|to| self.talk.journal.who(to).cloned());
                    self.note(What::Said { who, to, text, proof: Some(proof) });
                }
            }
            Event::FileProven { proof, .. } => self.note(What::Proven(proof)),
            Event::Previewed { from, number, mut preview } => {
                let snapshot = match &self.stage {
                    Stage::Call(call) => Some(&call.snapshot),
                    _ => None,
                };
                let person =
                    snapshot.and_then(|it| it.people.iter().find(|person| person.id == from));
                // De quem não conheço, só o título.
                if self.talking.is_none() && !person.is_some_and(|it| self.is_trusted(it)) {
                    preview.picture = None;
                }
                self.talk.chat.show_preview(Some(from), number, &preview);
            }
            Event::FileOffered { id, name, size, private, group } => {
                if let Some(from) = id.owner {
                    let who = self.talk.journal.who(from).cloned();
                    let to = private.then(|| self.myself()).flatten();
                    if let Some(who) = who {
                        let (number, name) = (id.number, name.clone());
                        self.note(What::File { who, to, number, name, size });
                    }
                    let said = (from, if group == 0 { id.number } else { group });
                    self.hear_message(said, String::new(), private, Some((id, name, size)));
                }
            }
            Event::FileKept(id) => {
                let card = self.talk.chat.file(id);
                let is_picture = card.is_some_and(|it| it.picture.is_some());
                let is_passing = card.is_some_and(|it| it.passing);
                let transfer = |snapshot: &Snapshot| {
                    let mut all = snapshot.transfers.iter();
                    all.find(|it| it.id == id && it.path.is_some())?.path.clone()
                };
                match line(&self.stage, (&self.circle, &self.hubs), self.talking) {
                    Some((_, snapshot)) if is_picture && id.owner.is_some() => {
                        self.talk.arrived.extend(transfer(snapshot).map(|path| (id, path)));
                    }
                    _ if is_picture || is_passing => {}
                    _ => self.play(Cue::FileComplete),
                }
            }
            _ => {}
        }
    }

    fn new_host(&self, id: PeerId) -> Option<String> {
        let Stage::Call(call) = &self.stage else { return None };
        let t = &self.t().room;
        match call.snapshot.people.iter().find(|person| person.id == id) {
            Some(person) => Some((t.new_host)(&person.name)),
            None => Some(t.you_host.to_owned()),
        }
    }

    fn explain(&self, end: &End) -> Option<String> {
        let t = &self.t().end;
        Some(match end {
            End::Mine => return None,
            End::Closed => t.closed.to_owned(),
            End::Lost => t.lost.to_owned(),
            End::Asleep => t.asleep.to_owned(),
            End::Stranger { name, .. } => (t.stranger)(name),
            End::Refused(Refusal::WrongInvite) => t.wrong_invite.to_owned(),
            End::Refused(Refusal::Full) => t.full.to_owned(),
            End::Refused(Refusal::Denied) => t.denied.to_owned(),
            End::Removed => t.removed.to_owned(),
            End::Refused(Refusal::Version) => t.version.to_owned(),
            End::Unreachable => t.unreachable.to_owned(),
            End::NoDirectPath(why) => {
                let why = match why {
                    Why::Unknown => t.no_path,
                    Why::MineBlocked => t.path_mine_blocked,
                    Why::TheirsBlocked => t.path_theirs_blocked,
                    Why::BothStrict => t.path_both_strict,
                    Why::SameAddress => t.path_same_address,
                    Why::NoRelay => t.path_no_relay,
                };
                format!("{why} {}", t.path_server)
            }
            End::Failed(reason) => (t.failed)(reason),
        })
    }

    pub fn subscription(&self) -> Subscription<Message> {
        let shortcuts = active(&self.settings.shortcuts);
        // Os atalhos da janela dão a vez ao mesmo atalho escolhido para qualquer programa. Sem
        // isto, um toque valeria duas vezes.
        let taken = |letter| shortcuts.iter().any(|(_, combo)| combo.is_ctrl_with(letter));
        let is_taken = (taken('M'), taken('D'));
        let keys =
            keyboard::listen().with(is_taken).filter_map(|((mic, all), event)| match event {
                keyboard::Event::KeyPressed { key, modifiers, repeat, .. } => match key.as_ref() {
                    Key::Named(key::Named::Tab) if !modifiers.command() && !modifiers.alt() => {
                        Some(Message::Walk { back: modifiers.shift() })
                    }
                    _ if repeat => None,
                    Key::Named(key::Named::Escape) => Some(Message::Escape),
                    Key::Character("m") if modifiers.command() && !mic => Some(Message::ToggleMic),
                    Key::Character("d") if modifiers.command() && !all => {
                        Some(Message::ToggleDeafen)
                    }
                    _ => None,
                },
                _ => None,
            });
        let mut all = vec![
            keys,
            window::close_requests().map(Message::CloseWindow),
            iced::event::listen_with(|event, _, id| {
                mood::touch(&event);
                match event {
                    // Também com o cursor no campo de escrever, que só sabe colar texto.
                    iced::Event::Keyboard(keyboard::Event::KeyPressed {
                        key,
                        modifiers,
                        repeat: false,
                        ..
                    }) if modifiers.command()
                        && matches!(key.as_ref(), Key::Character("v" | "V")) =>
                    {
                        Some(Message::Chat(ChatMessage::Paste))
                    }
                    iced::Event::Keyboard(keyboard::Event::ModifiersChanged(now)) => {
                        Some(Message::Ctrl(now.command()))
                    }
                    iced::Event::Mouse(iced::mouse::Event::ButtonPressed(button)) => match button {
                        iced::mouse::Button::Back => Some(Message::Go(false)),
                        iced::mouse::Button::Forward => Some(Message::Go(true)),
                        _ => None,
                    },
                    iced::Event::Window(window::Event::Focused) => Some(Message::Focused(id, true)),
                    iced::Event::Window(window::Event::Unfocused) => {
                        Some(Message::Focused(id, false))
                    }
                    iced::Event::Window(window::Event::Moved(point)) => {
                        Some(Message::Moved(id, point))
                    }
                    iced::Event::Window(window::Event::Resized(size)) => {
                        Some(Message::Resized(id, size))
                    }
                    iced::Event::Window(window::Event::FileHovered(_)) => {
                        Some(Message::Dragging(true))
                    }
                    iced::Event::Window(window::Event::FilesHoveredLeft) => {
                        Some(Message::Dragging(false))
                    }
                    iced::Event::Window(window::Event::FileDropped(path)) => {
                        Some(Message::Dropped(path))
                    }
                    _ => None,
                }
            }),
            window::resize_events().map(|_| Message::Frame(FrameMessage::Resized)),
            system::theme_changes().map(Message::SystemTheme),
            Subscription::run(|| {
                futures::stream::unfold((), async |()| {
                    Some((Message::Tray(tray::next().await), ()))
                })
            }),
        ];
        if self.settings.interface.auto_update {
            let wait = if self.update == Status::Failed { update::RETRY } else { update::EVERY };
            all.push(iced::time::every(wait).map(|_| Message::FollowUpdates));
        }
        let is_downloading = matches!(self.update, Status::Downloading(..));
        if is_downloading || !matches!(self.stage, Stage::Home) {
            all.push(iced::time::every(TICK).map(|_| Message::Tick));
        } else if self.is_hub_shown() || self.hubs.is_busy() {
            all.push(iced::time::every(friends::QUICK).map(|_| Message::Tick));
        } else if let Some(wait) = self.circle.pace() {
            all.push(iced::time::every(wait).map(|_| Message::Tick));
        } else if self.wants_circle()
            || !self.settings.servers.is_empty()
            || self.firewall_watch.is_some()
            || self.news.is_some()
            || (self.focused && !self.settings.rooms.is_empty())
        {
            all.push(iced::time::every(friends::SLOW).map(|_| Message::Tick));
        }
        if matches!(self.stage, Stage::Call(_)) && self.recording.is_none() && !shortcuts.is_empty()
        {
            all.push(Subscription::run_with(shortcuts, listen));
        }
        if self.shows_tune() {
            all.push(iced::time::every(Duration::from_secs(1)).map(|_| Message::Picture));
        }
        // Só enquanto alguma imagem animada pode estar à vista.
        let has_chat = self.side == Some(Side::Chat) || self.talk.chat.enlarged.is_some();
        let other = self.visible_other().and_then(|other| self.talk_of(other));
        let mut chats = has_chat.then_some(&self.talk).into_iter().chain(other);
        let is_picking = self.picker.as_ref().is_some_and(|it| it.page == picker::Page::Stickers);
        let collection = self.stickers.as_ref().filter(|_| is_picking);
        let is_moving = collection.is_some_and(|all| crate::ui::picker::is_moving(all));
        if is_moving || chats.any(Talk::is_moving) {
            all.push(iced::time::every(FRAME).map(|_| Message::Picture));
        } else if self.is_gate_moving()
            || self.portraits.is_moving(!self.is_call_large())
            || self.portraits.has_moving_effect(
                self.is_call_seen(),
                self.tab == Some(Tab::Profile) || self.is_mine(self.faced()),
            )
            || self
                .portraits
                .has_moving_banner(self.tab == Some(Tab::Profile) || self.is_mine(self.faced()))
        {
            all.push(iced::time::every(PORTRAIT).map(|_| Message::Picture));
        }
        let is_waiting = matches!(&self.stage, Stage::Lobby(it) if it.camera.is_some());
        if is_waiting
            || self.camera_page.is_some()
            || self.talk.is_playing()
            || self.circle.is_showing()
            || self.hubs.lives.iter().any(|live| live.talk.is_playing())
            || !self.faces.is_empty()
            || self.tiles.iter().any(|tile| tile.screen.is_some())
        {
            all.push(Subscription::run(|| {
                futures::stream::unfold((), async |()| {
                    next_picture().await;
                    Some((Message::Picture, ()))
                })
            }));
        }
        Subscription::batch(all)
    }

    fn lobby(&self) -> Lobby<'_> {
        static NO_CAMERAS: CameraPage = CameraPage { cameras: None };
        let waiting = match &self.stage {
            Stage::Lobby(waiting) => Some(waiting),
            _ => None,
        };
        let goal = waiting.map(|waiting| waiting.goal.as_ref());
        Lobby {
            t: self.t(),
            nickname: &self.settings.interface.nickname,
            creating: matches!(goal, Some(Goal::Create)),
            owns: match goal {
                Some(Goal::Reopen(_, about)) => self.is_mine(about.owner),
                goal => matches!(goal, Some(Goal::Create)),
            },
            keep: self.settings.interface.keep_rooms,
            guests: self.guests_open,
            room_name: &self.room_name,
            inputs: &self.inputs,
            outputs: &self.outputs,
            input: self.settings.audio.input.as_deref(),
            output: self.settings.audio.output.as_deref(),
            level: self.engine().map_or(0.0, |engine| engine.heard().fraction()),
            has_microphone: self.engine().is_none_or(Engine::has_microphone),
            muted: self.settings.audio.join_muted,
            mic_volume: self.settings.audio.input_volume,
            auto_gain: self.settings.audio.auto_gain,
            even_voices: self.settings.audio.even_voices,
            cancel_echo: self.settings.audio.cancel_echo,
            reduce_noise: self.settings.audio.reduce_noise,
            threshold: self.settings.audio.threshold,
            skips: self.settings.interface.skip_lobby,
            output_volume: self.settings.audio.output_volume,
            limit: self.settings.audio.limit(),
            firewall: self.firewall,
            video: &self.settings.video,
            cameras: waiting.map_or(&NO_CAMERAS, |waiting| &waiting.cameras),
            camera_on: waiting.is_some_and(|waiting| waiting.wants_camera),
            preview: waiting.and_then(|waiting| waiting.camera.as_ref()),
        }
    }

    /// O que cada janela mostra.
    pub fn window(&self, id: window::Id) -> Element<'_, Message> {
        frame::settled(match &self.stage {
            Stage::Call(call) if self.float == Some(id) => Float {
                nickname: &self.settings.interface.nickname,
                portraits: &self.portraits,
                snapshot: &call.snapshot,
                tiles: &self.tiles,
                faces: &self.faces,
                shows: self.float_shows,
                heard: self.heard(),
                am_speaking: call.am_speaking(),
                mute: call.mute(),
                hovered: self.float_hovered,
            }
            .view(),
            _ if self.overlay.window == Some(id) => self.overlay_view(),
            _ if self.tray_window == Some(id) => ui_tray::view(self.tray_menu.clone()),
            _ if self.rings.window == Some(id) => {
                self.ringing().map_or_else(|| iced::widget::space().into(), Ring::alone)
            }
            // Está fechando.
            _ if self.main != Some(id) => iced::widget::space().into(),
            _ => self.view(),
        })
    }

    pub fn view(&self) -> Element<'_, Message> {
        if let Some(gate) = &self.gate {
            let screen = crate::ui::gate::view(self.t(), self.tone().is_dark(), gate);
            let toasts = toast::view(self.gate_toasts(), &[]);
            let screen = iced::widget::stack![screen].push(toasts).into();
            return if frame::IS_OURS {
                iced::widget::stack![screen, frame::around(self.maximized)].into()
            } else {
                screen
            };
        }
        let needs_terms = self.settings.interface.terms < TERMS;
        let frost = self.frost.as_ref();
        // Uma de cada vez, da mais urgente à menos.
        let above = if needs_terms {
            Some(safety::terms(self.t(), self.tone().is_dark()))
        } else if let Some(draft) = &self.report {
            Some(safety::report(self.t(), draft, frost))
        } else if let Some(calls) = self.logs.as_deref().filter(|_| self.shows_calls) {
            Some(safety::all_calls(self.t(), calls, frost))
        } else if let Some(guide) = &self.guide {
            Some(guide.view(self.t(), self.tone().is_dark(), frost))
        } else if let Some(wants) =
            self.circle.considering.as_ref().and_then(|code| self.request(code))
        {
            Some(crate::ui::friends::request(self.t(), wants, frost))
        } else if let Some(naming) = &self.circle.naming {
            Some(crate::ui::friends::naming(self.t(), naming, frost))
        } else {
            let channel = || self.cropped_channel();
            let crop = self.cropping.as_ref();
            let making = (self.image_for == ImageFor::Sticker).then_some(&self.making);
            crop.map(|(draft, cut)| crop::view(self.t(), (draft, *cut), (channel(), making), frost))
        };
        let above = above.filter(|_| needs_terms || self.is_dialog_ready());
        // Em tela cheia, nada tapa o que se assiste.
        let toasts = self.full_screen.is_none() && above.is_none();
        let toasts = toasts.then(|| toast::view(self.toasts(), &self.leaving.toasts)).flatten();
        let rings = self.rings.window.is_none() && !needs_terms;
        let ring = self.ringing().filter(|_| rings).map(Ring::over);
        let ring = passing(ring, || {
            let called = self.leaving.called.as_ref().filter(|_| rings)?;
            Some(self.ring_of(called).over())
        });
        let clearing = self.leaving.frost.as_ref().map(crate::ui::dialog::clearing);
        let screen = iced::widget::stack![behind(above.is_some(), self.with_friend_overlay())]
            .push(slot(self.picker_view()))
            .push(slot(toasts))
            .push(slot(above))
            .push(slot(clearing))
            .push(ring)
            .into();
        if frame::IS_OURS && self.full_screen.is_none() {
            iced::widget::stack![screen, frame::around(self.maximized)].into()
        } else {
            screen
        }
    }

    /// Quantas pessoas estão com o programa aberto. O servidor de encontro só conhece quem está ligado
    /// a ele: quem eu mesmo vejo online, em um servidor ou entre os amigos, também conta. Ele não sabe
    /// quem é bot. Um criado com chave não passa por lá, mas um marcado à mão é um programa como este.
    fn people_online(&self) -> Option<u32> {
        Some(self.people_among(self.online.as_ref()?.count().unwrap_or(0)))
    }

    /// `counted`: quantos o servidor de encontro contou.
    fn people_among(&self, counted: u32) -> u32 {
        let me = self.identity.as_ref().map(|identity| identity.key());
        let open = self.hubs.lives.iter().filter(|live| live.state.phase == HubPhase::Open);
        let members: Vec<_> =
            open.flat_map(|live| &live.state.members).filter(|it| it.online).collect();
        let bots = members.iter().filter(|it| it.bot && Some(it.key) != me);
        let bots: HashMap<_, _> = bots.map(|it| (it.key, it.made)).collect();
        let friends = self.circle.lives.iter().filter(|(_, live)| live.is_online());
        let seen = friends.map(|(key, _)| *key).chain(members.iter().map(|it| it.key));
        let seen: HashSet<_> = seen.filter(|key| !bots.contains_key(key)).chain(me).collect();
        let size = |len: usize| u32::try_from(len).unwrap_or(u32::MAX);
        let marked = bots.values().filter(|made| !**made).count();
        counted.saturating_sub(size(marked)).max(size(seen.len()))
    }

    /// A tela do quadro pequeno, e se há outra para trocar. Só com a chamada minimizada.
    fn pip(&self) -> Option<(&Tile, bool)> {
        let is_small = matches!(self.stage, Stage::Call(_)) && !self.is_call_large();
        if !is_small || self.float.is_some() || self.full_screen.is_some() {
            return None;
        }
        let screens = || {
            self.tiles.iter().filter(|it| matches!(it.owner, Owner::Peer(_)) && it.screen.is_some())
        };
        let chosen = [self.pip_shows, self.focus].into_iter().flatten();
        let chosen = chosen.filter_map(|owner| screens().find(|tile| tile.owner == owner)).next();
        Some((chosen.or_else(|| screens().next())?, screens().count() > 1))
    }

    fn pip_view(&self) -> Option<Element<'_, Message>> {
        let (tile, others) = self.pip()?;
        crate::ui::pip::view(self.t(), tile, others, tile.hushed, self.pip_spot)
    }

    /// Quem me chama agora. Um de cada vez.
    fn ringing(&self) -> Option<Ring<'_>> {
        self.rings.called.first().map(|called| self.ring_of(called))
    }

    fn ring_of<'a>(&'a self, called: &'a rings::Called) -> Ring<'a> {
        let hex = called.key.to_string();
        let index = self.settings.friends.iter().position(|friend| friend.key == hex);
        let live = self.circle.lives.get(&called.key);
        Ring {
            t: self.t(),
            called,
            index: index.map_or(0, |index| index + 1),
            photo: self.friends_view().photo(Some(called.key), live),
        }
    }

    fn screen(&self) -> Element<'_, Message> {
        let t = self.t();
        if let Some(tab) = self.tab {
            return Preferences {
                t,
                tab,
                dark: self.tone().is_dark(),
                language: self.language,
                theme: self.settings.interface.theme,
                nickname: &self.settings.interface.nickname,
                portraits: &self.portraits,
                bad_photo: self.bad_photo,
                sounds: &self.settings.sounds,
                shortcuts: &self.settings.shortcuts,
                recording: self.recording.as_ref().map(|(action, _)| *action),
                robbed: self.robbed,
                devices: self.lobby(),
                video: &self.settings.video,
                show_game: self.settings.interface.show_game,
                show_music: self.settings.interface.show_music,
                servers: &self.settings.servers,
                hubs: &self.hubs,
                phrase: &self.settings.interface.phrase,
                computers: &self.computers.shown,
                overlay: self.settings.interface.overlay.then(|| {
                    let it = &self.settings.interface;
                    (nekoyobu_window::Corner::from_code(&it.overlay_corner), it.overlay_opacity)
                }),
                cards: &self.cards,
                auto_update: self.settings.interface.auto_update,
                update: &self.update,
                in_call: matches!(self.stage, Stage::Call(_)),
                previews: self.settings.interface.link_previews,
                only_friends: self.settings.interface.only_friends,
                starts: self.starts,
                code: self.code.as_deref(),
                code_copied: self.circle.copied,
                to_tray: self.tray.as_ref().map(|_| self.settings.interface.close_to_tray),
                servers_test: self.servers_test.as_ref(),
                nat: self.nat,
                carrying: &self.carrying,
                pin_form: self.pin_form.as_ref(),
                has_pin: self.has_pin(),
                safety: Safety {
                    calls: self.logs.as_deref(),
                    blocked: &self.blocked,
                    friends: self.settings.interface.friends,
                    approval: self.settings.interface.approval,
                },
                show_level: self.engine().is_some(),
            }
            .view();
        }
        if let (Some(page), Stage::Call(call)) = (&self.page, &self.stage) {
            return Share {
                t,
                page,
                video: &self.settings.video,
                cards: &self.cards,
                live: call.sharing().is_some(),
                others: call.snapshot.people.len(),
            }
            .view();
        }
        if self.is_call_large()
            && let Some(call) = self.call_view()
        {
            return call.view();
        }
        if let Some(page) = self.hubs.page.filter(|_| self.is_hub_shown()) {
            return self.home().hub().view(page);
        }
        match &self.stage {
            Stage::Home | Stage::Call(_) => self.home().view(),
            Stage::Lobby(..) => self.lobby().view(),
        }
    }

    fn call_view(&self) -> Option<CallView<'_>> {
        let Stage::Call(call) = &self.stage else { return None };
        Some(CallView {
            home: self.home(),
            lasted: call.since.elapsed(),
            t: self.t(),
            dark: self.tone().is_dark(),
            nickname: &self.settings.interface.nickname,
            snapshot: &call.snapshot,
            server: self.voice_place().map(|(index, _)| index),
            floating: self.float.is_some(),
            known: &self.settings.people,
            doubted: &self.doubted,
            pings: &self.pings,
            code: self.code.as_deref(),
            is_owner: call.snapshot.owner.is_some()
                && call.snapshot.owner == self.identity.as_ref().map(|it| it.key()),
            room_name: &self.room_name,
            mute: call.mute(),
            shortcuts: &self.settings.shortcuts,
            heard: self.heard(),
            am_speaking: call.am_speaking(),
            has_microphone: call.engine().has_microphone(),
            copied: self.copied.is_some(),
            question: self.question.filter(|_| self.is_dialog_ready()),
            frost: self.frost.as_ref(),
            leave_menu: self.leave_menu,
            audio_menu: self.audio_menu,
            share_menu: self.share_menu,
            side: self.side,
            friends: self.friends_view(),
            chat: &self.talk.chat,
            showing: self.talk.showing.as_ref(),
            portraits: &self.portraits,
            dropping: self.dropping,
            audio: &self.settings.audio,
            menu: self.menu_now().filter(|(menu, _)| !self.is_of_friends(menu.target)),
            leaving: Some(&self.leaving),
            tiles: &self.tiles,
            focus: self.focus,
            camera_on: call.camera().is_some_and(|camera| camera.on_air),
            camera: self.camera_page.as_ref().filter(|_| self.is_dialog_ready()),
            video: &self.settings.video,
            camera_preview: call.camera(),
            sharing: call.sharing().map(|sharing| sharing.has_sound().then_some(sharing.muted)),
            absent: self.absent().len(),
            music: self.my_music(),
            full_screen: self.full_screen.map(|moved| moved.elapsed() < CONTROLS),
        })
    }
}

/// Por onde vai o que se escreve agora, e quem está do outro lado. Sem `Room`, ninguém.
fn line<'a>(
    stage: &'a Stage,
    (circle, hubs): (&'a Circle, &'a Hubs),
    talking: Option<Other>,
) -> Option<(Option<&'a Room>, &'a Snapshot)> {
    match (talking, stage) {
        (Some(Other::Friend(key)), _) => circle.line(key),
        (Some(Other::Hub(key)), _) => hubs.line(key),
        (None, Stage::Call(call)) => Some((Some(call.room()), &call.snapshot)),
        _ => None,
    }
}

/// Os sons que chamam a atenção para algo de fora da chamada. Ocupado, não tocam.
const fn interrupts(cue: Cue) -> bool {
    matches!(
        cue,
        Cue::FriendCall
            | Cue::FriendRequest
            | Cue::JoinRequest
            | Cue::MessageGroup
            | Cue::MessagePrivate
            | Cue::FileOffer
            | Cue::FileComplete
    )
}

/// Só arquivos comuns. Pastas ficam de fora.
fn attachment(path: PathBuf) -> Option<Attachment> {
    let size = size_of(&path).ok()?;
    let name = clean_file_name(&path.file_name()?.to_string_lossy());
    let picture = is_picture(&name).then_some(Picture::Waiting);
    Some(Attachment { path, name, size, picture })
}

/// O que se pediu para tocar.
enum Start {
    Film(Film),
    Audio(note::Sound),
}

/// Janela do sistema para escolher arquivos, presa à nossa.
fn dialog<T, F>(
    parent: Option<window::Id>,
    open: impl Fn(rfd::AsyncFileDialog) -> F + Clone + Send + 'static,
) -> Task<Option<T>>
where
    T: Send + 'static,
    F: Future<Output = Option<T>> + Send + 'static,
{
    Task::done(parent).and_then(move |id| {
        let open = open.clone();
        // A janela nasce presa à nossa, para não ficar escondida atrás dela.
        window::run(id, move |parent| open(rfd::AsyncFileDialog::new().set_parent(&parent)))
            .then(Task::future)
    })
}

/// Segundos desde 1970.
fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |now| now.as_secs())
}

/// A identidade guardada, ou uma nova. Sem onde guardar, vale só até fechar.
fn identity(store: Option<&Store>) -> Option<(Identity, [u8; 32])> {
    let hex: String = Identity::new_seed().ok()?.iter().map(|byte| format!("{byte:02x}")).collect();
    let hex = store.and_then(|store| store.identity(&hex)).unwrap_or(hex);
    // O mesmo formato da chave pública: 32 bytes em hexadecimal.
    let seed = hex.parse::<PublicKey>().ok()?.0;
    Some((Identity::from_seed(&seed)?, seed))
}

/// `None` quando o que foi guardado não dá para entender.
fn reopening(room: &SavedRoom) -> Option<Goal> {
    let key = room.key.parse().ok()?;
    let owner = room.owner.as_ref().and_then(|owner| owner.parse().ok());
    let keeping = if room.passing {
        Keeping::Nobody
    } else if room.only_owner {
        Keeping::Owner
    } else {
        Keeping::Everyone
    };
    Some(Goal::Reopen(key, About { name: room.name.clone(), owner, keeping }))
}

/// Faz algo demorado sem travar a tela.
/// Copia o que já chegou para onde a pessoa escolheu.
fn save(from: PathBuf, to: PathBuf) -> Task<Message> {
    in_background(move || {
        // Copiar um arquivo sobre ele mesmo o apagaria.
        let is_same =
            to.canonicalize().is_ok_and(|to| from.canonicalize().is_ok_and(|it| it == to));
        is_same || std::fs::copy(from, to).is_ok()
    })
    .map(|done| Message::Chat(ChatMessage::Saved(done == Some(true))))
}

fn find_cameras() -> Task<Message> {
    in_background(nekoyobu_video::cameras)
        .and_then(|found| Task::done(Message::Camera(CameraMessage::Found(found))))
}

fn in_background<T: Send + 'static>(run: impl FnOnce() -> T + Send + 'static) -> Task<Option<T>> {
    Task::future(async {
        let (sender, answer) = futures::channel::oneshot::channel();
        std::thread::spawn(move || sender.send(run()));
        answer.await.ok()
    })
}

const fn cue_of(change: Change) -> Cue {
    match change {
        Change::MicOff => Cue::MicOff,
        Change::MicOn => Cue::MicOn,
        Change::DeafenOn => Cue::DeafenOn,
        Change::DeafenOff => Cue::DeafenOff,
    }
}

#[cfg(test)]
pub mod tests {
    use std::sync::LazyLock;

    use nekoyobu_meeting_point::Server;

    use super::*;
    use crate::chat::Recipient;

    pub fn app(name: &str) -> App {
        let mut settings = Settings::default();
        settings.interface.nickname = name.to_owned();
        settings.interface.terms = TERMS;
        // Só fica online quem o teste pedir.
        settings.interface.friends = false;
        // E só espera na porta quem o teste quiser.
        settings.interface.approval = false;
        let mut app = App::new(settings, None, None);
        // Nada dos testes passa pelos servidores do projeto.
        static SERVER: LazyLock<Server> = LazyLock::new(Server::start);
        let server = std::env::var("NEKO_MEETING").unwrap_or_else(|_| SERVER.address.clone());
        app.servers = vec![server];
        app
    }

    pub fn call(app: &App) -> &Call {
        match &app.stage {
            Stage::Call(call) => call,
            _ => panic!("fora da chamada: {:?}", app.notice),
        }
    }

    /// Anda com os dois até acontecer.
    pub fn until(apps: [&mut App; 2], what: &str, mut done: impl FnMut(&App, &App) -> bool) {
        let limit = Instant::now() + Duration::from_secs(14);
        let [a, b] = apps;
        while !done(a, b) {
            assert!(Instant::now() < limit, "não aconteceu: {what}");
            std::thread::sleep(TICK);
            let _ = a.update(Message::Tick);
            let _ = b.update(Message::Tick);
        }
    }

    /// Clica em cada tela que ainda não se assiste.
    fn watch_all(app: &mut App) {
        let hidden = app.tiles.iter().filter(|tile| tile.screen.is_none());
        let hidden: Vec<_> = hidden
            .filter_map(|tile| if let Owner::Peer(id) = tile.owner { Some(id) } else { None })
            .collect();
        for id in hidden {
            let _ = app.update(Message::Stage(StageMessage::Watch(Feed::Screen, id, true)));
        }
    }

    /// Quem compartilha aparece, mas a imagem só vem para quem clica, e ninguém mais.
    #[test]
    fn nobody_watches_a_screen_without_asking() {
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        let _ = ana.update(Message::PrepareRoom);
        let _ = ana.update(Message::Enter);
        until([&mut ana, &mut leo], "convite", |ana, _| call(ana).snapshot.invite.is_some());
        let invite = call(&ana).snapshot.invite.clone().unwrap().to_string();
        let _ = leo.update(Message::Pasted(Some(invite)));
        let _ = leo.update(Message::PrepareJoin);
        let _ = leo.update(Message::Enter);
        let met = |app: &App| call(app).snapshot.people.iter().any(|p| p.connected);
        until([&mut ana, &mut leo], "conexão", |ana, leo| met(ana) && met(leo));
        let watched = |ana: &App| call(ana).snapshot.people[0].watches_me;
        let share = |app: &App, size| {
            let stream = Stream { size, fps: 60, has_sound: false };
            call(app).room().share(Feed::Screen, Some(stream), 1_000_000);
        };
        share(&ana, (1920, 1080));
        let camera = Stream { size: (1280, 720), fps: 30, has_sound: false };
        call(&ana).room().share(Feed::Camera, Some(camera), 1_000_000);
        // A câmera chega sozinha, e a essa altura a tela também já teria chegado.
        until([&mut ana, &mut leo], "a câmera", |ana, leo| {
            watched(ana).camera && leo.tiles.iter().any(|tile| matches!(tile.owner, Owner::Peer(_)))
        });
        let start = Instant::now();
        until([&mut ana, &mut leo], "um tempo", |_, _| start.elapsed() > TICK * 20);
        let screen = |leo: &App| {
            let tile = leo.tiles.iter().find(|tile| matches!(tile.owner, Owner::Peer(_)));
            tile.is_some_and(|tile| tile.screen.is_some())
        };
        assert!(!watched(&ana).screen && !screen(&leo));
        watch_all(&mut leo);
        until([&mut ana, &mut leo], "assistir", |ana, leo| watched(ana).screen && screen(leo));
        // Mudar a transmissão não tira quem já assiste. Parar e começar de novo, sim.
        share(&ana, (1280, 720));
        let start = Instant::now();
        until([&mut ana, &mut leo], "mudar", |_, _| start.elapsed() > TICK * 20);
        assert!(watched(&ana).screen && screen(&leo));
        call(&ana).room().share(Feed::Screen, None, 0);
        until([&mut ana, &mut leo], "parar", |_, leo| {
            call(leo).snapshot.people[0].stream.screen.is_none()
        });
        share(&ana, (1280, 720));
        until([&mut ana, &mut leo], "recomeçar", |_, leo| {
            call(leo).snapshot.people[0].stream.screen.is_some()
        });
        let start = Instant::now();
        until([&mut ana, &mut leo], "um tempo", |_, _| start.elapsed() > TICK * 20);
        assert!(!screen(&leo));
    }

    /// Sozinho, o programa baixa o que achar. Pelo botão, espera a pessoa pedir.
    #[test]
    fn updates_wait_only_for_who_asked() {
        let found = || Message::Updated(Status::Found("9.9.9".into()));
        let mut app = app("Ana");
        let _ = app.update(Message::LookForUpdate);
        assert_eq!(app.update, Status::Checking);
        let _ = app.update(found());
        assert_eq!(app.update, Status::Found("9.9.9".into()));
        let _ = app.update(Message::DownloadUpdate);
        assert_eq!(app.update, Status::Downloading("9.9.9".into(), 0));
        let _ = app.update(Message::Updated(Status::Ready("9.9.9".into())));
        // Pronta, nada a tira do lugar até reiniciar.
        let _ = app.update(Message::FollowUpdates);
        assert_eq!(app.update, Status::Ready("9.9.9".into()));

        let mut app = self::app("Leo");
        let _ = app.update(Message::FollowUpdates);
        let _ = app.update(found());
        assert_eq!(app.update, Status::Downloading("9.9.9".into(), 0));
    }

    #[test]
    fn bad_invite_and_missing_name_stay_home() {
        let mut app = app(" ");
        let _ = app.update(Message::PrepareRoom);
        assert!(matches!(app.stage, Stage::Home));
        let _ = app.update(Message::Pasted(Some("qualquer coisa".into())));
        assert!(app.bad_invite);
        let _ = app.update(Message::PrepareJoin);
        assert!(app.bad_invite && matches!(app.stage, Stage::Home));
    }

    #[test]
    fn a_saved_room_takes_the_name_its_owner_gives() {
        let mut app = app("Ana");
        let me = app.identity.as_ref().unwrap().key().to_string();
        let room = |owner: Option<String>| SavedRoom {
            name: "Sala de Ana".into(),
            key: "BANDO-X senha".into(),
            owner,
            ..SavedRoom::default()
        };
        let other = PublicKey([9; 32]).to_string();
        app.settings.rooms = vec![room(Some(me)), room(Some(other)), room(None)];
        for index in [1, 2, 7] {
            let _ = app.update(Message::AskRename(Some(index)));
            assert!(app.renaming.is_none(), "{index}");
        }
        for (typed, kept) in [("  Toca\n dos   gatos ", "Toca dos gatos"), ("  ", "Toca dos gatos")]
        {
            let _ = app.update(Message::AskRename(Some(0)));
            let _ = app.update(Message::SavedName(typed.into()));
            let _ = app.update(Message::RenameSaved);
            assert_eq!(app.settings.rooms[0].name, kept);
            assert!(app.renaming.is_none());
        }
        assert_eq!(app.settings.rooms[1].name, "Sala de Ana");
    }

    /// O que se escreve fica nos dois computadores, com a assinatura de quem escreveu, e uma pessoa
    /// bloqueada some da vista e da sala.
    #[test]
    #[ignore = "usa o microfone deste computador"]
    fn what_was_said_can_be_reported_and_people_blocked() {
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        let home = std::env::temp_dir().join(format!("turma-denuncia-{}", std::process::id()));
        for (app, name) in [(&mut ana, "ana"), (&mut leo, "leo")] {
            app.talk.journal.record = Some(nekoyobu_storage::Record::at(&home.join(name)));
        }
        let _ = ana.update(Message::PrepareRoom);
        let _ = ana.update(Message::Enter);
        until([&mut ana, &mut leo], "convite", |ana, _| call(ana).snapshot.key.is_some());
        let invite = call(&ana).snapshot.invite.clone().unwrap().to_string();
        let join = |leo: &mut App| {
            let _ = leo.update(Message::Pasted(Some(invite.clone())));
            let _ = leo.update(Message::PrepareJoin);
            let _ = leo.update(Message::Enter);
        };
        join(&mut leo);
        let knows = |app: &App| call(app).snapshot.people.iter().any(|it| it.identity.is_some());
        until([&mut ana, &mut leo], "provas", |ana, leo| knows(ana) && knows(leo));
        let write = |app: &mut App, text: &str| {
            let _ = app.update(Message::Chat(ChatMessage::Draft(text.into())));
            let _ = app.update(Message::Chat(ChatMessage::Send));
        };
        write(&mut leo, "vou te achar <b>");
        until([&mut ana, &mut leo], "ameaça", |ana, _| !ana.talk.chat.lines.is_empty());
        write(&mut ana, "pare com isso");
        let print = home.join("print.png");
        image::RgbImage::from_pixel(64, 64, image::Rgb([200, 30, 90])).save(&print).unwrap();
        let _ = leo.update(Message::Chat(ChatMessage::Attached(vec![attachment(print).unwrap()])));
        write(&mut leo, "");
        // De quem acabou de chegar, a imagem espera Ana pedir.
        let offered = |app: &App| {
            let mut lines = app.talk.chat.lines.iter().flat_map(|line| &line.files);
            lines.find(|file| file.is_held(&call(app).snapshot)).map(|file| file.id)
        };
        until([&mut ana, &mut leo], "oferta", |ana, _| offered(ana).is_some());
        let picture = offered(&ana).unwrap();
        let _ = ana.update(Message::Chat(ChatMessage::Show(picture)));
        let logs = |app: &App| calls(app.talk.journal.record.as_ref().unwrap());
        let proofs = |app: &App| {
            let logs = logs(app);
            let entries = logs.into_iter().flat_map(|log| log.entries);
            entries
                .filter_map(|entry| match entry.what {
                    What::Said { proof, .. } => proof,
                    What::Proven(proof) => Some(proof),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        until([&mut ana, &mut leo], "registro", |ana, leo| {
            proofs(ana).len() == 3 && proofs(leo).len() == 3
        });
        // Os dois têm as mesmas provas, e todas conferem.
        assert!(proofs(&ana).iter().all(|proof| proof.is_valid()));
        assert!(proofs(&ana).iter().all(|proof| proofs(&leo).contains(proof)));
        let log = logs(&ana).remove(0);
        let about = log.others().remove(0);
        assert!(about.name == "Leo" && about.address.is_some() && about.key.is_some());
        let page = report::page(ana.t(), &log, &about, journal::now());
        let signed = page.matches(ana.t().safety.doc_signed).count();
        assert!(signed >= 3 && page.contains("vou te achar &lt;b&gt;"), "{signed}");
        assert!(page.contains("print.png") && page.contains("SHA-256: "));

        // Bloqueado por quem abriu a sala, ele sai, e não volta.
        let id = call(&ana).snapshot.people[0].id;
        let _ = ana.update(Message::Ask(Question::Block(id)));
        let _ = ana.update(Message::Confirm);
        until([&mut ana, &mut leo], "saiu", |ana, leo| {
            call(ana).snapshot.people.is_empty() && leo.notice.is_some()
        });
        join(&mut leo);
        until([&mut ana, &mut leo], "recusado", |_, leo| matches!(leo.stage, Stage::Home));
        assert_eq!(leo.notice.as_deref(), Some(leo.t().end.denied));
        // Desbloqueado, entra. Bloqueando quem abriu a sala, só some da minha vista.
        let key = ana.blocked[0].0;
        let _ = ana.update(Message::Safety(SafetyMessage::Unblock(key)));
        join(&mut leo);
        until([&mut ana, &mut leo], "voltou", |ana, leo| knows(ana) && knows(leo));
        let _ = leo.update(Message::Ask(Question::Block(call(&leo).snapshot.people[0].id)));
        let _ = leo.update(Message::Confirm);
        let (before, kept) = (leo.talk.chat.lines.len(), proofs(&leo).len());
        write(&mut ana, "oi?");
        until([&mut ana, &mut leo], "guardada", |_, leo| proofs(leo).len() > kept);
        assert!(leo.talk.chat.lines.len() == before && call(&leo).snapshot.people.len() == 1);
        drop((ana, leo));
        std::fs::remove_dir_all(home).unwrap();
    }

    /// Dois programas se adicionam pelo ID e conversam sem sala nenhuma: texto, imagem, registro,
    /// quem fecha o programa e volta, e quem sai da lista.
    #[test]
    fn friends_talk_without_a_room() {
        use crate::ui::friends::FriendsMessage as Said;
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        let home = std::env::temp_dir().join(format!("turma-amigos-{}", std::process::id()));
        for (app, name) in [(&mut ana, "ana"), (&mut leo, "leo")] {
            app.talk.journal.record = Some(nekoyobu_storage::Record::at(&home.join(name)));
            let _ = app.update(Message::Friends(Said::Enable(true)));
        }
        let key = |app: &App| app.identity.as_ref().unwrap().key();
        let (a, l) = (key(&ana), key(&leo));
        let add = |app: &mut App, code: &str| {
            let _ = app.update(Message::Friends(Said::Draft(code.into())));
            let _ = app.update(Message::Friends(Said::Add));
            app.circle.trouble
        };
        let id = leo.code.clone().unwrap();
        assert_eq!(add(&mut ana, "nada"), Some(friends::Trouble::BadId));
        let own = ana.code.clone().unwrap();
        assert_eq!(add(&mut ana, &own), Some(friends::Trouble::OwnId));
        assert_eq!(add(&mut ana, &format!(" {} ", id.to_lowercase())), None);
        assert_eq!(add(&mut ana, &id), Some(friends::Trouble::Already));
        until([&mut ana, &mut leo], "pedido", |_, leo| leo.settings.friends.len() == 1);
        assert!(leo.settings.friends[0].name == "Ana" && leo.circle.fresh.len() == 1);
        let code = ana.code.clone().unwrap();
        let _ = leo.update(Message::Friends(Said::Answer(code.clone(), true)));
        let online = |app: &App, key| app.circle.lives.get(&key).is_some_and(|it| it.is_online());
        until([&mut ana, &mut leo], "online", |ana, leo| online(ana, l) && online(leo, a));
        // Só estar online não vai para o registro.
        let logs = |app: &App| calls(app.talk.journal.record.as_ref().unwrap());
        assert!(logs(&ana).is_empty() && logs(&leo).is_empty());

        let write = |app: &mut App, to, text: &str| {
            let _ = app.update(Message::Friend(to, ChatMessage::Draft(text.into())));
            let _ = app.update(Message::Friend(to, ChatMessage::Send));
        };
        let lines = |app: &App, key| app.circle.lives[&key].talk.chat.lines.len();
        let _ = ana.update(Message::Friends(Said::Open(l)));
        write(&mut ana, l, "oi, Leo");
        until([&mut ana, &mut leo], "mensagem", |_, leo| lines(leo, a) == 1);
        assert_eq!(leo.circle.unread(), 1);
        let _ = leo.update(Message::Friends(Said::Open(a)));
        assert_eq!(leo.circle.unread(), 0);
        write(&mut leo, a, "oi, Ana");
        // Uma imagem aparece sozinha, como na sala.
        let print = home.join("print.png");
        image::RgbImage::from_pixel(64, 64, image::Rgb([200, 30, 90])).save(&print).unwrap();
        let file = attachment(print).unwrap();
        let _ = leo.update(Message::Friend(a, ChatMessage::Attached(vec![file])));
        write(&mut leo, a, "");
        until([&mut ana, &mut leo], "imagem", |ana, _| {
            let live = &ana.circle.lives[&l];
            let file = live.talk.chat.lines.last().and_then(|line| line.files.first());
            file.is_some_and(|file| file.here(&live.snapshot).is_some())
        });
        // Nada disso passou pela conversa da sala.
        assert!(ana.talk.chat.lines.is_empty() && leo.talk.chat.lines.is_empty());

        // Os dois têm a prova do que foi dito, e para quem.
        let proofs = |app: &App| {
            let entries = logs(app).into_iter().flat_map(|log| log.entries);
            let proof = |entry: journal::Entry| match entry.what {
                What::Said { proof, .. } => proof,
                What::Proven(proof) => Some(proof),
                _ => None,
            };
            entries.filter_map(proof).collect::<Vec<_>>()
        };
        until([&mut ana, &mut leo], "provas", |ana, leo| {
            proofs(ana).len() == 3 && proofs(leo).len() == 3
        });
        assert!(proofs(&ana).iter().all(|it| it.is_valid() && it.statement.to.is_some()));
        assert_eq!((logs(&ana).len(), logs(&ana)[0].others()[0].name.as_str()), (1, "Leo"));

        // Leo fecha o programa. O que já foi escrito fica à vista, e dá para continuar na volta.
        leo.circle.close().into_iter().for_each(|thread| thread.join().unwrap());
        until([&mut ana, &mut leo], "voltou", |ana, leo| online(ana, l) && online(leo, a));
        let live = &ana.circle.lives[&l];
        let file = &live.talk.chat.lines[2].files[0];
        assert!(file.is_past() && file.here(&live.snapshot).is_some());
        assert_eq!(live.talk.chat.lines.len(), 3);
        write(&mut ana, l, "de volta?");
        until([&mut ana, &mut leo], "de novo", |_, leo| lines(leo, a) == 1);

        // Dentro de uma sala os amigos continuam, com o botão deles.
        let _ = ana.update(Message::Friends(Said::Close));
        write(&mut leo, a, "tá em sala?");
        until([&mut ana, &mut leo], "por ler", |ana, _| ana.circle.unread() == 1);
        // Tirado da lista, some dos dois lados.
        let _ = ana.update(Message::Friends(Said::Remove(id)));
        until([&mut ana, &mut leo], "removido", |_, leo| !online(leo, a));
        assert!(ana.settings.friends.is_empty() && ana.circle.lives.is_empty());
        drop((ana, leo));
        std::fs::remove_dir_all(home).unwrap();
    }

    /// Escrever a quem ainda não é amigo: a mensagem leva o pedido, espera a pessoa aceitar e chega
    /// uma vez só. Fechar o programa no meio disso não a perde.
    #[test]
    fn a_message_waits_until_the_person_accepts() {
        use nekoyobu_storage::Bond;

        use crate::ui::friends::FriendsMessage as Said;
        let home = std::env::temp_dir().join(format!("turma-espera-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        ana.store = Some(Store::at(&home));
        ana.talk.journal.record = Some(nekoyobu_storage::Record::at(&home));
        for app in [&mut ana, &mut leo] {
            let _ = app.update(Message::Friends(Said::Enable(true)));
        }
        let key = |app: &App| app.identity.as_ref().unwrap().key();
        let (a, l) = (key(&ana), key(&leo));
        let write = |app: &mut App, to, text: &str| {
            let _ = app.update(Message::Friend(to, ChatMessage::Draft(text.into())));
            let _ = app.update(Message::Friend(to, ChatMessage::Send));
        };
        // Só abrir a conversa não manda nada, e fechá-la não deixa rastro.
        let _ = ana.talk_to(l);
        assert!(ana.circle.open == Some(l) && ana.settings.friends.is_empty());
        // No meio da tela, a lista continua ao lado, e sair de lá a fecha.
        let _ = ana.update(Message::Friends(Said::Expand(l)));
        assert!(ana.circle.is_large && ana.visible_friend() == Some(l));
        let _ = ana.update(Message::Hub(HubMessage::Go(None)));
        assert!(ana.circle.open.is_none() && !ana.circle.is_large);
        let _ = ana.update(Message::Lead(Lead::Friend(l)));
        assert!(ana.circle.is_large);
        let _ = ana.update(Message::Friends(Said::Close));
        assert!(ana.circle.lives.is_empty() && ana.circle.stranger.is_none());
        let _ = ana.talk_to(l);
        write(&mut ana, l, "  ");
        assert!(ana.settings.friends.is_empty());
        write(&mut ana, l, "oi, posso te adicionar?");
        write(&mut ana, l, "sou do servidor");
        let friend = |app: &App| app.settings.friends[0].clone();
        assert_eq!((friend(&ana).bond, friend(&ana).waiting.len()), (Bond::Asked, 2));
        let lines = |app: &App, key| {
            let lines = app.circle.lives[&key].talk.chat.lines.iter();
            lines.map(|line| (line.text.clone(), line.waits_for.is_some())).collect::<Vec<_>>()
        };
        assert!(lines(&ana, l).iter().all(|(_, waits)| *waits));
        // No arquivo, não dá para ler. Aberto de novo, elas continuam esperando.
        let file = std::fs::read_to_string(home.join("friends.toml"));
        let file = file.or_else(|_| std::fs::read_to_string(home.join("Settings/friends.toml")));
        assert!(!file.unwrap().contains("adicionar"));
        assert_eq!(Store::at(&home).load().friends[0].waiting, friend(&ana).waiting);
        ana.circle.lives.clear();
        ana.sync_friends();
        assert_eq!(lines(&ana, l).len(), 2);

        until([&mut ana, &mut leo], "pedido", |_, leo| leo.settings.friends.len() == 1);
        assert!(leo.circle.lives.is_empty(), "antes de aceitar, nada aparece");
        let code = ana.code.clone().unwrap();
        let _ = leo.update(Message::Friends(Said::Answer(code, true)));
        until([&mut ana, &mut leo], "chegar", |ana, leo| {
            leo.circle.lives.get(&a).is_some_and(|live| live.talk.chat.lines.len() == 2)
                && lines(ana, l).iter().all(|(_, waits)| !waits)
        });
        assert_eq!(lines(&leo, a)[0].0, "oi, posso te adicionar?");
        assert!(friend(&ana).waiting.is_empty() && friend(&ana).bond == Bond::Friends);

        // Com o amigo fora, também espera.
        leo.circle.close().into_iter().for_each(|thread| thread.join().unwrap());
        for _ in 0..400 {
            let _ = ana.update(Message::Tick);
            if !ana.circle.lives[&l].is_online() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        write(&mut ana, l, "até amanhã");
        assert_eq!(friend(&ana).waiting, ["até amanhã"]);
        until([&mut ana, &mut leo], "chegar depois", |ana, leo| {
            let talk = leo.circle.lives.get(&a).map(|live| &live.talk.chat.lines);
            talk.is_some_and(|lines| lines.iter().any(|line| line.text == "até amanhã"))
                && friend(ana).waiting.is_empty()
        });

        // Ana abre o programa outro dia: a conversa volta, mesmo sem Leo.
        let record = ana.talk.journal.record.clone().unwrap();
        until([&mut ana, &mut leo], "registro", |_, _| {
            crate::past::recall(&record, a, u64::MAX).get(&l).is_some_and(|it| it.lines.len() == 3)
        });
        leo.circle.close().into_iter().for_each(|thread| thread.join().unwrap());
        ana.circle.close().into_iter().for_each(|thread| thread.join().unwrap());
        ana.sync_friends();
        assert!(lines(&ana, l).is_empty());
        let past = crate::past::recall(&record, a, u64::MAX);
        let _ = ana.update(Message::Friends(Said::Recalled(l, past.clone())));
        assert!(lines(&ana, l).is_empty(), "de outra conta");
        let _ = ana.update(Message::Friends(Said::Recalled(a, past)));
        let texts: Vec<_> = lines(&ana, l).into_iter().map(|(text, _)| text).collect();
        assert_eq!(texts, ["oi, posso te adicionar?", "sou do servidor", "até amanhã"]);
        // Apagada, some da tela, e o que esperava por ele não vai mais.
        ana.settings.friends[0].waiting.push("esquece".into());
        let code = friend(&ana).code;
        let _ = ana.update(Message::Friends(Said::Erase(code)));
        assert!(lines(&ana, l).is_empty() && friend(&ana).waiting.is_empty());
        assert!(ana.circle.past.is_empty());
        crate::past::erase(&record, a, l).unwrap();
        assert!(record.read().is_empty());
        drop((ana, leo));
        std::fs::remove_dir_all(home).unwrap();
    }

    /// Um chama o outro pela lista de amigos, e a sala aparece aberta para quem saiu dela.
    #[test]
    #[ignore = "usa o microfone deste computador"]
    fn a_friend_is_called_into_the_room() {
        use crate::ui::friends::FriendsMessage as Said;
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        for app in [&mut ana, &mut leo] {
            let _ = app.update(Message::Friends(Said::Enable(true)));
        }
        let id = |app: &App| app.code.clone().unwrap();
        let key = |app: &App| app.identity.as_ref().unwrap().key();
        let _ = ana.update(Message::Friends(Said::Draft(id(&leo))));
        let _ = ana.update(Message::Friends(Said::Add));
        until([&mut ana, &mut leo], "pedido", |_, leo| leo.settings.friends.len() == 1);
        let _ = leo.update(Message::Friends(Said::Answer(id(&ana), true)));
        let (a, l) = (key(&ana), key(&leo));
        let online = |app: &App, key| app.circle.lives.get(&key).is_some_and(|it| it.is_online());
        until([&mut ana, &mut leo], "online", |ana, leo| online(ana, l) && online(leo, a));
        // Quem escreve aparece para o outro. Quem está invisível, não.
        let _ = leo.update(Message::Friends(Said::Open(a)));
        let writes = |app: &App, key| app.circle.lives[&key].talk.chat.writers().count();
        let _ = ana.update(Message::Friend(l, ChatMessage::Draft("oi".into())));
        until([&mut ana, &mut leo], "escrevendo", |_, leo| writes(leo, a) == 1);
        let _ = ana.update(Message::Friend(l, ChatMessage::Send));
        until([&mut ana, &mut leo], "escreveu", |_, leo| writes(leo, a) == 0);
        let _ = leo.update(Message::Friends(Said::Close));
        // Fora de uma sala não há para onde chamar.
        let _ = ana.update(Message::Friends(Said::Invite(l)));
        assert!(ana.rings.calling.is_empty());
        // “Chamar” abre uma sala só para os dois, que não fica salva. Leo recusa, e Ana fica sabendo.
        let _ = ana.update(Message::Friends(Said::Call(l)));
        assert_eq!(ana.settings.rooms.len(), 0);
        until([&mut ana, &mut leo], "tocando", |_, leo| leo.rings.called.len() == 1);
        assert_eq!(leo.rings.called[0].room, "Ana e Leo");
        until([&mut ana, &mut leo], "recebida", |ana, _| ana.news.is_some());
        let _ = leo.update(Message::AnswerCall(a, false));
        until([&mut ana, &mut leo], "recusada", |ana, _| {
            ana.news.as_ref().is_some_and(|(words, _)| words.contains("recusou"))
        });
        // Chama de novo e desiste: para de tocar do outro lado.
        let _ = ana.update(Message::Friends(Said::Call(l)));
        until([&mut ana, &mut leo], "tocando de novo", |ana, leo| {
            leo.rings.called.len() == 1 && ana.rings.calling.is_empty()
        });
        ana.close_call(false);
        until([&mut ana, &mut leo], "desistiu", |_, leo| leo.rings.called.is_empty());
        assert!(ana.settings.rooms.is_empty() && leo.news.take().is_some());
        // Ocupado, Leo nem vê a chamada, e Ana sabe por quê.
        let mood = |app: &App, key| app.circle.lives[&key].mood();
        let _ = leo.update(Message::Mood(Mood::Busy));
        until([&mut ana, &mut leo], "ocupado", |ana, _| mood(ana, l) == Some(Mood::Busy));
        let _ = ana.update(Message::Friends(Said::Call(l)));
        until([&mut ana, &mut leo], "está ocupado", |ana, leo| {
            assert!(leo.rings.called.is_empty());
            ana.news.as_ref().is_some_and(|(words, _)| words.contains("ocupado"))
        });
        ana.close_call(false);
        // Invisível, parece fora, e as mensagens chegam sem entregar isso.
        let _ = leo.update(Message::Mood(Mood::Invisible));
        until([&mut ana, &mut leo], "sumir", |ana, _| !online(ana, l));
        let _ = ana.update(Message::Friend(l, ChatMessage::Draft("está aí?".into())));
        let _ = ana.update(Message::Friend(l, ChatMessage::Send));
        until([&mut ana, &mut leo], "chegar", |_, leo| {
            leo.circle.lives[&a].talk.chat.lines.iter().any(|line| line.text == "está aí?")
        });
        let seems_late =
            |app: &App| app.circle.lives[&l].talk.chat.lines.last().unwrap().seems_late.is_some();
        assert!(seems_late(&ana));
        // Ana pediu para saber quando ele voltasse.
        let _ = ana.update(Message::Friends(Said::Tell(l, true)));
        ana.news = None;
        // Volta, e conta o que está jogando.
        leo.moods_play_for_test("Counter-Strike 2", 4980);
        let _ = leo.update(Message::Mood(Mood::Online));
        until([&mut ana, &mut leo], "jogando", |ana, _| {
            ana.circle.lives[&l].playing().is_some_and(|it| {
                it.name == "Counter-Strike 2" && it.since.elapsed().as_secs() / 60 == 83
            })
        });
        // O ícone veio junto, e aparece dos dois lados.
        until([&mut ana, &mut leo], "o ícone", |ana, leo| {
            ana.portraits.icon(Some(l)).is_some() && leo.portraits.icon(None).is_some()
        });
        assert!(!seems_late(&ana) && online(&ana, l));
        until([&mut ana, &mut leo], "o aviso", |ana, _| {
            ana.news.as_ref().is_some_and(|(words, _)| words.contains("está online"))
        });
        // A frase só vai quando ele para de escrever, e some quando é apagada.
        let phrase = |app: &App| app.circle.lives[&l].phrase().map(str::to_owned);
        for text in ["J", "Já volt", "Já volto  "] {
            let _ = leo.update(Message::Phrase(text.into()));
        }
        until([&mut ana, &mut leo], "a frase", |ana, _| {
            let seen = phrase(ana);
            assert!(seen.is_none() || seen.as_deref() == Some("Já volto"), "{seen:?}");
            seen.is_some()
        });
        let _ = leo.update(Message::Phrase(String::new()));
        until([&mut ana, &mut leo], "sem frase", |ana, _| phrase(ana).is_none());
        leo.circle.lives.get_mut(&a).unwrap().talk.chat.read();
        leo.news = None;
        // Silenciado, o que ele escreve chega sem avisar.
        let _ = leo.update(Message::Friends(Said::Quiet(a, Some(3600))));
        for text in ["oi", "psiu"] {
            let _ = ana.update(Message::Friend(l, ChatMessage::Draft(text.into())));
            let _ = ana.update(Message::Friend(l, ChatMessage::Send));
        }
        until([&mut ana, &mut leo], "por ler", |_, leo| leo.circle.lives[&a].talk.chat.unread == 2);
        assert!(leo.circle.unread() == 0 && !leo.is_calling && leo.news.is_none());
        let _ = leo.update(Message::Friends(Said::Quiet(a, None)));
        assert_eq!(leo.circle.unread(), 2);
        let _ = ana.update(Message::PrepareRoom);
        let _ = ana.update(Message::Enter);
        until([&mut ana, &mut leo], "convite", |ana, _| call(ana).snapshot.key.is_some());
        let _ = ana.update(Message::Friends(Said::Invite(l)));
        until([&mut ana, &mut leo], "chamado", |ana, leo| {
            leo.rings.called.len() == 1 && ana.rings.calling.is_empty() && ana.news.is_some()
        });
        let _ = leo.update(Message::AnswerCall(a, true));
        assert!(matches!(leo.stage, Stage::Call(..)) && leo.rings.called.is_empty());
        until([&mut ana, &mut leo], "juntos", |ana, leo| {
            [ana, leo].iter().all(|app| call(app).snapshot.people.iter().any(|it| it.connected))
        });
        // Quem já está na sala não é incomodado.
        let _ = ana.update(Message::Friends(Said::Invite(l)));
        until([&mut ana, &mut leo], "respondido", |ana, _| ana.rings.calling.is_empty());
        assert!(leo.rings.called.is_empty());
        // Leo sai, e a sala segue aberta com Ana.
        until([&mut ana, &mut leo], "salva", |_, leo| leo.settings.rooms.len() == 1);
        leo.close_call(false);
        let secret = |app: &App| {
            let key: RoomKey = app.settings.rooms[0].key.parse().unwrap();
            key.invite.secret
        };
        assert_eq!(is_open(&leo.servers, &secret(&leo)), Some(true));
        // Ana pode chamar de novo quem já esteve aqui, com um clique.
        until([&mut ana, &mut leo], "sem Leo", |ana, _| ana.absent() == [l]);
        let _ = ana.update(Message::CallAll);
        until([&mut ana, &mut leo], "chamado outra vez", |_, leo| leo.rings.called.len() == 1);
        let _ = leo.update(Message::AnswerCall(a, false));
        ana.close_call(true);
        until([&mut ana, &mut leo], "vazia", |_, leo| {
            is_open(&leo.servers, &secret(leo)) == Some(false)
        });
    }

    /// Um programa cria, o outro entra, os dois saem, e o convidado abre a sala outra vez.
    /// O outro volta colando o mesmo convite.
    #[test]
    #[ignore = "usa o microfone deste computador"]
    fn guest_reopens_a_saved_room() {
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        let _ = ana.update(Message::PrepareRoom);
        let _ = ana.update(Message::GuestsReopen(true));
        let _ = ana.update(Message::Enter);
        until([&mut ana, &mut leo], "convite", |ana, _| call(ana).snapshot.key.is_some());
        // Quem cria e pede para guardar já a tem, e os outros também vão poder abri-la.
        until([&mut ana, &mut leo], "minha", |ana, _| ana.settings.rooms.len() == 1);
        let invite = call(&ana).snapshot.invite.clone().unwrap().to_string();
        let join = |app: &mut App| {
            let _ = app.update(Message::Pasted(Some(invite.clone())));
            let _ = app.update(Message::PrepareJoin);
            let _ = app.update(Message::Enter);
            let _ = app.update(Message::ToggleDeafen);
        };
        let met = |app: &App| call(app).snapshot.people.iter().any(|p| p.connected);
        join(&mut leo);
        until([&mut ana, &mut leo], "conexão", |ana, leo| met(ana) && met(leo));
        until([&mut ana, &mut leo], "guardada", |ana, leo| {
            ana.settings.rooms.len() == 1 && leo.settings.rooms.len() == 1
        });
        assert_eq!(ana.settings.rooms[0].people, ["Leo"]);
        assert_eq!(leo.settings.rooms[0].name, call(&ana).snapshot.room);
        let _ = ana.update(Message::Leave);
        let _ = leo.update(Message::Leave);
        std::thread::sleep(Duration::from_secs(4));

        let _ = leo.update(Message::Reopen(0));
        let _ = leo.update(Message::Enter);
        let _ = leo.update(Message::ToggleDeafen);
        until([&mut leo, &mut ana], "reabriu", |leo, _| call(leo).snapshot.key.is_some());
        assert!(call(&leo).snapshot.is_host);
        assert_eq!(call(&leo).snapshot.invite.as_ref().unwrap().to_string(), invite);
        join(&mut ana);
        until([&mut ana, &mut leo], "conexão", |ana, leo| met(ana) && met(leo));
        assert_eq!((ana.settings.rooms.len(), leo.settings.rooms.len()), (1, 1));

        // Cada um reconhece o outro da primeira vez, e Ana, que criou a sala, a recebe de volta.
        until([&mut ana, &mut leo], "provas", |ana, leo| {
            !ana.met.is_empty() && !leo.met.is_empty()
        });
        assert_eq!((ana.settings.people.len(), leo.settings.people.len()), (1, 1));
        assert!(ana.doubted.is_empty() && leo.doubted.is_empty());
        let _ = ana.update(Message::ClaimRoom);
        until([&mut ana, &mut leo], "devolvida", |ana, leo| {
            call(ana).snapshot.is_host && !call(leo).snapshot.is_host
        });
        let _ = ana.update(Message::RoomName("Toca".into()));
        let _ = ana.update(Message::RenameRoom);
        until([&mut ana, &mut leo], "nome", |_, leo| leo.settings.rooms[0].name == "Toca");
        let _ = leo.update(Message::Favorite(0));
        assert!(leo.settings.rooms[0].favorite);
        let _ = ana.update(Message::MakeHost(call(&ana).snapshot.people[0].id));
        until([&mut ana, &mut leo], "troca", |_, leo| call(leo).snapshot.is_host);

        // Quem é tirado esquece a sala.
        let id = call(&leo).snapshot.people[0].id;
        call(&leo).room().remove(id);
        until([&mut ana, &mut leo], "aviso", |ana, _| ana.notice.is_some());
        assert!(ana.settings.rooms.is_empty() && leo.settings.rooms.len() == 1);
    }

    /// Um desconhecido espera na porta, a imagem dele espera um clique, e a sala salva que outra
    /// pessoa abriu só é entrada se eu quiser.
    #[test]
    #[ignore = "usa o microfone deste computador"]
    fn strangers_wait_and_their_pictures_too() {
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        let home = std::env::temp_dir().join(format!("turma-estranho-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let _ = ana.update(Message::Approval(true));
        let _ = ana.update(Message::PrepareRoom);
        let _ = ana.update(Message::GuestsReopen(true));
        let _ = ana.update(Message::Enter);
        until([&mut ana, &mut leo], "convite", |ana, _| call(ana).snapshot.key.is_some());
        let invite = call(&ana).snapshot.invite.clone().unwrap().to_string();
        let join = |app: &mut App| {
            let _ = app.update(Message::Pasted(Some(invite.clone())));
            let _ = app.update(Message::PrepareJoin);
            let _ = app.update(Message::Enter);
            let _ = app.update(Message::ToggleDeafen);
        };
        let met = |app: &App| call(app).snapshot.people.iter().any(|it| it.identity.is_some());
        join(&mut leo);
        until([&mut ana, &mut leo], "espera", |ana, leo| {
            call(ana).snapshot.arrivals.len() == 1
                && call(leo).snapshot.phase == nekoyobu_network::Phase::Waiting
        });
        let key = leo.identity.as_ref().unwrap().key();
        assert_eq!(call(&ana).snapshot.arrivals[0].key, Some(key));
        assert!(ana.settings.people.is_empty());
        let _ = ana.update(Message::Decide(call(&ana).snapshot.arrivals[0].id, true));
        until([&mut ana, &mut leo], "entrou", |ana, leo| met(ana) && met(leo));

        // A imagem é oferecida, e só vem quando Ana pede.
        let print = home.join("print.png");
        image::RgbImage::from_pixel(64, 64, image::Rgb([200, 30, 90])).save(&print).unwrap();
        let send = |app: &mut App| {
            let file = attachment(print.clone()).unwrap();
            let _ = app.update(Message::Chat(ChatMessage::Attached(vec![file])));
            let _ = app.update(Message::Chat(ChatMessage::Send));
        };
        send(&mut leo);
        until([&mut ana, &mut leo], "oferta", |ana, _| !ana.talk.chat.lines.is_empty());
        for _ in 0..40 {
            let _ = (ana.update(Message::Tick), leo.update(Message::Tick));
            std::thread::sleep(TICK);
        }
        let file = ana.talk.chat.lines[0].files[0].clone();
        assert!(file.is_held(&call(&ana).snapshot) && file.here(&call(&ana).snapshot).is_none());
        let _ = ana.update(Message::Chat(ChatMessage::Show(file.id)));
        until([&mut ana, &mut leo], "imagem", |ana, _| {
            ana.talk.chat.lines[0].files[0].here(&call(ana).snapshot).is_some()
        });

        // Da próxima vez, já se conhecem: entra direto, e a imagem aparece.
        let _ = leo.update(Message::Leave);
        until([&mut ana, &mut leo], "saiu", |ana, _| call(ana).snapshot.people.is_empty());
        join(&mut leo);
        until([&mut ana, &mut leo], "voltou", |ana, leo| met(ana) && met(leo));
        let before = ana.talk.chat.lines.len();
        send(&mut leo);
        until([&mut ana, &mut leo], "sozinha", |ana, _| {
            let line = ana.talk.chat.lines.get(before);
            line.is_some_and(|line| line.files[0].here(&call(ana).snapshot).is_some())
        });

        // Leo volta à sala salva, mas esqueceu quem é Ana, que a abriu, e o dono é outro.
        let _ = leo.update(Message::Leave);
        until([&mut ana, &mut leo], "saiu de novo", |ana, _| call(ana).snapshot.people.is_empty());
        leo.settings.people.clear();
        leo.settings.rooms[0].owner = None;
        let _ = leo.update(Message::Reopen(0));
        let _ = leo.update(Message::Enter);
        until([&mut leo, &mut ana], "dúvida", |leo, _| leo.strange.is_some());
        assert!(matches!(leo.stage, Stage::Home) && leo.settings.people.is_empty());
        assert_eq!(leo.strange.as_ref().unwrap().name, "Ana");
        let _ = leo.update(Message::Stranger(true));
        until([&mut ana, &mut leo], "assim mesmo", |ana, leo| met(ana) && met(leo));
        assert!(leo.strange.is_none() && leo.settings.people.len() == 1);
        drop((ana, leo));
        std::fs::remove_dir_all(home).unwrap();
    }

    /// A sala fica com quem a criou, salvo se essa pessoa quiser o contrário.
    #[test]
    #[ignore = "usa o microfone deste computador"]
    fn rooms_follow_what_their_creator_decided() {
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        let met = |app: &App| call(app).snapshot.people.iter().any(|p| p.connected);
        let meet = |ana: &mut App, leo: &mut App| {
            let _ = ana.update(Message::Enter);
            until([ana, leo], "convite", |ana, _| call(ana).snapshot.key.is_some());
            let invite = call(ana).snapshot.invite.clone().unwrap().to_string();
            let _ = leo.update(Message::Pasted(Some(invite)));
            let _ = leo.update(Message::PrepareJoin);
            let _ = leo.update(Message::Enter);
            let _ = leo.update(Message::ToggleDeafen);
            until([ana, leo], "conexão", |ana, leo| met(ana) && met(leo));
        };
        let leave = |ana: &mut App, leo: &mut App| {
            let _ = ana.update(Message::Leave);
            until([ana, leo], "Leo assume", |_, leo| call(leo).snapshot.is_host);
            let _ = leo.update(Message::Leave);
            // A despedida chega ao ponto de encontro.
            std::thread::sleep(Duration::from_secs(4));
        };
        // Sem guardar, a sala some para os dois.
        let _ = ana.update(Message::PrepareRoom);
        let _ = ana.update(Message::KeepRoom(false));
        meet(&mut ana, &mut leo);
        leave(&mut ana, &mut leo);
        assert!(ana.settings.rooms.is_empty() && leo.settings.rooms.is_empty());

        let _ = ana.update(Message::PrepareRoom);
        let _ = ana.update(Message::KeepRoom(true));
        assert!(!ana.guests_open, "os outros só reabrem se ela deixar");
        meet(&mut ana, &mut leo);
        until([&mut ana, &mut leo], "guardada", |ana, leo| {
            ana.settings.rooms.len() == 1 && leo.settings.rooms.len() == 1
        });
        leave(&mut ana, &mut leo);
        assert!(!ana.settings.rooms[0].is_locked() && leo.settings.rooms[0].is_locked());
        let _ = leo.update(Message::Reopen(0));
        let _ = leo.update(Message::Enter);
        until([&mut leo, &mut ana], "fechada", |leo, _| leo.notice.is_some());
        assert_eq!(leo.notice.as_deref(), Some(leo.t().end.asleep));

        // Ela a abre de novo, agora para todos, com o mesmo convite.
        let _ = ana.update(Message::Reopen(0));
        let _ = ana.update(Message::GuestsReopen(true));
        assert!(!ana.settings.interface.guests_reopen, "vale só para esta sala");
        meet(&mut ana, &mut leo);
        until([&mut ana, &mut leo], "liberada", |_, leo| !leo.settings.rooms[0].is_locked());
        assert_eq!((ana.settings.rooms.len(), leo.settings.rooms.len()), (1, 1));
        leave(&mut ana, &mut leo);
        let _ = leo.update(Message::Reopen(0));
        let _ = leo.update(Message::Enter);
        until([&mut leo, &mut ana], "reabriu", |leo, _| call(leo).snapshot.key.is_some());
        assert!(call(&leo).snapshot.is_host);
        let _ = leo.update(Message::Leave);
    }

    /// Trocar de versão no meio da chamada: sai, e o programa que abre volta à mesma sala, com o
    /// microfone como estava.
    #[test]
    #[ignore = "usa o microfone deste computador e o ponto de encontro"]
    fn updating_in_a_call_comes_back_to_it() {
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        let _ = ana.update(Message::PrepareRoom);
        let _ = ana.update(Message::Enter);
        until([&mut ana, &mut leo], "convite", |ana, _| call(ana).snapshot.key.is_some());
        let invite = call(&ana).snapshot.invite.clone().unwrap().to_string();
        let _ = leo.update(Message::Pasted(Some(invite)));
        let _ = leo.update(Message::PrepareJoin);
        let _ = leo.update(Message::Enter);
        let met = |app: &App| call(app).snapshot.people.iter().any(|p| p.connected);
        until([&mut ana, &mut leo], "conexão", |ana, leo| met(ana) && met(leo));
        let _ = leo.update(Message::ToggleDeafen);
        let room = call(&leo).snapshot.room.clone();
        until([&mut ana, &mut leo], "sala guardada", |_, leo| leo.settings.rooms.len() == 1);

        leo.step_out();
        let saved = leo.settings.interface.resume;
        assert_eq!(saved, Some(Resume { room: 0, muted: true, deafened: true }));
        assert!(matches!(leo.stage, Stage::Home));
        // O programa novo só tem o que foi gravado.
        let servers = leo.servers.clone();
        let mut leo = App::new(leo.settings.clone(), None, None);
        leo.servers = servers;
        let _ = leo.resume();
        assert!(leo.settings.interface.resume.is_none() && !leo.settings.audio.join_muted);
        until([&mut ana, &mut leo], "volta", |ana, leo| met(ana) && met(leo));
        assert_eq!(call(&leo).snapshot.room, room);
        assert!(call(&leo).mute().is_deafened() && !call(&leo).mute().sends_voice());
        // Sozinha em uma sala nova, também volta.
        let _ = leo.update(Message::Leave);
        ana.step_out();
        assert!(ana.settings.interface.resume.is_some_and(|it| !it.muted && !it.deafened));
    }

    /// Sair e voltar traz de novo todas as telas, mesmo a que está parada. Precisa do jogo simulado
    /// e de uma janela chamada “Janela parada de teste”.
    #[test]
    #[ignore = "usa a tela, a placa de vídeo e o microfone deste computador"]
    fn every_screen_comes_back_after_leaving() {
        crate::graphics::prefer_direct3d12();
        let mut apps = [app("Ana"), app("Leo"), app("Bia")];
        let step = |apps: &mut [App; 3]| {
            std::thread::sleep(TICK);
            for app in apps {
                let _ = app.update(Message::Tick);
            }
        };
        let wait = |apps: &mut [App; 3], what: &str, done: &dyn Fn(&[App; 3]) -> bool| {
            let start = Instant::now();
            while !done(apps) {
                assert!(start.elapsed() < Duration::from_secs(12), "não aconteceu: {what}");
                step(apps);
            }
            start.elapsed()
        };
        let _ = apps[0].update(Message::PrepareRoom);
        let _ = apps[0].update(Message::Enter);
        wait(&mut apps, "convite", &|apps| call(&apps[0]).snapshot.invite.is_some());
        let invite = call(&apps[0]).snapshot.invite.clone().unwrap().to_string();
        let enter = |app: &mut App, invite: &str| {
            let _ = app.update(Message::Pasted(Some(invite.to_owned())));
            let _ = app.update(Message::PrepareJoin);
            let _ = app.update(Message::Enter);
            let _ = app.update(Message::ToggleDeafen);
        };
        enter(&mut apps[1], &invite);
        enter(&mut apps[2], &invite);
        let met = |app: &App| {
            let people = &call(app).snapshot.people;
            people.len() == 2 && people.iter().all(|person| person.connected)
        };
        wait(&mut apps, "todos", &|apps| apps.iter().all(met));
        let found = share::find();
        for (app, name) in [(0, "simulado"), (1, "parada")] {
            let source = found.sources.iter().find(|it| it.source.name.contains(name));
            let source = source.unwrap_or_else(|| panic!("falta a janela {name}")).source.clone();
            for message in [
                ShareMessage::Open,
                ShareMessage::Found(found.clone()),
                ShareMessage::Pick(source.id),
                ShareMessage::Height(720),
                ShareMessage::Start,
            ] {
                let _ = apps[app].update(Message::Share(message));
            }
        }
        let shown = |app: &App| {
            let screens = app.tiles.iter().filter(|tile| matches!(tile.owner, Owner::Peer(_)));
            screens
                .filter(|tile| tile.screen.as_ref().is_some_and(|it| it.latest().is_some()))
                .count()
        };
        // Desenhar uma vez diz em qual placa está a janela.
        wait(&mut apps, "anúncios", &|apps| apps[2].tiles.len() == 2);
        let mut screen = iced_test::Simulator::new(apps[2].view());
        let _ = screen.snapshot(&apps[2].theme(window::Id::unique())).unwrap();
        drop(screen);
        watch_all(&mut apps[2]);
        wait(&mut apps, "as duas telas", &|apps| shown(&apps[2]) == 2);
        let mut slowest = Duration::ZERO;
        for turn in 0..10_u64 {
            let _ = apps[2].update(Message::Leave);
            // Voltas rápidas e demoradas, com e sem alguém mais assistindo.
            let pause = Instant::now();
            while pause.elapsed() < Duration::from_millis(100 + 500 * (turn % 4)) {
                step(&mut apps);
            }
            enter(&mut apps[2], &invite);
            wait(&mut apps, "volta", &|apps| met(&apps[2]) && apps[2].tiles.len() == 2);
            watch_all(&mut apps[2]);
            let took = wait(&mut apps, "telas de volta", &|apps| shown(&apps[2]) == 2);
            println!("volta {turn}: {took:?}");
            slowest = slowest.max(took);
        }
        println!("a mais demorada: {slowest:?}");
    }

    /// Ana grava, e Leo ouve sem precisar aceitar o arquivo.
    #[test]
    #[ignore = "usa o microfone deste computador"]
    fn a_voice_message_is_recorded_and_heard() {
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        let _ = ana.update(Message::PrepareRoom);
        let _ = ana.update(Message::Enter);
        until([&mut ana, &mut leo], "convite", |ana, _| call(ana).snapshot.invite.is_some());
        let invite = call(&ana).snapshot.invite.clone().unwrap().to_string();
        let _ = leo.update(Message::Pasted(Some(invite)));
        let _ = leo.update(Message::PrepareJoin);
        let _ = leo.update(Message::Enter);
        let met = |app: &App| call(app).snapshot.people.iter().any(|p| p.connected);
        until([&mut ana, &mut leo], "conexão", |ana, leo| met(ana) && met(leo));
        for app in [&mut ana, &mut leo] {
            let _ = app.update(Message::ToggleSide(Side::Chat));
            // De alguém que acabou de conhecer, ela esperaria, como uma imagem.
            app.newcomers.clear();
        }
        let chat = |app: &mut App, it| drop(app.update(Message::Chat(it)));
        chat(&mut ana, ChatMessage::Record);
        until([&mut ana, &mut leo], "gravar", |ana, _| {
            let recorder = ana.talk.chat.recorder.as_ref().unwrap();
            recorder.length() > Duration::from_millis(1500)
        });
        // Fora da janela não há quem rode a tarefa: o arquivo é feito aqui, como ela faria.
        let recorder = ana.talk.chat.recorder.take().unwrap();
        let place = ana.talk.album.place_pasted().unwrap();
        let file = attachment(keep_audio(recorder, &place).unwrap()).unwrap();
        chat(&mut ana, ChatMessage::Spoken(vec![file]));
        assert!(ana.talk.chat.files.is_empty());
        let card = |app: &App| Some(app.talk.chat.lines.first()?.files.first()?.clone());
        until([&mut ana, &mut leo], "chegar sozinha", |_, leo| {
            card(leo).is_some_and(|it| it.here(&call(leo).snapshot).is_some())
        });
        for app in [&mut ana, &mut leo] {
            let id = card(app).unwrap().id;
            chat(app, ChatMessage::Volume(0));
            chat(app, ChatMessage::Play(id));
        }
        until([&mut ana, &mut leo], "tocar nos dois", |ana, leo| {
            [ana, leo].iter().all(|app| {
                let state = app.talk.showing.as_ref().map(Showing::state);
                state.is_some_and(|it| it.position > Duration::from_millis(500))
            })
        });
        let _ = ana.update(Message::Leave);
        let _ = leo.update(Message::Leave);
    }

    /// Só quem manda o link abre a página. O outro recebe a prévia pronta.
    #[test]
    #[ignore = "usa o microfone deste computador e liga para o YouTube"]
    fn link_arrives_with_its_preview() {
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        let _ = ana.update(Message::PrepareRoom);
        let _ = ana.update(Message::Enter);
        until([&mut ana, &mut leo], "convite", |ana, _| call(ana).snapshot.invite.is_some());
        let invite = call(&ana).snapshot.invite.clone().unwrap().to_string();
        let _ = leo.update(Message::Pasted(Some(invite)));
        let _ = leo.update(Message::PrepareJoin);
        let _ = leo.update(Message::Enter);
        let met = |app: &App| call(app).snapshot.people.iter().any(|p| p.connected);
        until([&mut ana, &mut leo], "conexão", |ana, leo| met(ana) && met(leo));
        // Reduzir o áudio total aparece para os outros, e volta ao normal.
        let _ = ana.update(Message::Reduce(50));
        let reduced = |leo: &App| call(leo).snapshot.people[0].reduced;
        until([&mut ana, &mut leo], "redução", |_, leo| reduced(leo) == 50);
        let _ = ana.update(Message::Reduce(50));
        until([&mut ana, &mut leo], "normal", |_, leo| reduced(leo) == 0);

        let link = "https://www.youtube.com/watch?v=jNQXAC9IVRw";
        let _ = ana.update(Message::Chat(ChatMessage::Draft(format!("olha: {link}."))));
        let _ = ana.update(Message::Chat(ChatMessage::Send));
        // Fora da janela não há quem rode a tarefa: a busca é feita aqui, como ela faria.
        let found = preview::look(preview::first(&ana.talk.chat.lines[0].text).unwrap());
        let Author::Me(number) = ana.talk.chat.lines[0].author else { panic!() };
        let _ = ana.update(Message::Chat(ChatMessage::Looked(number, None, found)));
        until([&mut ana, &mut leo], "prévia", |_, leo| {
            leo.talk.chat.lines.first().is_some_and(|line| line.preview.is_some())
        });
        for app in [&ana, &leo] {
            let card = app.talk.chat.lines[0].preview.as_ref().unwrap();
            assert_eq!((card.link.as_str(), card.site.as_str()), (link, "youtube.com"));
            assert_eq!(card.title, "Me at the zoo");
        }
        // A imagem, só para quem a mandou: Leo acabou de conhecer Ana.
        let picture = |app: &App| {
            let card = app.talk.chat.lines[0].preview.as_ref().unwrap();
            card.picture.as_ref().map(|(_, size)| size.0)
        };
        assert!(picture(&ana).is_some_and(|width| width >= 300) && picture(&leo).is_none());
    }

    /// Vídeo e imagem no chat, do clique até sair da sala. Os vídeos são de `tools/film-test.ps1`,
    /// e as fotos ficam em `target/telas-reais`.
    #[test]
    #[ignore = "usa a placa de vídeo e o som deste computador"]
    fn film_plays_before_it_is_saved() {
        use iced_test::Simulator;

        crate::graphics::prefer_direct3d12();
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        let _ = ana.update(Message::PrepareRoom);
        let _ = ana.update(Message::Enter);
        until([&mut ana, &mut leo], "convite", |ana, _| call(ana).snapshot.invite.is_some());
        let invite = call(&ana).snapshot.invite.clone().unwrap().to_string();
        let _ = leo.update(Message::Pasted(Some(invite)));
        let _ = leo.update(Message::PrepareJoin);
        let _ = leo.update(Message::Enter);
        until([&mut ana, &mut leo], "conexão", |ana, leo| {
            let met = |app: &App| call(app).snapshot.people.iter().any(|p| p.connected);
            met(ana) && met(leo)
        });
        let _ = leo.update(Message::ToggleSide(Side::Chat));
        let photo = |app: &App, name: &str, mouse: (f32, f32)| {
            let size = iced::Size::new(1264.0, 761.0);
            let mut screen = Simulator::with_size(iced::Settings::default(), size, app.view());
            let at = Point::new(mouse.0, mouse.1);
            screen.point_at(at);
            let moved = iced::mouse::Event::CursorMoved { position: at };
            let _ = screen.simulate([iced::Event::Mouse(moved)]);
            let shot = screen.snapshot(&app.theme(window::Id::unique())).unwrap();
            let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/telas-reais");
            let _ = std::fs::create_dir_all(folder);
            let path = std::path::Path::new(folder).join(name);
            let _ = std::fs::remove_file(path.with_file_name(format!("{name}-wgpu.png")));
            assert!(shot.matches_image(path).unwrap());
        };
        let chat = |app: &mut App, message| drop(app.update(Message::Chat(message)));
        let film = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/filmes/h264.mp4");
        let film = PathBuf::from(film);
        chat(&mut ana, ChatMessage::Attached(vec![attachment(film.clone()).unwrap()]));
        chat(&mut ana, ChatMessage::Send);
        until([&mut ana, &mut leo], "oferta", |_, leo| !leo.talk.chat.lines.is_empty());
        let id = leo.talk.chat.lines[0].files[0].id;
        photo(&leo, "video-oferta", (600.0, 700.0));
        assert!(leo.talk.chat.file(id).unwrap().here(&call(&leo).snapshot).is_none());

        chat(&mut leo, ChatMessage::Play(id));
        let playing = |leo: &App| leo.talk.showing.as_ref().map(Showing::state);
        until([&mut ana, &mut leo], "vídeo tocando", |_, leo| {
            let state = playing(leo);
            assert!(state.as_ref().is_none_or(|it| it.trouble.is_none()), "{state:?}");
            state.is_some_and(|state| state.position > Duration::from_millis(1500))
        });
        photo(&leo, "video-tocando", (1110.0, 180.0));
        chat(&mut leo, ChatMessage::Enlarge(Some(id)));
        chat(&mut leo, ChatMessage::GoTo(0.5));
        until([&mut ana, &mut leo], "pulo", |_, leo| {
            let at = playing(leo).unwrap().position;
            at > Duration::from_millis(4200) && at < Duration::from_secs(6)
        });
        photo(&leo, "video-ampliado", (640.0, 380.0));
        let kept = leo.talk.chat.file(id).unwrap().here(&call(&leo).snapshot).unwrap().to_owned();
        assert!(kept.starts_with(std::env::temp_dir()) && kept.ends_with("h264.mp4"), "{kept:?}");
        // Fechar tudo não deixa som sem dono.
        chat(&mut leo, ChatMessage::Enlarge(None));
        let _ = leo.update(Message::ToggleSide(Side::Chat));
        until([&mut ana, &mut leo], "pausa", |_, leo| playing(leo).unwrap().paused);
        // Quem mandou também toca, direto do original.
        let mine = ana.talk.chat.lines[0].files[0].id;
        chat(&mut ana, ChatMessage::Play(mine));
        until([&mut ana, &mut leo], "o meu", |ana, _| {
            ana.talk
                .showing
                .as_ref()
                .is_some_and(|it| it.state().position > Duration::from_millis(300))
        });
        let _ = ana.update(Message::Leave);
        let _ = leo.update(Message::Leave);
        let start = Instant::now();
        while kept.exists() {
            assert!(start.elapsed() < Duration::from_secs(5), "o vídeo ficou no disco");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(film.exists());
    }

    /// Quem pediu para não ver mais a tela de antes entra direto, e pode voltar atrás.
    #[test]
    fn the_screen_before_joining_can_be_skipped() {
        let mut ana = app("Ana");
        let _ = ana.update(Message::PrepareRoom);
        assert!(matches!(ana.stage, Stage::Lobby(_)));
        let _ = ana.update(Message::SkipLobby(true));
        let _ = ana.update(Message::Back);
        let _ = ana.update(Message::PrepareRoom);
        assert!(matches!(ana.stage, Stage::Call(_)));
        let _ = ana.update(Message::Leave);
        let _ = ana.update(Message::SkipLobby(false));
        let _ = ana.update(Message::PrepareRoom);
        assert!(matches!(ana.stage, Stage::Lobby(_)));
    }

    /// Mudar a transmissão no meio dela não para a prévia de quem transmite. Precisa do jogo simulado,
    /// como o teste abaixo.
    #[test]
    #[ignore = "usa a tela, a placa de vídeo e o microfone deste computador"]
    fn my_preview_goes_on_after_every_change() {
        crate::graphics::prefer_direct3d12();
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        let _ = ana.update(Message::PrepareRoom);
        let _ = ana.update(Message::Enter);
        until([&mut ana, &mut leo], "convite", |ana, _| call(ana).snapshot.invite.is_some());
        let invite = call(&ana).snapshot.invite.clone().unwrap().to_string();
        let _ = leo.update(Message::Pasted(Some(invite)));
        let _ = leo.update(Message::PrepareJoin);
        let _ = leo.update(Message::Enter);
        let _ = leo.update(Message::ToggleDeafen);
        until([&mut ana, &mut leo], "conexão", |ana, leo| {
            let met = |app: &App| call(app).snapshot.people.iter().any(|p| p.connected);
            met(ana) && met(leo)
        });
        let found = share::find();
        let game = found.sources.iter().find(|it| it.source.name.contains("simulado"));
        let game = game.expect("abra o jogo simulado antes").source.clone();
        let monitor = found
            .sources
            .iter()
            .find(|it| matches!(it.source.id, nekoyobu_video::SourceId::Monitor(_)));
        let monitor = monitor.map(|it| it.source.id);
        let card = ana.cards.first().map_or(nekoyobu_storage::Encoder::Automatic, |name| {
            nekoyobu_storage::Encoder::Card(name.clone())
        });
        let send = |app: &mut App, message| drop(app.update(Message::Share(message)));
        let seen = |ana: &App| {
            let mine = ana.tiles.iter().find(|tile| tile.owner == crate::ui::stage::Owner::Me);
            mine.and_then(|tile| Some(tile.screen.as_ref()?.latest()?.captured_at))
        };
        let changes: Vec<(&str, Vec<ShareMessage>)> = vec![
            ("começo", vec![ShareMessage::Height(1440), ShareMessage::Rate(60)]),
            ("nada", vec![]),
            ("nada", vec![]),
            ("taxa", vec![ShareMessage::Bitrate(5000)]),
            ("placa", vec![ShareMessage::Encoder(card.clone())]),
            ("nada, na placa", vec![]),
            ("h264", vec![ShareMessage::Format(nekoyobu_storage::VideoFormat::H264)]),
            ("quadros", vec![ShareMessage::Rate(30)]),
            ("tamanho", vec![ShareMessage::Height(1080)]),
            ("processador", vec![ShareMessage::Encoder(nekoyobu_storage::Encoder::Processor)]),
            ("automático", vec![ShareMessage::Encoder(nekoyobu_storage::Encoder::Automatic)]),
        ];
        let sources = [Some(game.id), monitor].into_iter().flatten();
        for source in sources {
            for (name, changes) in &changes {
                let _ = ana.update(Message::Share(ShareMessage::Open));
                send(&mut ana, ShareMessage::Found(found.clone()));
                send(&mut ana, ShareMessage::Pick(source));
                for change in changes {
                    send(&mut ana, change.clone());
                }
                let before = seen(&ana);
                send(&mut ana, ShareMessage::Start);
                until([&mut ana, &mut leo], "a minha tela", |ana, leo| {
                    !ana.tiles.is_empty() && !leo.tiles.is_empty()
                });
                if before.is_none() {
                    // Um clique só: as mudanças seguintes não podem derrubar quem assiste.
                    watch_all(&mut leo);
                }
                if before.is_none() {
                    // Só a própria janela, sem nunca ter visto a tela de ninguém.
                    let size = iced::Size::new(1264.0, 761.0);
                    let view = ana.view();
                    let mut screen =
                        iced_test::Simulator::with_size(iced::Settings::default(), size, view);
                    let _ = screen.snapshot(&ana.theme(window::Id::unique())).unwrap();
                }
                let start = Instant::now();
                let (mut last, mut count, mut gap, mut at) = (before, 0, Duration::ZERO, start);
                let mut first = None;
                until([&mut ana, &mut leo], "tempo", |ana, _| {
                    let now = seen(ana);
                    if now.is_some() && now != last {
                        if first.is_some() {
                            gap = gap.max(at.elapsed());
                        }
                        first.get_or_insert_with(|| start.elapsed());
                        (last, count, at) = (now, count + 1, Instant::now());
                    }
                    start.elapsed() > Duration::from_millis(2600)
                });
                println!(
                    "{source:?} {name}: primeira {first:?}, {count} trocas, maior espera {gap:?}, parada há {:?}, {:?}",
                    at.elapsed(),
                    call(&ana).sharing().and_then(|it| it.stats()).map(|it| (it.codec, it.fps))
                );
                let limit = if *name == "começo" { 2500 } else { 400 };
                assert!(first.is_some_and(|it| it < Duration::from_millis(limit)), "{name}");
                assert!(at.elapsed() < Duration::from_millis(500), "{name}: parou");
                assert!(leo.tiles[0].screen.is_some(), "{name}: deixou de assistir");
            }
        }
    }

    /// Dois programas completos: um compartilha uma janela com som, o outro a vê desenhada.
    ///
    /// Antes, abrir o jogo simulado: `cargo run --release -p ensaios --example
    /// jogo_simulado 90 3840 2160`. Só ele é compartilhado. A foto fica em `target/telas-reais`.
    #[test]
    #[ignore = "usa a tela, a placa de vídeo e o microfone deste computador"]
    fn shared_window_is_seen_by_the_other_program() {
        use iced_test::Simulator;
        use nekoyobu_video::SourceId;

        crate::graphics::prefer_direct3d12();
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        let _ = ana.update(Message::PrepareRoom);
        let _ = ana.update(Message::Enter);
        until([&mut ana, &mut leo], "convite", |ana, _| call(ana).snapshot.invite.is_some());
        let invite = call(&ana).snapshot.invite.clone().unwrap().to_string();
        let _ = leo.update(Message::Pasted(Some(invite)));
        let _ = leo.update(Message::PrepareJoin);
        let _ = leo.update(Message::Enter);
        let _ = leo.update(Message::ToggleDeafen);
        until([&mut ana, &mut leo], "conexão", |ana, leo| {
            let met = |app: &App| call(app).snapshot.people.iter().any(|p| p.connected);
            met(ana) && met(leo)
        });

        let found = share::find();
        let game = found.sources.iter().find(|it| it.source.name.contains("simulado"));
        let game = game.expect("abra o jogo simulado antes").source.clone();
        assert!(matches!(game.id, SourceId::Window(_)) && found.sound);
        let send = |app: &mut App, message| drop(app.update(Message::Share(message)));
        let photo = |app: &App, name: &str| {
            let size = iced::Size::new(1264.0, 761.0);
            let mut screen = Simulator::with_size(iced::Settings::default(), size, app.view());
            let shot = screen.snapshot(&app.theme(window::Id::unique())).unwrap();
            let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/telas-reais");
            let _ = std::fs::create_dir_all(folder);
            let path = std::path::Path::new(folder).join(name);
            let _ = std::fs::remove_file(path.with_file_name(format!("{name}-wgpu.png")));
            assert!(shot.matches_image(path).unwrap());
        };
        for (height, fps) in [(1080, 60), (720, 30), (1440, 90), (1080, 75), (2160, 60)] {
            let _ = ana.update(Message::Share(ShareMessage::Open));
            send(&mut ana, ShareMessage::Found(found.clone()));
            send(&mut ana, ShareMessage::Pick(game.id));
            send(&mut ana, ShareMessage::Height(height));
            send(&mut ana, ShareMessage::Rate(fps));
            send(&mut ana, ShareMessage::Start);
            assert!(ana.page.is_none());
            until([&mut ana, &mut leo], "tela anunciada", |_, leo| {
                leo.tiles.first().is_some_and(|tile| tile.stream.fps == fps)
            });
            watch_all(&mut leo);
            let _ = leo.update(Message::Stage(StageMessage::Focus(Some(leo.tiles[0].owner))));
            // Desenhar uma vez diz em qual placa está a janela.
            photo(&leo, "espera");
            let start = Instant::now();
            until([&mut ana, &mut leo], "imagens", |_, _| start.elapsed() > TICK * 80);
            let tile = &leo.tiles[0];
            let stats = tile.screen.as_ref().unwrap().stats();
            let sent = call(&ana).sharing().unwrap().stats().unwrap();
            println!("pedido {height}p{fps}: enviado {sent:?}, visto {stats:?}");
            assert!(tile.stream.has_sound, "{:?}", ana.news);
            assert_eq!(stats.size, tile.stream.size);
            assert!(stats.fps > 0.8 * fps as f32, "{stats:?}");
            assert!(stats.delay < Duration::from_millis(150), "{stats:?}");
            photo(&leo, &format!("visto-{height}p{fps}"));
            // Quem transmite vê o que está mandando, ao vivo.
            let mine = ana.tiles[0].screen.as_ref().expect("sem prévia").stats();
            println!("  a prévia de quem envia: {mine:?}");
            assert_eq!(
                (ana.wants_awake(), leo.wants_awake()),
                (Some(Awake::Screen), Some(Awake::Screen))
            );
            assert!(mine.fps > 20.0 && mine.size.1 <= 720, "{mine:?}");
        }
        photo(&ana, "enviando");

        // Minimizada, quem assiste não decodifica nada. Na volta, a imagem continua dali.
        let latest = |leo: &App| {
            leo.tiles[0].screen.as_ref().and_then(|screen| Some(screen.latest()?.captured_at))
        };
        let _ = leo.update(Message::Away(true));
        let since = Instant::now();
        until([&mut ana, &mut leo], "parar", |_, _| since.elapsed() > TICK * 10);
        let (stopped, since) = (latest(&leo), Instant::now());
        until([&mut ana, &mut leo], "parada", |_, _| since.elapsed() > TICK * 30);
        assert_eq!(latest(&leo), stopped, "decodificou sem ninguém ver");
        let _ = leo.update(Message::Away(false));
        let since = Instant::now();
        until([&mut ana, &mut leo], "de volta à vista", |_, leo| latest(leo) != stopped);
        println!("de volta à vista em {:?}", since.elapsed());

        // Uma taxa baixa escolhida pela pessoa não reduz a resolução.
        send(&mut ana, ShareMessage::Bitrate(3000));
        let since = Instant::now();
        until([&mut ana, &mut leo], "taxa fixa", |ana, _| {
            assert!(!ana.tiles[0].reduced, "reduziu sem precisar");
            since.elapsed() > Duration::from_secs(6)
        });
        send(&mut ana, ShareMessage::Bitrate(20_000));

        // Com pouco envio, a imagem diminui em vez de borrar. Com folga, volta.
        let seen = |leo: &App| leo.tiles[0].screen.as_ref().unwrap().stats().size.1;
        let full = seen(&leo);
        let _ = ana.update(Message::Share(ShareMessage::Upload(5)));
        until([&mut ana, &mut leo], "menor", |_, leo| seen(leo) < full);
        println!("com 5 Mbps, de {full} para {} linhas", seen(&leo));
        assert!(ana.tiles[0].reduced && seen(&leo) >= 480);
        photo(&ana, "reduzida");
        let _ = ana.update(Message::Share(ShareMessage::Upload(200)));
        while seen(&leo) < full {
            let before = seen(&leo);
            until([&mut ana, &mut leo], "maior", |_, leo| seen(leo) > before);
        }
        assert!(!ana.tiles[0].reduced);

        // Sem ninguém assistindo, espera um pouco quem volta logo e só então para de codificar.
        let owner = call(&leo).snapshot.people[0].id;
        let _ = leo.update(Message::Stage(StageMessage::Watch(Feed::Screen, owner, false)));
        let left = Instant::now();
        let is_paused = |ana: &App| call(ana).sharing().is_some_and(|it| it.stats().is_none());
        until([&mut ana, &mut leo], "espera", |ana, _| {
            assert!(!is_paused(ana), "parou cedo: {:?}", left.elapsed());
            left.elapsed() > Duration::from_secs(10)
        });
        until([&mut ana, &mut leo], "pausa", |ana, _| is_paused(ana));
        let _ = leo.update(Message::Stage(StageMessage::Watch(Feed::Screen, owner, true)));
        until([&mut ana, &mut leo], "volta", |_, leo| {
            let screen = leo.tiles.first().and_then(|tile| tile.screen.as_ref());
            screen.is_some_and(|screen| screen.latest().is_some())
        });
        send(&mut ana, ShareMessage::Stop);
        until([&mut ana, &mut leo], "fim", |ana, leo| ana.tiles.is_empty() && leo.tiles.is_empty());
        // Só com a voz, a tela pode apagar, e o computador não dorme.
        assert_eq!(
            (ana.wants_awake(), leo.wants_awake()),
            (Some(Awake::Computer), Some(Awake::Computer))
        );
        let _ = leo.update(Message::Leave);
        assert!(leo.awake.is_none() && leo.wants_awake().is_none());
    }

    /// Compartilha para uma sala cheia. Antes, abrir o jogo simulado, em 1440p, e compilar as
    /// pessoas de mentira: `cargo build --release -p ensaios`. Quantas, em
    /// `NEKO_PEOPLE`. O envio, em Mbps, em `NEKO_UPLOAD`.
    #[test]
    #[ignore = "usa a tela, a placa de vídeo, o microfone e a internet deste computador"]
    fn a_full_room_watches_my_screen() {
        let number = |name, usual| {
            std::env::var(name).ok().and_then(|text| text.parse::<u32>().ok()).unwrap_or(usual)
        };
        let (people, upload) = (number("NEKO_PEOPLE", 9), number("NEKO_UPLOAD", 40));
        crate::graphics::prefer_direct3d12();
        let mut ana = app("Ana");
        ana.settings.video.upload = upload;
        ana.settings.video.height = 1440;
        let _ = ana.update(Message::PrepareRoom);
        let _ = ana.update(Message::Enter);
        let run = |app: &mut App, time: Duration, done: &dyn Fn(&App) -> bool| {
            let start = Instant::now();
            while start.elapsed() < time && !done(app) {
                std::thread::sleep(TICK);
                let _ = app.update(Message::Tick);
            }
            assert!(done(app), "não aconteceu em {time:?}");
        };
        let limit = Duration::from_secs(20);
        run(&mut ana, limit, &|ana| call(ana).snapshot.key.is_some());
        let _ = ana.update(Message::ToggleDeafen);
        let invite = call(&ana).snapshot.invite.clone().unwrap().to_string();
        let load = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/release/carga.exe");
        let mut robots = std::process::Command::new(load)
            .args(["entrar", &people.to_string(), "36", &invite])
            .spawn()
            .unwrap();
        run(&mut ana, limit, &|ana| {
            let there = &call(ana).snapshot.people;
            there.len() == people as usize && there.iter().all(|person| person.connected)
        });
        let _ = ana.update(Message::ToggleDeafen);
        let found = share::find();
        let game = found.sources.iter().find(|it| it.source.name.contains("simulado"));
        let game = game.expect("abra o jogo simulado antes").source.clone();
        for message in [
            ShareMessage::Open,
            ShareMessage::Found(found.clone()),
            ShareMessage::Pick(game.id),
            ShareMessage::Start,
        ] {
            let _ = ana.update(Message::Share(message));
        }
        for _ in 0..5 {
            let start = Instant::now();
            run(&mut ana, limit, &|_| start.elapsed() > Duration::from_secs(4));
            let sharing = call(&ana).sharing().unwrap();
            let (stream, limit) = (sharing.actual().unwrap().0, call(&ana).snapshot.video_limit);
            println!("saindo {stream:?}, {:?}, conexão {limit:?}", sharing.stats());
        }
        // Continua na sala até as contas saírem.
        while robots.try_wait().unwrap().is_none() {
            std::thread::sleep(TICK);
            let _ = ana.update(Message::Tick);
        }
    }

    /// Um liga a câmera, o outro vê no cartão, destaca, oculta e mostra de novo. Os vídeos vêm de
    /// `tools/camera-test.ps1 -App`. As fotos ficam em `target/telas-reais`.
    #[test]
    #[ignore = "usa a placa de vídeo, o microfone e os vídeos de tools/camera-test.ps1"]
    fn camera_is_seen_by_the_other_program() {
        use iced_test::Simulator;
        use nekoyobu_video::CameraInfo;

        crate::graphics::prefer_direct3d12();
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        let _ = ana.update(Message::PrepareRoom);
        let _ = ana.update(Message::Enter);
        until([&mut ana, &mut leo], "convite", |ana, _| call(ana).snapshot.invite.is_some());
        let invite = call(&ana).snapshot.invite.clone().unwrap().to_string();
        let _ = leo.update(Message::Pasted(Some(invite)));
        let _ = leo.update(Message::PrepareJoin);
        let _ = leo.update(Message::Enter);
        let _ = leo.update(Message::ToggleDeafen);
        until([&mut ana, &mut leo], "conexão", |ana, leo| {
            let met = |app: &App| call(app).snapshot.people.iter().any(|p| p.connected);
            met(ana) && met(leo)
        });
        let send = |app: &mut App, message| drop(app.update(Message::Camera(message)));
        let photo = |app: &App, name: &str| {
            let size = iced::Size::new(1264.0, 761.0);
            let fonts = crate::ui::fonts::FILES.iter().map(|file| (*file).into()).collect();
            let default_font = crate::ui::fonts::REGULAR;
            let settings = iced::Settings { fonts, default_font, ..iced::Settings::default() };
            let mut screen = Simulator::with_size(settings, size, app.view());
            let shot = screen.snapshot(&app.theme(window::Id::unique())).unwrap();
            let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/telas-reais");
            let _ = std::fs::create_dir_all(folder);
            let path = std::path::Path::new(folder).join(name);
            let _ = std::fs::remove_file(path.with_file_name(format!("{name}-wgpu.png")));
            assert!(shot.matches_image(path).unwrap());
        };

        // A prévia é só da Ana. Os outros não ficam sabendo dela.
        send(&mut ana, CameraMessage::Toggle);
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/camera/mjpeg.avi");
        let info = CameraInfo { id: format!("file:{file}"), name: "Webcam de teste".into() };
        send(&mut ana, CameraMessage::Found(vec![info]));
        // Desenhar uma vez diz em qual placa está a janela.
        photo(&ana, "camera-previa");
        let seen = |screen: &nekoyobu_video::Screen| screen.latest().is_some();
        until([&mut ana, &mut leo], "prévia", |ana, _| seen(&call(ana).camera().unwrap().screen));
        let start = Instant::now();
        until([&mut ana, &mut leo], "tempo", |_, _| start.elapsed() > TICK * 10);
        assert!(call(&leo).snapshot.people[0].stream.camera.is_none() && ana.faces.is_empty());
        photo(&ana, "camera-previa");

        send(&mut ana, CameraMessage::Start);
        assert!(ana.camera_page.is_none());
        until([&mut ana, &mut leo], "rosto", |ana, leo| {
            ana.faces.len() == 1 && leo.faces.first().is_some_and(|face| seen(&face.screen))
        });
        photo(&leo, "camera-vista");
        let start = Instant::now();
        until([&mut ana, &mut leo], "imagens", |_, _| start.elapsed() > TICK * 50);
        let stats = leo.faces[0].screen.stats();
        println!("câmera vista: {stats:?}");
        assert!(stats.size == (1280, 720) && stats.fps > 24.0, "{stats:?}");
        assert!(stats.delay < Duration::from_millis(150), "{stats:?}");
        photo(&leo, "camera-vista");
        photo(&ana, "camera-minha");

        let id = call(&leo).snapshot.people[0].id;
        let focus = |app: &mut App, focus| {
            let _ = app.update(Message::Stage(StageMessage::Focus(focus)));
        };
        focus(&mut leo, Some(Owner::Camera(Some(id))));
        // A câmera da Ana e o Leo, que não ligou a dele.
        assert_eq!(leo.tiles.len(), 2);
        photo(&leo, "camera-destaque");
        // A própria pessoa também se vê ampliada.
        focus(&mut ana, Some(Owner::Camera(None)));
        assert_eq!(ana.focus, Some(Owner::Camera(None)));
        photo(&ana, "camera-minha-destaque");
        focus(&mut ana, None);
        // Ocultar volta ao mosaico e para o envio. Mostrar traz de volta.
        let _ = leo.update(Message::Stage(StageMessage::Watch(Feed::Camera, id, false)));
        assert!(leo.tiles.is_empty() && leo.faces.is_empty());
        until([&mut ana, &mut leo], "oculta", |ana, _| {
            !call(ana).snapshot.people[0].watches_me.camera
        });
        let _ = leo.update(Message::Stage(StageMessage::Watch(Feed::Camera, id, true)));
        until([&mut ana, &mut leo], "de volta", |_, leo| {
            leo.faces.first().is_some_and(|face| seen(&face.screen))
        });
        send(&mut ana, CameraMessage::Toggle);
        assert!(call(&ana).camera().is_none());
        until([&mut ana, &mut leo], "desligada", |ana, leo| {
            ana.faces.is_empty() && leo.faces.is_empty()
        });
    }

    /// Dois programas completos, com microfone e rede de verdade. Quem escuta fica mudo e
    /// sem volume, para não dar microfonia.
    #[test]
    #[ignore = "usa o microfone deste computador"]
    fn two_programs_talk() {
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        let _ = ana.update(Message::PrepareRoom);
        let _ = ana.update(Message::Enter);
        until([&mut ana, &mut leo], "convite", |ana, _| call(ana).snapshot.invite.is_some());
        let invite = call(&ana).snapshot.invite.clone().unwrap().to_string();
        let _ = leo.update(Message::Pasted(Some(invite)));
        let _ = leo.update(Message::PrepareJoin);
        let _ = leo.update(Message::Enter);
        // Com o áudio total desligado, nem chegaria som. Mudo e com o volume em zero, chega.
        let _ = leo.update(Message::ToggleMic);
        let _ = leo.update(Message::OutputVolume(0));
        until([&mut ana, &mut leo], "conexão", |ana, leo| {
            let met = |app: &App| call(app).snapshot.people.iter().any(|p| p.connected);
            met(ana) && met(leo) && call(ana).snapshot.people[0].mic_muted
        });
        let start = Instant::now();
        until([&mut ana, &mut leo], "voz", |_, _| start.elapsed() > Duration::from_secs(5));
        let heard = &call(&leo).snapshot.people[0];
        let stats = call(&leo).engine().stats();
        println!("recebidos {} perdidos {} {stats:?}", heard.voice_received, heard.voice_lost);
        assert!(heard.voice_received > 400 && heard.voice_lost < 5);
        assert!(stats.latency < Duration::from_millis(120), "{stats:?}");
        assert_eq!(call(&ana).snapshot.people[0].voice_received, 0, "mudo não pode enviar");

        // Apertar para falar: a voz só sai com a tecla, e mais um instante depois de soltar.
        let _ = ana.update(Message::PushToTalk(true));
        let heard = |leo: &App| call(leo).snapshot.people[0].voice_received;
        let wait = |ana: &mut App, leo: &mut App, time: u64| {
            let start = Instant::now();
            until([ana, leo], "tempo", |_, _| start.elapsed() > Duration::from_millis(time));
        };
        wait(&mut ana, &mut leo, 600);
        let before = heard(&leo);
        wait(&mut ana, &mut leo, 1000);
        assert!(heard(&leo) - before < 5, "falou sem a tecla");
        assert!(!call(&leo).snapshot.people[0].mic_muted, "esperar a tecla não é estar mudo");
        let _ = ana.update(Message::Shortcut(Action::Talk, true));
        wait(&mut ana, &mut leo, 1000);
        let _ = ana.update(Message::Shortcut(Action::Talk, false));
        wait(&mut ana, &mut leo, 1000);
        let spoken = heard(&leo) - before;
        assert!((100..150).contains(&spoken), "{spoken} pacotes em 1,2 s");
        let _ = ana.update(Message::PushToTalk(false));

        // Leo escreve em particular. Ana vê o aviso, abre o chat e responde a todos.
        let write = |app: &mut App, text: &str| {
            let _ = app.update(Message::Chat(ChatMessage::Draft(text.into())));
            let _ = app.update(Message::Chat(ChatMessage::Send));
        };
        let id = call(&leo).snapshot.people[0].id;
        let to = Recipient { id: Some(id), name: "Ana".into() };
        let _ = leo.update(Message::Chat(ChatMessage::To(to)));
        write(&mut leo, " oi, Ana ");
        assert!(leo.talk.chat.draft.is_empty());
        until([&mut ana, &mut leo], "mensagem", |ana, _| ana.talk.chat.unread == 1);
        assert!(ana.talk.chat.lines[0].private && ana.talk.chat.lines[0].text == "oi, Ana");
        assert!(ana.talk.chat.preview().unwrap().0.contains("Leo"));
        let _ = ana.update(Message::ToggleSide(Side::Chat));
        assert!(ana.talk.chat.unread == 0 && ana.talk.chat.preview().is_none());
        write(&mut ana, "oi, turma");
        until([&mut ana, &mut leo], "resposta", |ana, leo| {
            leo.talk.chat.lines.len() == 2 && call(ana).snapshot.undelivered.is_empty()
        });
        assert!(!leo.talk.chat.lines[1].private && leo.talk.chat.lines[1].name == "Ana");

        // Um arquivo solto na janela vai como anexo, e Leo escolhe onde guardar.
        let home = std::env::temp_dir().join(format!("turma-app-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let source = home.join("notas.txt");
        std::fs::write(&source, "conteúdo ".repeat(100_000)).unwrap();
        let attached = [source.clone(), home.clone()].into_iter().filter_map(attachment);
        let attached: Vec<_> = attached.collect();
        assert_eq!(attached.len(), 1, "a pasta não pode ir");
        let _ = ana.update(Message::Chat(ChatMessage::Attached(attached)));
        write(&mut ana, "");
        assert!(ana.talk.chat.files.is_empty());
        let offered = |app: &App| app.talk.chat.lines.last()?.files.last().map(|file| file.id);
        until([&mut ana, &mut leo], "oferta", |_, leo| offered(leo).is_some());
        assert_eq!(leo.talk.chat.preview().unwrap().1, "enviou notas.txt");
        let (id, copy) = (offered(&leo).unwrap(), home.join("copia.txt"));
        let _ = leo.update(Message::Chat(ChatMessage::SaveTo(id, Some(copy.clone()))));
        let is_kept = |app: &App| {
            let all = &call(app).snapshot.transfers;
            all.iter().all(|it| it.state == nekoyobu_network::TransferState::Kept)
        };
        until([&mut ana, &mut leo], "arquivo", |ana, leo| is_kept(ana) && is_kept(leo));
        assert_eq!(std::fs::read(&source).unwrap(), std::fs::read(&copy).unwrap());
        assert_eq!(leo.settings.interface.download_folder.as_deref(), Some(&*home));

        // Entre conhecidos, uma imagem chega sem ninguém aceitar, e some do disco ao sair.
        for app in [&mut ana, &mut leo] {
            app.newcomers.clear();
        }
        let text = id;
        let photo = home.join("foto.png");
        image::RgbImage::from_pixel(640, 360, image::Rgb([220, 30, 90])).save(&photo).unwrap();
        let _ = ana.update(Message::Chat(ChatMessage::Attached(vec![attachment(photo).unwrap()])));
        write(&mut ana, "");
        let id = std::cell::Cell::new(None);
        until([&mut ana, &mut leo], "imagem", |_, leo| {
            id.set(offered(leo).filter(|new| *new != text));
            let all = &call(leo).snapshot.transfers;
            all.iter().any(|it| Some(it.id) == id.get() && it.path.is_some() && it.done > 0)
        });
        let kept = call(&leo).snapshot.transfers.iter().find(|it| Some(it.id) == id.get());
        let kept = kept.unwrap().path.clone().unwrap();
        assert!(kept.starts_with(std::env::temp_dir()), "{kept:?}");
        until([&mut ana, &mut leo], "inteira", |ana, leo| is_kept(ana) && is_kept(leo));
        assert!(matches!(load(&kept), Some(Picture::Ready(_, (640, 360)))));

        // Texto e dez imagens são uma mensagem só, dos dois lados, com um aviso só.
        leo.focused = false;
        let _ = leo.call_attention();
        let many: Vec<_> = (0..12_u8)
            .map(|index| {
                let path = home.join(format!("{index}.png"));
                let color = image::Rgb([index * 20, 90, 120]);
                image::RgbImage::from_pixel(320, 200, color).save(&path).unwrap();
                attachment(path).unwrap()
            })
            .collect();
        let _ = ana.update(Message::Chat(ChatMessage::Attached(many)));
        assert_eq!((ana.talk.chat.files.len(), ana.news.is_some()), (MOST_FILES, true));
        let sketch = load(&ana.talk.chat.files[3].path);
        let path = ana.talk.chat.files[3].path.clone();
        let _ = ana.update(Message::Chat(ChatMessage::Sketched(path, sketch)));
        assert!(ana.talk.chat.files[3].picture.as_ref().unwrap().now().is_some());
        let (before, unread) = (leo.talk.chat.lines.len(), leo.talk.chat.unread);
        write(&mut ana, "os prints");
        assert!(ana.talk.chat.files.is_empty());
        let mut called = false;
        let whole = |app: &App| {
            let line = app.talk.chat.lines.last().unwrap();
            line.text == "os prints" && line.files.len() == MOST_FILES
        };
        let limit = Instant::now() + Duration::from_secs(14);
        while !(whole(&leo) && is_kept(&leo) && is_kept(&ana)) {
            assert!(Instant::now() < limit, "{:?}", leo.talk.chat.lines.last());
            std::thread::sleep(TICK);
            for app in [&mut ana, &mut leo] {
                app.follow_call();
            }
            called |= leo.is_calling;
            let _ = leo.call_attention();
        }
        assert!(called && whole(&ana));
        assert_eq!((leo.talk.chat.lines.len(), leo.talk.chat.unread), (before + 1, unread + 1));
        std::fs::remove_dir_all(home).unwrap();

        // Encerrar para todos pede confirmação.
        let _ = ana.update(Message::Ask(Question::EndRoom));
        assert!(matches!(ana.stage, Stage::Call(_)));
        let _ = ana.update(Message::Confirm);
        until([&mut ana, &mut leo], "aviso", |_, leo| leo.notice.is_some());
        assert_eq!(leo.notice.as_deref(), Some(leo.t().end.closed));
        assert!(matches!(leo.stage, Stage::Home));
        assert!(ana.talk.chat.lines.is_empty() && leo.talk.chat.lines.is_empty());
        assert!(!kept.exists());
    }
}
