//! Telas desenhadas sem janela: cliques, textos cabendo e fotos para conferir.

use std::collections::HashSet;
use std::sync::{Arc, LazyLock};

use iced::widget::image::Handle;
use iced::{Element, Settings, Size};
use iced_test::Simulator;
use nekoyobu_hub::{Grade, Sign};
use nekoyobu_i18n::{Language, Texts};
use nekoyobu_network::{
    Each, Feed, FileId, Invite, Keeping, Look, Mood, Nat, Path, PeerId, Person, Phase, Playing,
    PublicKey, Reach, Snapshot, Stream, Transfer, TransferState, code,
};
use nekoyobu_session::MuteState;
use nekoyobu_storage::{
    Audio, Bond, Folder, Friend, SavedRoom, SavedServer, SharedSound, Shortcuts, Sounds,
    ThemeChoice, Video,
};
use nekoyobu_video::{CameraInfo, Region, Source, SourceId};
use nekoyobu_window::Firewall;

use super::call::{CallView, Side};
use super::camera::{CameraMessage, CameraPage};
use super::float::Float;
use super::frame::FrameMessage;
use super::friends::{FriendsMessage, FriendsView};
use super::home::Home;
use super::hubs::HubView;
use super::lobby::Lobby;
use super::menu::{Item, Menu, Target};
use super::preferences::{NatTest, Preferences, ServersTest, Tab};
use super::profile::{Place, Profile};
use super::safety::{self, Safety};
use super::share::{Choosable, Found, Kinds, Page, Share, ShareMessage, SoundChoice};
use super::shell::Mini;
use super::stage::{Heard, Owner, StageMessage, Tile};
use super::theme::{Kind, Tone};
use super::toast::{self, Toast};
use super::{fonts, theme};
use crate::app::alerts::Topic;
use crate::app::{
    CallPlace, Carry, CarryMessage, DeviceChoice, HubDialog, HubLive, HubMessage, HubPage, Hubs,
    Message, MoreMessage, ProfileMessage, Question,
};
use crate::chat::{Attachment, Author, Chat, ChatMessage, FileCard, Line, Recipient};
use crate::friends::{Circle, Doubt, Live, Trouble};
use crate::pictures::Picture;
use crate::ping::Pings;
use crate::portraits::Portraits;
use crate::shortcuts::Action;
use crate::update::Status;

mod keyboard;

/// A menor janela.
const SMALLEST: Size = Size::new(840.0, 440.0);
const USUAL: Size = Size::new(1280.0, 800.0);
/// Maximizada em um monitor de 1440p, com a escala em 125%.
const WIDE: Size = Size::new(2048.0, 1104.0);

fn simulate(element: Element<'_, Message>, size: Size) -> Simulator<'_, Message> {
    let settings = Settings {
        fonts: fonts::FILES.iter().map(|file| (*file).into()).collect(),
        default_font: fonts::REGULAR,
        ..Settings::default()
    };
    Simulator::with_size(settings, size, element)
}

/// O que dá para clicar nesta tela com este texto.
fn click(element: Element<'_, Message>, size: Size, label: &str) -> Vec<Message> {
    let mut screen = simulate(element, size);
    screen.click(label).unwrap_or_else(|error| panic!("“{label}” em {size:?}: {error}"));
    screen.into_messages().collect()
}

fn home(t: &'static Texts) -> Home<'static> {
    Home {
        t,
        dark: true,
        nickname: "Gabriel",
        portraits: portraits(),
        invite: "NEKO-K7QWMRT4XH2PZN8CASWAVABKXLRHTKY",
        bad_invite: false,
        pasted: None,
        rooms: &[],
        now: 1_800_000_000,
        forgetting: None,
        renaming: None,
        me: Some(PublicKey([1; 32])),
        open: nobody(),
        here: None,
        game: None,
        mood: Mood::Online,
        phrase: "",
        mute: MuteState::default(),
        group_volume: 60,
        music_volume: 50,
        friends: friends(t, Box::leak(Box::default())),
        only_friends: false,
        blurs: false,
        servers: &[],
        hubs: no_hubs(),
        mini: None,
        known: &[],
        friends_leave: false,
        online: Some(12),
    }
}

/// Um jogo aberto há uma hora e vinte.
fn playing() -> &'static Playing {
    static ONE: LazyLock<Playing> = LazyLock::new(|| Playing {
        name: "Counter-Strike 2".into(),
        since: std::time::Instant::now()
            .checked_sub(std::time::Duration::from_secs(4980))
            .unwrap_or_else(std::time::Instant::now),
        icon: None,
    });
    &ONE
}

/// O ícone de um jogo, com as pontas transparentes.
fn game_icon() -> Handle {
    let side = nekoyobu_network::GAME_ICON;
    let dot = |at: u32| {
        let (x, y) = (f64::from(at % side) - 19.5, f64::from(at / side) - 19.5);
        let alpha = if x.hypot(y) < 19.0 { 255 } else { 0 };
        let is_eye = x.hypot(y) < 7.0;
        if is_eye { [255, 240, 120, alpha] } else { [40, 110, 235, alpha] }
    };
    Handle::from_rgba(side, side, (0..side * side).flat_map(dot).collect::<Vec<_>>())
}

/// A tela inicial, com a pergunta sobre uma sala por cima.
fn asked(home: Home<'_>) -> Element<'_, Message> {
    iced::widget::stack![home.view()].push(home.question(None)).into()
}

/// A lista ao lado. Quem estiver em `circle` está online.
fn friends<'a>(t: &'static Texts, circle: &'a Circle) -> FriendsView<'a> {
    static ALL: LazyLock<Vec<Friend>> = LazyLock::new(|| {
        let friend = |index: u8, name: &str, bond| Friend {
            code: code(PublicKey([index; 32])),
            key: PublicKey([index; 32]).to_string(),
            name: name.into(),
            bond,
            ..Friend::default()
        };
        vec![
            friend(1, "Leo", Bond::Friends),
            friend(2, "Bia Fernandes", Bond::Friends),
            friend(3, "Garçom Anônimo", Bond::Friends),
            friend(4, "Um nome comprido demais", Bond::Friends),
            friend(5, "Duda", Bond::Wants),
            friend(6, "", Bond::Asked),
            friend(7, "Recusado", Bond::Refused),
        ]
    });
    let code = Some("9BE7-N63F-9MHS");
    FriendsView {
        t,
        is_on: true,
        code,
        portraits: portraits(),
        friends: &ALL,
        folders: &[],
        circle,
        can_invite: false,
        elsewhere: false,
    }
}

fn no_hubs() -> &'static Hubs {
    Box::leak(Box::default())
}

/// A mesma conversa, em um servidor novo e com tudo o que cabe nela.
fn lively_hub() -> (Vec<SavedServer>, Hubs) {
    use nekoyobu_hub::{Named, Poll, Reply, Report, Sound, Tally};
    let (servers, mut hubs) = hub(nekoyobu_hub::Role::Owner);
    let [me, leo, bia] = [1, 2, 3].map(|it| PublicKey([it; 32]));
    let live = &mut hubs.lives[0];
    live.state.running = env!("CARGO_PKG_VERSION").into();
    let pages = live.state.pages.get_mut(&1).unwrap();
    pages.all[0].pinned = true;
    let first = pages.all[0].clone();
    pages.all[1].post.reply = Some(Reply { to: 1, of: String::new(), signature: String::new() });
    pages.all[1].quoted = Some(Box::new(first.clone()));
    let mut gone = pages.all[2].clone();
    gone.post.reply = Some(Reply { to: 99, of: String::new(), signature: String::new() });
    pages.all[2] = gone;
    let options = ["Dust 2", "Mirage", "Nuke"].map(str::to_owned);
    let poll = Poll::draft("Que mapa no sábado?", &options, false).unwrap();
    let mut asked = first.clone();
    (asked.id, asked.pinned, asked.post.files) = (4, false, Vec::new());
    asked.post.text = poll.text();
    asked.post.poll = Some(poll);
    let votes = vec![(me, vec![1]), (leo, vec![1]), (bia, vec![0])];
    asked.tally = Some(Tally { votes, closed: false });
    let reaction = |emoji: &str, who: &[PublicKey]| nekoyobu_hub::Reaction {
        emoji: emoji.into(),
        who: who.to_vec(),
    };
    pages.all[1].reactions = vec![reaction("👍", &[me, leo, bia]), reaction("🔥", &[leo])];
    pages.all.push(asked);
    live.state.pins.insert(1, vec![first]);
    let sound = |id, name: &str| Sound { id, name: name.into(), sha256: String::new() };
    let names = ["Buzina", "Aplausos", "Vitória", "Grilo", "Ó o cara aí"];
    live.state.sounds = (1..).zip(names).map(|(id, name)| sound(id, name)).collect();
    let named = |key, name: &str| Named { key, name: name.into() };
    live.state.reports = vec![Report {
        id: 1,
        at: 1_790_000_000_000,
        by: named(bia, "Bia Fernandes"),
        about: named(leo, "Leo"),
        place: "geral".into(),
        message: 1,
        text: "Uma mensagem que incomodou alguém.".into(),
        files: 1,
        reason: "Está me ofendendo desde ontem.".into(),
    }];
    live.state.version += 1;
    live.arrange(Some(me));
    live.reply_for_photo(1);
    (servers, hubs)
}

/// Um canal de atendimento com a conversa de duas pessoas, e um de avisos.
fn desk_hub() -> (Vec<SavedServer>, Hubs) {
    use nekoyobu_hub::{Mode, Reaction};
    let (servers, mut hubs) = lively_hub();
    let live = &mut hubs.lives[0];
    let [me, leo, bia] = [1, 2, 3].map(|key| PublicKey([key; 32]));
    live.state.role = nekoyobu_hub::Role::Owner;
    live.state.channels[0].name = "abrir-ticket".into();
    live.state.channels[0].mode = Some(Mode::Tickets);
    live.state.channels[1].name = "novidades".into();
    live.state.channels[1].mode = Some(Mode::Notices);
    let pages = live.state.pages.get_mut(&1).unwrap();
    pages.all.truncate(3);
    for (said, whose) in pages.all.iter_mut().zip([leo, leo, bia]) {
        said.whose = Some(whose);
        said.pinned = false;
    }
    pages.all[0].reactions = vec![
        Reaction { emoji: "👍".into(), who: vec![me, leo] },
        Reaction { emoji: "❤️‍🔥".into(), who: vec![leo] },
    ];
    live.to = Some((1, leo));
    live.replying = None;
    live.state.version += 1;
    live.arrange(Some(me));
    hubs.page = Some(HubPage::Talk(0));
    (servers, hubs)
}

/// Alguns stickers feitos do mesmo desenho.
fn stickers() -> Vec<crate::stickers::Sticker> {
    use crate::stickers::{Form, Look, Sticker, make};
    let draft = draft();
    let cut = crate::portraits::Cut::new(crate::portraits::Shape::Sticker);
    let looks = [(Form::Whole, false), (Form::Rounded, true), (Form::Circle, true)];
    let all = looks.map(|(form, outline)| {
        let made = make(&draft, cut, Look { form, outline }, 160);
        let handle = Handle::from_rgba(160, 160, made.into_raw());
        Sticker { path: "sticker-1.png".into(), picture: Picture::Ready(handle, (160, 160)) }
    });
    all.iter().cycle().take(6).cloned().collect()
}

/// Quem cuida vem primeiro, depois cada cargo que pediu o seu lugar, e no fim quem está fora.
#[test]
fn members_are_grouped_by_grade() {
    use nekoyobu_hub::{Grade, Role};
    let (servers, mut hubs) = hub(Role::Owner);
    let state = &mut hubs.lives[0].state;
    let named = |key: u8, name: &str, grades: &[i64], online| {
        let mut member = state.members[2].clone();
        (member.key, member.name) = (PublicKey([key; 32]), name.into());
        (member.grades, member.online) = (grades.to_vec(), online);
        member
    };
    let new = [
        named(10, "Robô", &[1, 2], true),
        named(11, "Duda", &[2], true),
        named(12, "Caio", &[2], false),
        named(13, "Zeca", &[], true),
    ];
    state.members.extend(new);
    let grade = |id, name: &str, apart| Grade {
        id,
        name: name.into(),
        color: 0,
        powers: Vec::new(),
        apart: Some(apart),
    };
    state.grades = vec![grade(1, "BOTs", true), grade(2, "Moderadores", true)];
    let t = Language::PortugueseBrazil.texts();
    let names = |hubs: &Hubs| {
        let state = &hubs.lives[0].state;
        let groups = super::hubs::grouped(t, &state.members, &state.grades);
        let names = |all: Vec<(usize, &nekoyobu_hub::Member)>| {
            all.into_iter().map(|(_, it)| it.name.clone()).collect::<Vec<_>>().join(" ")
        };
        groups.into_iter().map(|(name, all)| format!("{name}: {}", names(all))).collect::<Vec<_>>()
    };
    assert_eq!(
        names(&hubs),
        [
            "Administração: Gabriel Leo",
            "BOTs: Robô",
            "Moderadores: Duda",
            "Online: Zeca",
            "Offline: Bia Fernandes Caio"
        ]
    );
    hubs.lives[0].state.grades[1].apart = Some(false);
    assert_eq!(names(&hubs)[2], "Online: Duda Zeca");
    // O cargo não muda a ordem, nem os acentos.
    let state = &mut hubs.lives[0].state;
    state.members[0].name = "Élio".into();
    assert_eq!(names(&hubs)[0], "Administração: Élio Leo");
    hubs.lives[0].state.members[0].name = "Ótimo".into();
    assert_eq!(names(&hubs)[0], "Administração: Leo Ótimo");
    hubs.page = Some(HubPage::Talk(0));
    let page = hub_view(t, &servers, &hubs).view(HubPage::Talk(0));
    assert!(simulate(page, USUAL).find("BOTs — 1").is_ok());
}

/// Quem atende vê só a conversa com quem escolheu, e quem não cuida não escreve nos avisos.
#[test]
fn a_desk_shows_one_talk_at_a_time() {
    use crate::app::extra::ExtraMessage;
    let (servers, mut hubs) = desk_hub();
    let leo = PublicKey([2; 32]);
    for language in Language::ALL {
        let t = language.texts();
        let staff = hub_view(t, &servers, &hubs);
        let page = |view: HubView<'_>, words: &str| {
            simulate(view.view(HubPage::Talk(0)), USUAL).find(words).is_ok()
        };
        assert!(page(staff, &(t.hub.only_them)("Leo")));
        assert!(!page(staff, &(t.hub.only_them)("Bia Fernandes")), "a outra conversa espera");
        let sent = click(staff.view(HubPage::Talk(0)), USUAL, t.hub.ticket_all);
        let is_all =
            |it: &Message| matches!(it, Message::Hub(HubMessage::Extra(ExtraMessage::To(None))));
        assert!(sent.iter().any(is_all), "{sent:?}");
        let sent = click(staff.view(HubPage::Talk(0)), USUAL, "2");
        let is_mine =
            |it: &Message| matches!(it, Message::Hub(HubMessage::React(1, emoji)) if emoji == "👍");
        assert!(sent.iter().any(is_mine), "{sent:?}");
    }
    let t = Language::PortugueseBrazil.texts();
    hubs.lives[0].state.role = nekoyobu_hub::Role::Member;
    let member = |hubs: &Hubs, words: &str| {
        let view = HubView { me: Some(leo), ..hub_view(t, &servers, hubs) };
        simulate(view.view(HubPage::Talk(0)), USUAL).find(words).is_ok()
    };
    assert!(member(&hubs, t.hub.ticket_note) && !member(&hubs, t.hub.ticket_all));
    assert!(member(&hubs, t.hub.only_you));
    hubs.lives[0].channel = Some(2);
    assert!(member(&hubs, t.hub.notices_note));
}

/// A lista com três categorias: uma aberta, uma fechada com alguém falando e uma vazia.
fn sorted_hub() -> (Vec<SavedServer>, Hubs) {
    use nekoyobu_hub::{Category, Sign};
    let (mut servers, mut hubs) = lively_hub();
    let state = &mut hubs.lives[0].state;
    let mut extra = state.channels[2].clone();
    (extra.id, extra.name) = (4, "clipes".into());
    state.channels.push(extra);
    let mut second = state.voices[1].clone();
    (second.id, second.name) = (3, "time dois".into());
    state.voices.push(second);
    let category =
        |id, name: &str, rooms: &[Sign]| Category { id, name: name.into(), rooms: rooms.to_vec() };
    state.categories = vec![
        category(
            1,
            "Counter-Strike",
            &[Sign::Text(3), Sign::Text(4), Sign::Voice(2), Sign::Voice(3)],
        ),
        category(2, "Conversa fiada", &[Sign::Text(2), Sign::Voice(1)]),
        category(3, "Música", &[]),
    ];
    servers[0].folded = vec![2];
    hubs.lives[0].replying = None;
    (servers, hubs)
}

/// O título abre e fecha, uma fechada ainda mostra onde há gente, e cada canal muda pelo menu.
#[test]
fn categories_fold_and_channels_move_between_them() {
    use nekoyobu_hub::Sign;
    let (servers, mut hubs) = sorted_hub();
    hubs.editing = Some(crate::app::Editing::Category(1));
    hubs.page = Some(HubPage::Talk(0));
    for language in Language::ALL {
        let t = language.texts();
        let view = || hub_view(t, &servers, &hubs);
        let page = || view().view(HubPage::Talk(0));
        let sent = click(page(), USUAL, "Counter-Strike");
        assert!(matches!(sent[..], [Message::Hub(HubMessage::Fold(0, 1))]), "{sent:?}");
        let has = |words: &str| simulate(page(), USUAL).find(words).is_ok();
        assert!(has("# clipes") && has("time dois"), "aberta");
        // A segunda está fechada: a voz tem gente e o texto tem algo por ler.
        assert!(has("voz") && has("# jogos"));
        let mut quiet = servers.clone();
        quiet[0].quiet.insert("2".into(), u64::MAX);
        let page = hub_view(t, &quiet, &hubs).view(HubPage::Talk(0));
        assert!(simulate(page, USUAL).find("# jogos").is_err(), "sem novidade, some");
        let (_, items) = view().category_list(0, Sign::Text(4)).unwrap();
        assert_eq!(items.len(), 3, "as outras duas, e fora");
        assert_eq!(view().category_list(0, Sign::Text(1)).unwrap().1.len(), 3);
        let tall = Size::new(1264.0, 2200.0);
        let sent = keyboard::sent_by(view().view(HubPage::Manage(0)), tall);
        for (room, to) in [(Sign::Text(3), None), (Sign::Text(2), Some(1))] {
            let is_it = |it: &Message| {
                matches!(it, Message::Hub(HubMessage::Place(0, of, into))
                    if (*of, *into) == (room, to))
            };
            assert!(sent.iter().any(is_it), "{room:?}: {sent:?}");
        }
    }
}

/// No botão direito sobre um servidor: silenciar, o meu apelido nele e sair.
#[test]
fn a_server_has_its_own_menu() {
    for language in Language::ALL {
        let t = language.texts();
        for (role, leaves) in
            [(nekoyobu_hub::Role::Member, true), (nekoyobu_hub::Role::Owner, false)]
        {
            let (mut servers, mut hubs) = hub(role);
            hubs.lives[0].state.is_newest = true;
            let label = if leaves { t.hub.leave } else { t.hub.remove };
            let view = hub_view(t, &servers, &hubs);
            let (_, items) = view.server_menu(0).unwrap();
            assert!(matches!(items[0], Item::More(_, Target::QuietServer(0))));
            assert!(matches!(items[1], Item::Action(name, _) if name == t.hub.nick_edit));
            assert!(matches!(items[2], Item::Danger(name, _) if name == label));
            let sent = click(view.dialog(HubDialog::Leave(0), None), SMALLEST, label);
            assert!(matches!(sent[..], [Message::Hub(HubMessage::LeaveFrom(0))]), "{sent:?}");
            drop(items);
            // O que fica neste computador primeiro para de funcionar aqui.
            servers[0].here = true;
            servers[0].quiet.insert(SavedServer::WHOLE.into(), u64::MAX);
            let (_, items) = hub_view(t, &servers, &hubs).server_menu(0).unwrap();
            assert_eq!(items.len(), if leaves { 3 } else { 2 });
            assert!(matches!(items[0], Item::Action(name, _) if name == t.hub.unquiet_server));
        }
    }
}

/// Em Privacidade, três conversas. As outras, no quadro que as mostra todas.
#[test]
fn only_a_few_conversations_are_listed() {
    use super::safety::SafetyMessage as Said;
    let (log, _) = threat();
    let named = |at: usize| crate::journal::CallLog { room: format!("Sala {at}"), ..log.clone() };
    let logs: Vec<_> = (1..=5).map(named).collect();
    let (sounds, devices) = (Sounds::default(), choices());
    let tall = Size::new(1280.0, 1600.0);
    for language in Language::ALL {
        let t = language.texts();
        let page = |calls| {
            let safety = Safety { calls: Some(calls), blocked: &[], friends: true, approval: true };
            Preferences { safety, ..preferences(t, Tab::Privacy, &sounds, &devices) }.view()
        };
        assert!(simulate(page(&logs), tall).find("Sala 3").is_ok());
        assert!(simulate(page(&logs), tall).find("Sala 4").is_err());
        assert!(simulate(page(&logs[..3]), tall).find(t.safety.record_all).is_err());
        let sent = click(page(&logs), tall, t.safety.record_all);
        assert!(matches!(sent[..], [Message::Safety(Said::All(true))]), "{sent:?}");
        assert!(simulate(safety::all_calls(t, &logs, None), tall).find("Sala 5").is_ok());
        let sent = click(safety::all_calls(t, &logs, None), SMALLEST, t.actions.close);
        assert!(matches!(sent[..], [Message::Safety(Said::All(false))]), "{sent:?}");
    }
}

/// Recolhido, um canal de voz não diz quem está nele, nem que há alguém. Entrar continua no nome.
#[test]
fn a_voice_channel_hides_who_is_in_it() {
    use nekoyobu_hub::Sign;
    let (mut servers, mut hubs) = lively_hub();
    hubs.page = Some(HubPage::Talk(0));
    let voice = hubs.lives[0].state.voices[0].id;
    for language in Language::ALL {
        let t = language.texts();
        for is_shut in [false, true] {
            servers[0].shut = if is_shut { vec![voice] } else { Vec::new() };
            // Do lado da lista, sem contar os membros à direita.
            let list = || {
                let view = hub_view(t, &servers, &hubs);
                iced::widget::container(view.rooms(0, &servers[0], &hubs.lives[0], false))
                    .width(260)
                    .into()
            };
            assert_eq!(simulate(list(), USUAL).find("Leo").is_err(), is_shut);
            let sent = click(list(), USUAL, "voz");
            assert!(
                matches!(sent[..], [Message::Hub(HubMessage::JoinVoice(0, id))] if id == voice)
            );
            let sent = click(list(), USUAL, t.hub.voices);
            assert!(matches!(sent[..], [Message::Hub(HubMessage::Shut(0, None))]), "{sent:?}");
            let by_key = keyboard::sent_by(list(), USUAL);
            let is_arrow = |it: &Message| matches!(it, Message::Hub(HubMessage::Shut(0, Some(id))) if *id == voice);
            assert!(by_key.iter().any(is_arrow));
            let label = if is_shut { t.hub.voice_open } else { t.hub.voice_shut };
            let view = hub_view(t, &servers, &hubs);
            let (_, items) = view.sign_options(0, Sign::Voice(voice)).unwrap();
            assert!(items.iter().any(|it| matches!(it, Item::Action(name, _) if *name == label)));
            // Na tela inicial, o canal continua ali, com a seta que o abre de novo.
            let side = || Home { servers: &servers, hubs: &hubs, ..home(t) }.list();
            assert!(simulate(side(), USUAL).find("voz").is_ok());
            assert_eq!(simulate(side(), USUAL).find("Leo").is_err(), is_shut);
            assert!(keyboard::sent_by(side(), USUAL).iter().any(is_arrow));
        }
    }
}

/// Uma conversa em um servidor, com quem manda e quem espera.
fn hub(role: nekoyobu_hub::Role) -> (Vec<SavedServer>, Hubs) {
    use nekoyobu_hub::{
        Attached, Channel, Doing, Limits, Member, Pages, Phase, Post, Role, Said, State,
        VoiceChannel,
    };
    let member = |key: u8, name: &str, role, online| Member {
        key: PublicKey([key; 32]),
        name: name.into(),
        role,
        online,
        mood: Mood::default(),
        phrase: String::new(),
        face: None,
        banner: None,
        effect: None,
        grades: Vec::new(),
        hushed: Vec::new(),
        guarded: false,
        bot: false,
        made: false,
        real: None,
        color: None,
    };
    let said = |id, key: u8, name: &str, text: &str, files| Said {
        id,
        author: PublicKey([key; 32]),
        name: name.into(),
        post: Post {
            channel: 1,
            at: 1_790_000_000_000 + id.unsigned_abs() * 90_000,
            text: text.into(),
            files,
            signature: String::new(),
            reply: None,
            poll: None,
            to: None,
        },
        whose: None,
        reactions: Vec::new(),
        preview: None,
        edit: None,
        quoted: None,
        pinned: false,
        tally: None,
    };
    let file = |name: &str, size| Attached { sha256: name.into(), name: name.into(), size };
    let all = vec![
        said(
            1,
            2,
            "Leo",
            "Subi o mapa novo aqui, fica guardado para todo mundo.",
            vec![file("mapa-da-toca.zip", 48_300_000)],
        ),
        said(2, 1, "Gabriel", "Boa! Sábado às nove, então?", Vec::new()),
        said(
            3,
            3,
            "Bia Fernandes",
            "Eu vou. Levo a Duda, que entrou ontem e ainda não leu nada do que a gente combinou por aqui na semana passada.",
            Vec::new(),
        ),
    ];
    let channel = |id, name: &str, last, keep_days| Channel {
        circle: None,
        locked: None,
        id,
        name: name.into(),
        keep_days,
        last,
        access: None,
        slow: None,
        mode: Some(nekoyobu_hub::Mode::Open),
    };
    let voice = |id, name: &str, people: &[u8]| VoiceChannel {
        circle: None,
        locked: None,
        id,
        name: name.into(),
        secret: String::new(),
        pass: String::new(),
        access: None,
        allowed: Vec::new(),
        talk: None,
        people: people.iter().map(|key| PublicKey([*key; 32])).collect(),
        doing: people
            .iter()
            .enumerate()
            .map(|(at, key)| {
                let doing =
                    Doing { screen: at == 0, muted: at == 1, reduced: 40, ..Doing::default() };
                (PublicKey([*key; 32]), doing)
            })
            .collect(),
    };
    let mut state = State {
        phase: Phase::Open,
        server: "Toca dos gatos".into(),
        running: "0.11.0".into(),
        role,
        limits: Some(Limits { file: 100 << 20, total: 20 << 30, used: 34 << 27 }),
        channels: vec![
            channel(1, "geral", 3, None),
            channel(2, "jogos", 9, None),
            channel(3, "memes", 0, Some(30)),
        ],
        members: vec![
            member(1, "Gabriel", Role::Owner, true),
            member(2, "Leo", Role::Admin, true),
            member(3, "Bia Fernandes", Role::Member, false),
        ],
        voices: vec![voice(1, "voz", &[1, 2]), voice(2, "jogos", &[])],
        relay: true,
        waiting: vec![member(7, "Duda", Role::Member, true)],
        ..State::default()
    };
    if role == Role::Member {
        state.waiting.clear();
    }
    state.pages.insert(1, Pages { all, more: true, ready: true });
    let mut live = HubLive::default();
    (live.state, live.channel) = (state, Some(1));
    live.state.key = Some(PublicKey([9; 32]));
    live.arrange(Some(PublicKey([1; 32])));
    let saved = |name: &str, address: &str| SavedServer {
        name: name.into(),
        address: address.into(),
        setup: "x".into(),
        seen: [("1".into(), 3)].into(),
        ..SavedServer::default()
    };
    let servers = vec![saved("Toca dos gatos", "turma.exemplo.com"), saved("Só ideias", "")];
    let hubs = Hubs {
        lives: vec![live, HubLive::default()],
        name: "Toca dos gatos".into(),
        address: "turma.exemplo.com".into(),
        ..Hubs::default()
    };
    (servers, hubs)
}

/// A mesma conversa, com imagens, um vídeo e um link.
fn hub_with_pictures() -> (Vec<SavedServer>, Hubs) {
    use nekoyobu_hub::{Attached, Role};
    let (servers, mut hubs) = hub(Role::Owner);
    let live = &mut hubs.lives[0];
    let file = |name: &str, size| Attached { sha256: name.into(), name: name.into(), size };
    let all = &mut live.state.pages.get_mut(&1).unwrap().all;
    all[0].post.text.clear();
    all[0].post.files = vec![file("toca.png", 900_000)];
    all[1].post.files = ["um.png", "dois.gif", "tres.jpg"].map(|name| file(name, 400_000)).to_vec();
    all[2].post.text = "olha esse https://youtu.be/abc".into();
    all[2].post.files = vec![file("jogada.mp4", 38_000_000)];
    live.state.version += 1;
    live.arrange(Some(PublicKey([1; 32])));
    let ids: Vec<_> =
        live.talk.chat.lines.iter().flat_map(|line| &line.files).map(|file| file.id).collect();
    for (at, id) in ids.iter().take(3).enumerate() {
        let shade = u8::try_from(60 * at).unwrap();
        let pixels = [250 - shade, 60 + shade, 150, 255].repeat(320 * 200);
        let handle = iced::widget::image::Handle::from_rgba(320, 200, pixels);
        live.talk.chat.draw(*id, Some(&Picture::Ready(handle, (320, 200))));
    }
    live.talk.chat.lines[2].preview = Some(crate::preview::LinkCard {
        link: "https://youtu.be/abc".into(),
        title: "Que gol foi esse? Melhores momentos".into(),
        site: "youtu.be".into(),
        picture: None,
    });
    (servers, hubs)
}

fn hub_view<'a>(t: &'static Texts, servers: &'a [SavedServer], hubs: &'a Hubs) -> HubView<'a> {
    Home { servers, hubs, ..home(t) }.hub()
}

fn nobody() -> &'static HashSet<String> {
    static NONE: LazyLock<HashSet<String>> = LazyLock::new(HashSet::new);
    &NONE
}

/// Leo online, com quem se conversa, e uma mensagem de Bia por ler.
fn circle() -> Circle {
    let mut circle = Circle::default();
    for index in 1..=4 {
        let mut live = Live::default();
        if index < 3 {
            live.peer = Some(PeerId(u32::from(index)));
            live.snapshot.people = vec![person(PeerId(u32::from(index)), "Leo")];
        }
        circle.lives.insert(PublicKey([index; 32]), live);
    }
    circle.lives.get_mut(&PublicKey([2; 32])).unwrap().talk.chat.unread = 3;
    circle
}

fn saved_rooms() -> Vec<SavedRoom> {
    let room = |name: &str, people: &[&str], hours: u64| SavedRoom {
        keys: Vec::new(),
        name: name.to_owned(),
        people: people.iter().map(|name| (*name).to_owned()).collect(),
        last: 1_800_000_000 - hours * 3600,
        // A mais antiga só abre com quem a criou.
        key: if hours > 24 { "NEKO -".to_owned() } else { String::new() },
        favorite: hours == 0,
        // Só a primeira é minha.
        owner: (hours == 0).then(|| PublicKey([1; 32]).to_string()),
        only_owner: hours > 24,
        passing: false,
    };
    vec![
        room("Sala de Gabriel", &["Leo", "Bia"], 0),
        room("Sala de Ana Clara", &["Ana Clara", "Leo", "Mateus", "Duda", "Zé"], 5),
        room("Sala de Bia", &[], 24 * 3),
    ]
}

fn choices() -> Vec<DeviceChoice> {
    ["Padrão do sistema", "Microfone (HyperX SoloCast)"]
        .iter()
        .map(|name| DeviceChoice { id: None, name: (*name).to_owned() })
        .collect()
}

fn lobby<'a>(t: &'static Texts, devices: &'a [DeviceChoice]) -> Lobby<'a> {
    Lobby {
        t,
        nickname: "Gabriel",
        creating: true,
        owns: true,
        keep: true,
        guests: false,
        room_name: "",
        inputs: devices,
        outputs: devices,
        input: None,
        output: None,
        level: 0.6,
        has_microphone: true,
        muted: true,
        mic_volume: 100,
        auto_gain: true,
        even_voices: true,
        cancel_echo: true,
        reduce_noise: false,
        threshold: None,
        skips: false,
        output_volume: 85,
        limit: Audio::USUAL_LIMIT,
        firewall: Firewall::Open,
        video: video(),
        cameras: cameras(),
        camera_on: false,
        preview: None,
    }
}

fn cameras() -> &'static CameraPage {
    static ALL: LazyLock<CameraPage> = LazyLock::new(|| {
        let camera = |name: &str| CameraInfo { id: name.into(), name: name.into() };
        CameraPage { cameras: Some(vec![camera("Logitech C920"), camera("OBS")]) }
    });
    &ALL
}

/// Quanto o gato se afasta do caminho dele, em pontos da tela, a cada passo da volta. Um olho
/// fechado muda o centro, então só vale até piscar.
#[test]
#[ignore = "mede o movimento do Loader"]
fn the_cat_moves_without_shaking() {
    const SIZE: f32 = 128.0;
    let mut worst = 0.0_f32;
    let mut before: Option<(f32, f32)> = None;
    let mut steps = Vec::new();
    for step in 0_u8..44 {
        let now = f32::from(step) / 80.0;
        let cat = iced::widget::container(super::loader::still(SIZE, now)).center(iced::Fill);
        let picture = pixels(cat.into(), Size::new(200.0, 200.0));
        let (mut x, mut y, mut all) = (0.0, 0.0, 0.0);
        for (column, row, point) in picture.enumerate_pixels() {
            // As partes brancas: a cor mais clara conta mais.
            let white = f32::from(point[0].min(point[1]).min(point[2])) / 255.0;
            if white > 0.1 {
                x += white * column as f32;
                y += white * row as f32;
                all += white;
            }
        }
        let here = (x / all, y / all);
        if let Some(before) = before {
            steps.push((here.0 - before.0, here.1 - before.1));
        }
        before = Some(here);
    }
    // O passo muda aos poucos. Um tremor aparece como um passo muito diferente dos vizinhos.
    for near in steps.windows(3) {
        let middle = |part: fn(&(f32, f32)) -> f32| {
            (part(&near[1]) - (part(&near[0]) + part(&near[2])) / 2.0).abs()
        };
        worst = worst.max(middle(|it| it.0)).max(middle(|it| it.1));
    }
    println!("maior salto: {worst:.3} ponto");
    assert!(worst < 0.15, "{worst}");
}

fn pixels(screen: Element<'_, Message>, size: Size) -> image::RgbaImage {
    shot(&mut simulate(screen, size))
}

fn shot(screen: &mut Simulator<'_, Message>) -> image::RgbaImage {
    let shot = screen.snapshot(&theme::new(Tone::Dark)).unwrap();
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let next = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let place = std::env::temp_dir().join(format!("turma-pontos-{}-{next}-", std::process::id()));
    let _ = shot.matches_image(&place);
    let start = place.file_name().unwrap().to_string_lossy().into_owned();
    let files = std::fs::read_dir(place.parent().unwrap()).unwrap().flatten();
    let mut files = files.filter(|it| it.file_name().to_string_lossy().starts_with(&start));
    let file = files.next().unwrap().path();
    let picture = image::open(&file).unwrap().to_rgba8();
    std::fs::remove_file(file).unwrap();
    picture
}

/// Uma tela pronta, como ela fica atrás de um quadro.
fn blurred(screen: Element<'_, Message>) -> Handle {
    let picture = pixels(screen, USUAL);
    crate::pictures::frosted(&picture, picture.dimensions()).unwrap()
}

/// Uma música no meio.
fn tune() -> nekoyobu_network::Listening {
    let length = std::time::Duration::from_secs(222);
    nekoyobu_network::Listening {
        title: "Chuva no Telhado".into(),
        artist: "Os Gatos do Beco".into(),
        album: "Sete Vidas".into(),
        began: std::time::Instant::now()
            .checked_sub(length / 3)
            .unwrap_or_else(std::time::Instant::now),
        length,
        cover: None,
    }
}

/// Alguém conectado, sem nada de especial.
pub fn person(id: PeerId, name: &str) -> Person {
    Person {
        id,
        name: name.to_owned(),
        is_host: false,
        connected: true,
        returning: false,
        path: Some(Path::Local),
        address: None,
        mic_muted: false,
        deafened: false,
        reduced: 0,
        round_trip: std::time::Duration::from_millis(14),
        voice_received: 100,
        voice_lost: 0,
        stream: Each::default(),
        mood: Mood::default(),
        phrase: String::new(),
        playing: None,
        listening: None,
        watched: Each::default(),
        watches_me: Each::default(),
        watchers: Vec::new(),
        plays: Vec::new(),
        identity: None,
        unproven: false,
        photo: None,
        motion: None,
        effect: Default::default(),
        banner: Look::default(),
    }
}

fn room(people: usize) -> Snapshot {
    let names = [
        "Leo",
        "Bia",
        "Ana Clara",
        "Mateus",
        "Zé",
        "Rafa",
        "Duda",
        "Nina",
        "Caio",
        "Lia",
        "Téo",
        "Bruno",
        "Isa",
        "Max",
    ];
    let person = |(index, name): (usize, &&str)| Person {
        connected: index != 1,
        returning: index == 1,
        path: Some(if index == 2 { Path::Internet } else { Path::Local }),
        mic_muted: index >= 2,
        deafened: index == 3,
        identity: (index != 2).then_some(PublicKey([index as u8; 32])),
        unproven: false,
        ..person(PeerId(u32::try_from(index).unwrap()), name)
    };
    Snapshot {
        phase: Phase::InRoom,
        room: "Sala de Gabriel".to_owned(),
        owner: Some(PublicKey([0; 32])),
        keeping: Keeping::Everyone,
        is_host: true,
        invite: Some(Invite {
            addresses: vec!["192.168.0.10:47800".parse().unwrap()],
            secret: "K7QWMRT4XH2PZN8C".to_owned(),
            server: None,
            lent: None,
        }),
        reach: Reach::Meeting,
        approval: true,
        arrivals: Vec::new(),
        people: names.iter().enumerate().take(people).map(person).collect(),
        video_limit: Each::default(),
        key: None,
        undelivered: Vec::new(),
        transfers: Vec::new(),
    }
}

/// A chamada, ocupando a tela ou no canto.
fn mini(is_large: bool) -> Mini<'static> {
    static OTHERS: LazyLock<Vec<Person>> = LazyLock::new(|| room(2).people);
    Mini {
        others: &OTHERS,
        room: "voz",
        people: 3,
        lasted: std::time::Duration::from_secs(1452),
        is_sharing: false,
        place: Some((0, 1)),
        is_large,
        heard: Heard::default(),
        am_speaking: false,
    }
}

fn call<'a>(t: &'static Texts, snapshot: &'a Snapshot, speaking: &'a [PeerId]) -> CallView<'a> {
    let shown = mini(true);
    CallView {
        t,
        home: Home { mini: Some(shown), ..home(t) },
        lasted: shown.lasted,
        dark: true,
        nickname: "Gabriel",
        snapshot,
        server: None,
        mute: MuteState::default(),
        shortcuts: shortcuts(),
        known: &[],
        floating: false,
        doubted: doubted(),
        pings: pings(),
        code: Some("K7QW-MRT4-XH2P"),
        is_owner: true,
        room_name: "Toca dos gatos",
        heard: Heard { speaking, silenced: &[] },
        am_speaking: true,
        has_microphone: true,
        copied: false,
        question: None,
        frost: None,
        leaving: None,
        leave_menu: false,
        audio_menu: false,
        share_menu: false,
        side: None,
        friends: friends(t, Box::leak(Box::default())),
        chat: silent_chat(),
        showing: None,
        portraits: portraits(),
        dropping: false,
        audio: audio(),
        menu: None,
        tiles: &[],
        focus: None,
        camera_on: false,
        camera: None,
        video: video(),
        camera_preview: None,
        sharing: None,
        absent: 0,
        music: None,
        full_screen: None,
    }
}

/// Eu e a segunda pessoa com foto, para os dois casos aparecerem.
fn portraits() -> &'static Portraits {
    static ALL: std::sync::OnceLock<Portraits> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        let mut all = Portraits::default();
        for (id, from, to) in
            [(None, [255, 60, 150], [40, 20, 90]), (Some(PeerId(1)), [250, 200, 60], [20, 90, 120])]
        {
            let mix = |x: u32, part: usize| {
                u8::try_from((from[part] * (223 - x) + to[part] * x) / 223).unwrap()
            };
            let photo = image::RgbImage::from_fn(224, 224, |x, y| {
                let x = (x + y) / 2;
                image::Rgb([mix(x, 0), mix(x, 1), mix(x, 2)])
            });
            let mut file = std::io::Cursor::new(Vec::new());
            photo.write_to(&mut file, image::ImageFormat::Jpeg).unwrap();
            all.set(id, Some(file.into_inner().into()), None);
        }
        all
    })
}

/// Uma foto deitada, com um círculo claro fora do meio.
fn draft() -> crate::portraits::Draft {
    let path = std::env::temp_dir().join(format!("turma-recorte-{}.png", std::process::id()));
    image::RgbImage::from_fn(900, 600, |x, y| {
        let away = (f64::from(x) - 560.0).hypot(f64::from(y) - 240.0);
        let shade = u8::try_from(y / 4).unwrap();
        if away < 110.0 { image::Rgb([250, 220, 120]) } else { image::Rgb([30, 60 + shade, 140]) }
    })
    .save(&path)
    .unwrap();
    let draft = crate::portraits::open(&path).unwrap();
    std::fs::remove_file(path).unwrap();
    draft
}

fn silent_chat() -> &'static Chat {
    static CHAT: std::sync::OnceLock<Chat> = std::sync::OnceLock::new();
    CHAT.get_or_init(Chat::default)
}

/// Com mensagens de todo tipo. A terceira não chegou a Bia.
fn busy_chat() -> Chat {
    let mut chat = Chat::default();
    let long_ago = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(60));
    let mut say = |author, name: &str, private, text: &str| {
        let (name, text) = (name.to_owned(), text.to_owned());
        let time = Some((21, 4));
        chat.add(Line {
            author,
            name,
            private,
            text,
            time,
            since: None,
            at: long_ago.unwrap(),
            files: Vec::new(),
            number: 0,
            preview: None,
            waits_for: None,
            seems_late: None,
        });
    };
    say(Author::Peer(PeerId(0)), "Leo", false, "Olha o FPS liso, zero travamento! 🐱🔥");
    say(Author::Peer(PeerId(2)), "Ana Clara", true, "Já volto pro microfone.");
    say(
        Author::Me(1),
        "",
        false,
        "https://exemplo.com.br/um-endereco-comprido/que-nao-cabe-em-uma-linha",
    );
    say(Author::Me(2), "Leo", true, "Bora depois?");
    chat
}

/// Uma mensagem com um link que tem prévia, e outra com um que não tem.
fn linked_chat() -> Chat {
    let mut chat = busy_chat();
    chat.lines.drain(..2);
    chat.lines.truncate(1);
    let mut line = chat.lines[0].clone();
    line.text = "olha esse gol: https://youtu.be/abc123 kkkk".into();
    (line.author, line.name) = (Author::Peer(PeerId(0)), "Leo".into());
    line.preview = Some(crate::preview::LinkCard {
        link: "https://youtu.be/abc123".into(),
        title: "O gol mais bonito do ano, narrado por quem estava no estádio".into(),
        site: "youtu.be".into(),
        picture: Some((picture((520, 292)), (520, 292))),
    });
    chat.lines.insert(0, line);
    chat
}

/// Arquivos em todos os estados. Os três primeiros são de Leo, e o último é meu.
fn files_chat() -> (Chat, Vec<Transfer>) {
    let mut chat = Chat::default();
    let mut transfers = Vec::new();
    let mut add =
        |owner: Option<PeerId>, number, name: &str, size, states: &[(u32, u64, TransferState)]| {
            let id = FileId { owner, number };
            let from = "Leo".to_owned();
            let card = FileCard {
                id,
                name: name.to_owned(),
                size,
                from: from.clone(),
                picture: None,
                mine: owner.is_none().then(|| "C:/x".into()),
                passing: false,
            };
            let author = owner.map_or(Author::Me(number), Author::Peer);
            let (time, at) = (Some((21, 4)), std::time::Instant::now());
            let name = if owner.is_some() { from } else { String::new() };
            chat.add(Line {
                author,
                name,
                private: false,
                text: String::new(),
                time,
                since: None,
                at,
                files: vec![card],
                number: 0,
                preview: None,
                waits_for: None,
                seems_late: None,
            });
            transfers.extend(states.iter().map(|(peer, done, state)| Transfer {
                id,
                peer: PeerId(*peer),
                done: *done,
                state: state.clone(),
                partial: None,
                path: (*state == TransferState::Kept).then(|| "C:/x".into()),
            }));
        };
    let leo = Some(PeerId(0));
    add(leo, 1, "instalador.exe", 9_000_000, &[(0, 0, TransferState::Offered)]);
    add(leo, 2, "mapa-coop-v3.zip", 50_541_363, &[(0, 22_000_000, TransferState::Running)]);
    add(leo, 3, "foto.png", 2_400_000, &[(0, 2_400_000, TransferState::Kept)]);
    let mine = [
        (0, 1_000_000, TransferState::Running),
        (2, 3_000_000, TransferState::Kept),
        (3, 0, TransferState::Refused),
    ];
    add(None, 4, "gravação da partida de ontem à noite.mp4", 3_000_000, &mine);
    (chat, transfers)
}

/// Uma imagem que já chegou, um vídeo de Leo que falta pedir, um que está vindo e um meu.
fn films_chat() -> (Chat, Vec<Transfer>) {
    let (mut chat, mut transfers) = files_chat();
    chat.lines.swap(0, 2);
    transfers.swap(0, 2);
    let names = ["foto.png", "jogada incrível.mp4", "gravação.mkv", "minha partida.mp4"];
    for (line, name) in chat.lines.iter_mut().zip(names) {
        let file = &mut line.files[0];
        name.clone_into(&mut file.name);
        file.passing = name != "jogada incrível.mp4" && file.id.owner.is_some();
        if name == "foto.png" {
            let size = (480, 270);
            file.picture = Some(Picture::Ready(picture(size), size));
        }
    }
    for transfer in &mut transfers {
        transfer.state = match transfer.id.number {
            1 => TransferState::Running,
            2 => TransferState::Offered,
            _ => TransferState::Kept,
        };
        transfer.done = 4_000_000;
    }
    (chat, transfers)
}

/// Uma conversa guardada em que Leo ameaça.
fn threat() -> (crate::journal::CallLog, crate::journal::Who) {
    use crate::journal::{CallLog, Entry, What, Who};
    let leo = Who {
        name: "Leo".into(),
        key: Some(PublicKey([5; 32])),
        address: Some("200.1.2.3:50123".into()),
        mine: false,
    };
    let said = What::Said { who: leo.clone(), to: None, text: "…".into(), proof: None };
    let bia = Who { name: "Bia".into(), key: Some(PublicKey([6; 32])), ..leo.clone() };
    let entry =
        |what| Entry { at: 1_790_000_000_000, call: 1, room: "Sala de Gabriel".into(), what };
    let entries = [What::Here(leo.clone()), What::Here(bia), said.clone(), said];
    let entries = entries.into_iter().map(entry).collect();
    let call = 1_790_000_000_000;
    (CallLog { call, room: "Sala de Gabriel".into(), entries, lines: Vec::new() }, leo)
}

fn with_friends<'a>(t: &'static Texts, circle: &'a Circle) -> Element<'a, Message> {
    Home { friends: friends(t, circle), ..home(t) }.view()
}

/// Gerenciar os perfis nunca prende ninguém, nem com um perfil só e com PIN.
#[test]
fn managing_profiles_always_has_a_way_out() {
    use crate::app::{Gate, GateMessage, Shown};
    let shown = |id: &str, name: &str| Shown {
        profile: nekoyobu_storage::profiles::Profile {
            id: id.into(),
            name: name.into(),
            photo: None,
            motion: None,
            has_pin: true,
        },
        photo: None,
        film: None,
    };
    for language in Language::ALL {
        let t = language.texts();
        for all in [vec![shown("", "Ana")], vec![shown("", "Ana"), shown("2", "Leo")]] {
            let gate = Gate { all, managing: true, ..Gate::default() };
            let view = || super::gate::view(t, true, &gate);
            let sent = click(view(), SMALLEST, t.profiles.done);
            assert!(matches!(sent[..], [Message::Gate(GateMessage::Manage)]), "{sent:?}");
            let sent = click(view(), SMALLEST, "Ana");
            assert!(matches!(&sent[..], [Message::Gate(GateMessage::Pick(_))]), "{sent:?}");
        }
    }
}

/// A lista de amigos inteira se usa na menor janela, nos três idiomas.
#[test]
fn friends_are_reachable() {
    use FriendsMessage as Said;
    let (leo, bia) = (PublicKey([1; 32]), PublicKey([2; 32]));
    for language in Language::ALL {
        let t = language.texts();
        let f = &t.friends;
        for size in [SMALLEST, USUAL] {
            let tall = Size::new(size.width, 900.0);
            let mut all = circle();
            // O caminho do teclado, mais lento, basta uma vez.
            if (language, size) == (Language::Spanish, SMALLEST) {
                let sent = keyboard::sent_by(with_friends(t, &all), size);
                let copies = |it: &Message| matches!(it, Message::Friends(Said::CopyId));
                assert!(sent.iter().any(copies), "{sent:?}");
            }
            let nameless = Home { nickname: "", ..home(t) }.view();
            let sent = click(nameless, size, t.settings.configure);
            assert!(matches!(sent[..], [Message::OpenProfile]), "{sent:?}");
            // Sem um ID escrito, não há o que adicionar.
            assert!(click(with_friends(t, &all), size, f.add).is_empty());
            all.draft = "9be7".into();
            let sent = click(with_friends(t, &all), size, f.add);
            assert!(matches!(sent[..], [Message::Friends(Said::Add)]), "{sent:?}");
            for (label, yes) in [(f.accept, true), (f.refuse, false)] {
                let sent = click(with_friends(t, &all), tall, label);
                let is_it = |it: &Message| matches!(it, Message::Friends(Said::Answer(_, on)) if *on == yes);
                assert!(sent.iter().any(is_it), "{sent:?}");
            }
            for (name, key) in [("Leo", leo), ("Bia Fernandes", bia)] {
                let sent = click(with_friends(t, &all), tall, name);
                let is_it = |it: &Message| matches!(it, Message::Friends(Said::Expand(open)) if *open == key);
                assert!(sent.iter().any(is_it), "{sent:?}");
            }
            for (doubt, label) in [
                (Doubt::Remove, f.yes_remove),
                (Doubt::Block, t.safety.block),
                (Doubt::Erase, f.yes_erase),
            ] {
                all.asking = Some((code(leo), doubt));
                let sent = click(with_friends(t, &all), tall, label);
                assert!(
                    matches!(&sent[..], [Message::Friends(Said::Remove(it) | Said::Block(it) | Said::Erase(it))] if *it == code(leo)),
                    "{sent:?}"
                );
            }
            all.asking = None;
            // A conversa: escrever vai para ela, e não para a sala.
            all.open = Some(leo);
            let chat = &mut all.lives.get_mut(&leo).unwrap().talk.chat;
            chat.choose(Recipient { id: Some(PeerId(1)), name: "Leo".into() });
            chat.write("bora?");
            let mut screen = simulate(with_friends(t, &all), size);
            screen.click(iced_test::selector::id(super::chat::TO_FRIEND)).unwrap();
            let _ = screen.tap_key(iced::keyboard::key::Named::Enter);
            let sent: Vec<_> = screen.into_messages().collect();
            let is_it =
                |it: &Message| matches!(it, Message::Friend(key, ChatMessage::Send) if *key == leo);
            assert!(sent.iter().any(is_it), "{sent:?}");
        }
    }
}

/// O que dá para fazer com cada sala: só quem criou troca o nome, e só enquanto ninguém está lá.
#[test]
fn only_my_rooms_can_be_renamed() {
    let mut saved = saved_rooms();
    saved[0].key = "aberta".into();
    let open = HashSet::from(["aberta".to_owned()]);
    for language in Language::ALL {
        let t = language.texts();
        let options = |index, open| {
            let view = Home { rooms: &saved, open, ..home(t) };
            let (_, items) = view.room_options(index).unwrap();
            let all = items.into_iter().filter_map(|item| match item {
                Item::Action(label, message) | Item::Danger(label, message) => {
                    Some((label.to_owned(), message))
                }
                Item::Slider(_)
                | Item::Profile(_)
                | Item::Named(..)
                | Item::Check(..)
                | Item::More(..) => None,
            });
            all.collect::<Vec<_>>()
        };
        let labels = |all: &[(String, Message)]| -> Vec<_> {
            all.iter().map(|(label, _)| label.clone()).collect()
        };
        let mine = options(0, nobody());
        let h = &t.home;
        assert_eq!(labels(&mine), [h.reopen, h.unfavorite, h.rename, h.forget]);
        assert!(matches!(mine[0].1, Message::Reopen(0)));
        assert!(matches!(mine[1].1, Message::Favorite(0)));
        assert!(matches!(mine[2].1, Message::AskRename(Some(0))));
        assert!(matches!(mine[3].1, Message::AskForget(Some(0))));
        assert_eq!(labels(&options(0, &open)), [h.join, h.unfavorite, h.forget], "com gente lá");
        let theirs = labels(&options(2, nobody()));
        assert_eq!(theirs, [h.join, h.favorite, h.forget], "só quem criou reabre");
        for size in [SMALLEST, USUAL] {
            let view = |name| asked(Home { rooms: &saved, renaming: Some((0, name)), ..home(t) });
            let sent = click(view("Toca"), size, t.hub.save);
            assert!(matches!(sent[..], [Message::RenameSaved]), "{sent:?}");
            assert!(click(view("  "), size, t.hub.save).is_empty());
        }
    }
}

/// Cada um só vê os botões do que pode fazer no servidor.
#[test]
fn a_server_shows_what_each_one_may_do() {
    use nekoyobu_hub::Role;
    let tall = Size::new(1280.0, 1400.0);
    let duda = PublicKey([7; 32]);
    for language in Language::ALL {
        let t = language.texts();
        let (servers, hubs) = hub(Role::Owner);
        let press = |page, label: &str| {
            let sent = click(hub_view(t, &servers, &hubs).view(page), tall, label);
            sent.into_iter().map(|message| match message {
                Message::Hub(message) => message,
                message => panic!("{message:?}"),
            })
        };
        let mut sent = press(HubPage::Talk(0), "# jogos");
        assert!(matches!(sent.next(), Some(HubMessage::OpenChannel(0, 2))));
        let mut sent = press(HubPage::Talk(0), t.hub.older);
        assert!(matches!(sent.next(), Some(HubMessage::Older)));
        let mut sent = press(HubPage::Talk(0), t.friends.accept);
        assert!(matches!(sent.next(), Some(HubMessage::Admit(key, true)) if key == duda));
        let mut sent = press(HubPage::Manage(0), t.hub.demote);
        assert!(matches!(sent.next(), Some(HubMessage::SetRole(_, Role::Member))));
        let mut sent = press(HubPage::Manage(0), t.hub.promote);
        assert!(matches!(sent.next(), Some(HubMessage::SetRole(_, Role::Admin))));
        let (servers, mut hubs) = hub(Role::Owner);
        hubs.lives[0].state.running = "0.12.1".into();
        let leo = PublicKey([2; 32]);
        let gives = |hubs: &Hubs| {
            let view = hub_view(t, &servers, hubs).view(HubPage::Manage(0));
            let sent = keyboard::sent_by(view, tall).into_iter();
            sent.filter(|it| matches!(it, Message::Hub(HubMessage::AskGive(Some(_))))).count()
        };
        assert_eq!(gives(&hubs), 2, "a posse vai para qualquer um dos outros");
        hubs.giving = Some(leo);
        let view = hub_view(t, &servers, &hubs).view(HubPage::Manage(0));
        let sent = click(view, tall, t.hub.give_sure);
        assert!(matches!(sent[..], [Message::Hub(HubMessage::Give(key))] if key == leo));
        let mut sent = press(HubPage::Manage(0), t.hub.export);
        assert!(matches!(sent.next(), Some(HubMessage::Export)));
        // Só com um endereço dá para entrar. Fora do quadro, um clique desiste.
        let (servers, hubs) = (Vec::new(), Hubs { address: "turma.com".into(), ..Hubs::default() });
        let view = |dialog| hub_view(t, &servers, &hubs).dialog(dialog, None);
        for size in [SMALLEST, USUAL] {
            let enters = |view| {
                let sent = keyboard::sent_by(view, size).into_iter();
                sent.filter(|it| matches!(it, Message::Hub(HubMessage::Enter))).count()
            };
            assert!(enters(view(HubDialog::Enter)) > 0);
            let empty = Hubs::default();
            assert_eq!(enters(hub_view(t, &servers, &empty).dialog(HubDialog::Enter, None)), 0);
            let sent = click(view(HubDialog::Enter), size, t.actions.cancel);
            assert!(matches!(sent[..], [Message::Hub(HubMessage::Open(None))]), "{sent:?}");
            let (_, items) = Home { servers: &servers, hubs: &hubs, ..home(t) }.server_options();
            assert!(matches!(
                items[..],
                [
                    Item::Action(_, Message::Hub(HubMessage::Open(Some(HubDialog::Enter)))),
                    Item::Action(_, Message::Hub(HubMessage::Open(Some(HubDialog::Create))))
                ]
            ));
        }
        let (servers, hubs) = hub(Role::Owner);
        // Da tela inicial: abrir e entrar na voz.
        for size in [SMALLEST, tall] {
            let view = || Home { servers: &servers, hubs: &hubs, ..home(t) }.view();
            let mut sent = keyboard::sent_by(view(), Size::new(size.width, 1400.0));
            sent.retain(|it| matches!(it, Message::Hub(_)));
            let is_it = |wanted: &dyn Fn(&HubMessage) -> bool| {
                sent.iter().any(|it| matches!(it, Message::Hub(it) if wanted(it)))
            };
            assert!(is_it(&|it| matches!(it, HubMessage::Go(Some(HubPage::Talk(0))))), "{sent:?}");
            assert!(is_it(&|it| matches!(it, HubMessage::Go(Some(HubPage::Manage(1))))));
            assert!(is_it(&|it| matches!(it, HubMessage::JoinVoice(0, 1))));
            // Os canais ficam na página do servidor: nas conversas recentes, só as particulares.
            assert!(!is_it(&|it| matches!(it, HubMessage::OpenChannel(..))));
        }

        // Quem só participa conversa, e sai quando quiser.
        let (mut servers, mut hubs) = hub(Role::Member);
        servers[0].setup.clear();
        hubs.lives[0].state.members[0].role = Role::Member;
        let view = |page| hub_view(t, &servers, &hubs).view(page);
        for hidden in [t.hub.promote, t.hub.demote, t.hub.export, t.hub.new_channel, t.hub.remove] {
            assert!(simulate(view(HubPage::Manage(0)), tall).find(hidden).is_err(), "{hidden}");
        }
        assert!(simulate(view(HubPage::Talk(0)), tall).find(t.friends.accept).is_err());
        let sent = click(view(HubPage::Manage(0)), tall, t.hub.leave);
        assert!(matches!(sent[..], [Message::Hub(HubMessage::Leave { erase: false })]), "{sent:?}");
    }
}

/// O botão direito destrava os canais, e aí arrastar um muda o lugar dele.
#[test]
fn channels_are_dragged_to_a_new_place() {
    use iced::mouse::{Button, Event::*};
    let t = Language::PortugueseBrazil.texts();
    let (servers, mut hubs) = hub(nekoyobu_hub::Role::Owner);
    let place = |hubs: &Hubs, name: &str| {
        let mut screen = simulate(hub_view(t, &servers, hubs).view(HubPage::Talk(0)), USUAL);
        let bounds = screen.find(name).unwrap().visible_bounds().unwrap();
        (bounds.center_x(), bounds.center_y())
    };
    let play = |hubs: &Hubs, steps: &[(f32, f32, Option<iced::mouse::Event>)]| {
        play(hub_view(t, &servers, hubs).view(HubPage::Talk(0)), steps)
    };
    let right = Some(ButtonPressed(Button::Right));
    let (down, up) = (Some(ButtonPressed(Button::Left)), Some(ButtonReleased(Button::Left)));
    let first = place(&hubs, "# geral");
    // Um servidor de antes não sabe guardar a ordem, e as opções dizem isso.
    let (_, old) = hub_view(t, &servers, &hubs).channel_options(0).unwrap();
    assert!(matches!(old[..], [Item::Action(_, Message::Hub(HubMessage::TooOld))]));
    drop(old);
    hubs.lives[0].state.approval = Some(true);
    let sent = play(&hubs, &[(first.0, first.1, right)]);
    assert!(
        matches!(
            sent[..],
            [Message::Menu(Some(Menu { target: Target::Channel(0, Sign::Text(1)), .. }))]
        ),
        "{sent:?}"
    );
    let (_, items) = hub_view(t, &servers, &hubs).channel_options(0).unwrap();
    assert!(matches!(items[..], [Item::Action(_, Message::Hub(HubMessage::Arrange(Some(0))))]));
    drop(items);

    hubs.arranging = Some(0);
    let (first, last) = (place(&hubs, "# geral"), place(&hubs, "# memes"));
    // Um clique não abre o canal.
    assert!(play(&hubs, &[(first.0, first.1, down), (first.0, first.1, up)]).is_empty());
    let drag = |from: (f32, f32), to: (f32, f32)| {
        let steps = [(from.0, from.1, down), (to.0, to.1, None), (to.0, to.1, up)];
        play(&hubs, &steps)
    };
    let sent = drag(first, (last.0, last.1 + 40.0));
    assert!(matches!(sent[..], [Message::Hub(HubMessage::MoveChannel(1, None))]), "{sent:?}");
    let sent = drag(last, (first.0, first.1 - 6.0));
    assert!(matches!(sent[..], [Message::Hub(HubMessage::MoveChannel(3, Some(1)))]), "{sent:?}");
    // Mesmo com o mouse já fora da lista.
    let sent = drag(last, (900.0, first.1 - 6.0));
    assert!(matches!(sent[..], [Message::Hub(HubMessage::MoveChannel(3, Some(1)))]), "{sent:?}");
    assert!(drag(first, (first.0, first.1 + 12.0)).is_empty(), "no mesmo lugar");
    let voice = place(&hubs, "voz");
    let sent = drag(voice, (voice.0, voice.1 + 300.0));
    assert!(matches!(sent[..], [Message::Hub(HubMessage::MoveVoice(1, None))]), "{sent:?}");
    let view = hub_view(t, &servers, &hubs).view(HubPage::Talk(0));
    let sent = click(view, USUAL, t.hub.lock_places);
    assert!(matches!(sent[..], [Message::Hub(HubMessage::Arrange(None))]), "{sent:?}");

    // Quem só participa não mexe, mesmo que a lista fique destravada por engano.
    hubs.lives[0].state.role = nekoyobu_hub::Role::Member;
    let sent = play(&hubs, &[(first.0, first.1, right)]);
    assert!(matches!(sent[..], [Message::Menu(Some(_))]), "{sent:?}");
    let (_, items) = hub_view(t, &servers, &hubs).sign_options(0, Sign::Text(1)).unwrap();
    assert!(matches!(items[..], [Item::More(_, Target::QuietChannel(0, 1))]));
    drop(items);
    assert!(hub_view(t, &servers, &hubs).channel_options(0).is_none());
}

/// Avisa que a tela mudou, como o programa faz depois de uma mensagem.
struct Nudge<'a>(Element<'a, Message>, &'a std::cell::Cell<bool>);

impl iced::advanced::Widget<Message, iced::Theme, iced::Renderer> for Nudge<'_> {
    fn children(&self) -> Vec<iced::advanced::widget::Tree> {
        vec![iced::advanced::widget::Tree::new(&self.0)]
    }

    fn diff(&self, tree: &mut iced::advanced::widget::Tree) {
        tree.diff_children(std::slice::from_ref(&self.0));
    }

    fn size(&self) -> Size<iced::Length> {
        Size::new(iced::Fill, iced::Fill)
    }

    fn layout(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        renderer: &iced::Renderer,
        limits: &iced::advanced::layout::Limits,
    ) -> iced::advanced::layout::Node {
        self.0.as_widget_mut().layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        layout: iced::advanced::Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn iced::advanced::widget::Operation,
    ) {
        self.0.as_widget_mut().operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut iced::advanced::widget::Tree,
        event: &iced::Event,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn iced::advanced::Clipboard,
        shell: &mut iced::advanced::Shell<'_, Message>,
        viewport: &iced::Rectangle,
    ) {
        if self.1.take() {
            shell.invalidate_layout();
        }
        let (child, tree) = (self.0.as_widget_mut(), &mut tree.children[0]);
        child.update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
    }

    fn draw(
        &self,
        tree: &iced::advanced::widget::Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &iced::advanced::renderer::Style,
        layout: iced::advanced::Layout<'_>,
        cursor: iced::mouse::Cursor,
        viewport: &iced::Rectangle,
    ) {
        let child = self.0.as_widget();
        child.draw(&tree.children[0], renderer, theme, style, layout, cursor, viewport);
    }
}

/// Recolher um canal de voz esconde quem está nele aos poucos, e o que vem embaixo sobe junto. Nos dois
/// lugares em que ele aparece.
#[test]
#[ignore = "liga a animação no programa inteiro: rodar sozinho"]
fn a_voice_channel_folds_little_by_little() {
    use std::cell::Cell;
    use std::time::{Duration, Instant};
    super::motion::enable(true);
    let t = Language::PortugueseBrazil.texts();
    let (open, mut hubs) = lively_hub();
    hubs.page = Some(HubPage::Talk(0));
    let mut shut = open.clone();
    shut[0].shut = hubs.lives[0].state.voices.iter().map(|voice| voice.id).collect();
    let (is_shut, changed) = (Cell::new(false), Cell::new(false));
    let servers = |is_shut| if is_shut { &shut } else { &open };
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/telas");
    for (name, below) in [("inicio", "Só ideias"), ("servidor", "voz dois")] {
        hubs.lives[0].state.voices.truncate(1);
        let mut second = hubs.lives[0].state.voices[0].clone();
        (second.id, second.name) = (99, "voz dois".into());
        second.people.clear();
        hubs.lives[0].state.voices.push(second);
        is_shut.set(false);
        let view = iced::widget::responsive(|_| {
            let home = Home { servers: servers(is_shut.get()), hubs: &hubs, ..home(t) };
            if name == "inicio" { home.list() } else { home.hub().view(HubPage::Talk(0)) }
        });
        let mut screen = simulate(Element::new(Nudge(view.into(), &changed)), USUAL);
        let draw = |screen: &mut Simulator<'_, Message>| {
            let now = iced::window::Event::RedrawRequested(Instant::now());
            let _ = screen.simulate([iced::Event::Window(now)]);
        };
        let low = |screen: &mut Simulator<'_, Message>| {
            screen.find(below).unwrap().visible_bounds().unwrap().y
        };
        std::thread::sleep(Duration::from_millis(250));
        draw(&mut screen);
        let mut ends = vec![low(&mut screen)];
        for (word, next) in [("recolhe", true), ("abre", false)] {
            is_shut.set(next);
            changed.set(true);
            draw(&mut screen);
            let (start, mut path) = (Instant::now(), vec![low(&mut screen)]);
            let mut is_shot = false;
            while start.elapsed() < Duration::from_millis(280) {
                std::thread::sleep(Duration::from_millis(12));
                draw(&mut screen);
                path.push(low(&mut screen));
                if !std::mem::replace(&mut is_shot, true) {
                    let place = folder.join(format!("voz-{name}-{word}"));
                    let _ =
                        std::fs::remove_file(folder.join(format!("voz-{name}-{word}-wgpu.png")));
                    let shot = screen.snapshot(&theme::new(Tone::Dark)).unwrap();
                    assert!(shot.matches_image(place).unwrap());
                }
            }
            println!("{name} {word}: {path:?}");
            let goes_one_way = |pair: &[f32]| {
                if next { pair[1] <= pair[0] + 0.01 } else { pair[1] >= pair[0] - 0.01 }
            };
            assert!(path.windows(2).all(goes_one_way), "{name}: {path:?}");
            assert!(path.iter().any(|y| *y != path[0] && *y != path[path.len() - 1]), "saltou");
            ends.push(path[path.len() - 1]);
            assert_eq!(screen.find("Leo").is_err(), next && name == "inicio");
        }
        assert!(ends[1] < ends[0] - 40.0 && (ends[2] - ends[0]).abs() < 0.01, "{ends:?}");
    }
    super::motion::enable(false);
}

/// A transmissão cresce do lugar dela até ocupar o palco, e volta pelo mesmo caminho. Sozinho,
/// porque liga as animações, que valem para todos os testes.
#[test]
#[ignore = "liga as animações, e grava imagens em target/telas"]
fn a_screen_grows_into_the_whole_stage() {
    use std::cell::Cell;
    use std::time::{Duration, Instant};
    super::motion::enable(true);
    let t = Language::PortugueseBrazil.texts();
    let snapshot = room(1);
    let tiles = &tiles()[..1];
    let owner = tiles[0].owner;
    let (focus, changed) = (Cell::new(None), Cell::new(false));
    let view = iced::widget::responsive(|_| {
        CallView { tiles, focus: focus.get(), ..call(t, &snapshot, &[]) }.view()
    });
    let mut screen = simulate(Element::new(Nudge(view.into(), &changed)), USUAL);
    let name = (t.share.their_screen)("Leo");
    let draw = |screen: &mut Simulator<'_, Message>| {
        let now = iced::window::Event::RedrawRequested(Instant::now());
        let _ = screen.simulate([iced::Event::Window(now)]);
    };
    let low = |screen: &mut Simulator<'_, Message>| {
        screen.find(name.as_str()).unwrap().visible_bounds().unwrap().y
    };
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/telas");
    std::thread::sleep(Duration::from_millis(300));
    draw(&mut screen);
    let small = low(&mut screen);
    let mut ends = Vec::new();
    for (word, next) in [("cresce", Some(owner)), ("volta", None)] {
        focus.set(next);
        changed.set(true);
        draw(&mut screen);
        let start = Instant::now();
        let (mut path, mut slowest) = (vec![low(&mut screen)], Duration::ZERO);
        let mut shots = 0;
        while start.elapsed() < Duration::from_millis(260) {
            std::thread::sleep(Duration::from_millis(12));
            let since = Instant::now();
            draw(&mut screen);
            slowest = slowest.max(since.elapsed());
            path.push(low(&mut screen));
            if shots == 0 {
                shots += 1;
                let place = folder.join(format!("palco-{word}"));
                let _ = std::fs::remove_file(folder.join(format!("palco-{word}-wgpu.png")));
                let shot = screen.snapshot(&theme::new(Tone::Dark)).unwrap();
                assert!(shot.matches_image(place).unwrap());
            }
        }
        println!("{word}: {path:?}, quadro mais lento {slowest:?}");
        let is_smooth = |pair: &[f32]| (pair[1] - pair[0]) * next.map_or(-1.0, |_| 1.0) >= -0.01;
        assert!(path.windows(2).all(is_smooth), "foi e voltou: {path:?}");
        ends.push(*path.last().unwrap());
    }
    assert!(ends[0] > small + 20.0 && (ends[1] - small).abs() < 0.01, "{small} {ends:?}");
}

/// Minimizar fica no canto da chamada, e só aparece com o mouse nela. A janela flutuante fica na barra
/// de baixo, com o nome.
#[test]
fn minimizing_waits_for_the_mouse_and_floating_has_a_name() {
    use super::float::FloatMessage;
    for language in Language::ALL {
        let t = language.texts();
        let snapshot = room(2);
        let view = || CallView { sharing: Some(Some(false)), ..call(t, &snapshot, &[]) }.view();
        let sent = click(view(), USUAL, t.room.float);
        assert!(matches!(sent[..], [Message::Float(FloatMessage::Toggle)]), "{sent:?}");
        // Pelo teclado, sempre dá para chegar aos dois.
        for size in [SMALLEST, USUAL] {
            let sent = keyboard::sent_by(view(), size);
            let has = |is_it: &dyn Fn(&Message) -> bool| sent.iter().filter(|it| is_it(it)).count();
            assert_eq!(has(&|it| matches!(it, Message::PlaceCall(CallPlace::Small))), 1);
            assert_eq!(has(&|it| matches!(it, Message::Float(FloatMessage::Toggle))), 1);
        }
    }
    let t = Language::PortugueseBrazil.texts();
    let snapshot = room(2);
    let view = || call(t, &snapshot, &[]).view();
    let (down, up) = (
        Some(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
        Some(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left)),
    );
    let corner = (1248.0, 74.0);
    let sent = play(view(), &[(corner.0, corner.1, down), (corner.0, corner.1, up)]);
    assert!(matches!(sent[..], [Message::PlaceCall(CallPlace::Small)]), "{sent:?}");
}

/// Como `photos`, com o mouse na chamada e fora dela.
#[test]
#[ignore = "grava imagens em target/telas"]
fn photo_of_the_call_with_the_mouse_over_it() {
    let snapshot = room(2);
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/telas");
    let (pt, es) = (Language::PortugueseBrazil.texts(), Language::Spanish.texts());
    for (name, t, size, at) in [
        ("chamada-com-mouse", pt, USUAL, (700.0, 300.0)),
        ("chamada-sem-mouse", pt, USUAL, (700.0, 780.0)),
        ("chamada-com-mouse-min-es", es, SMALLEST, (400.0, 200.0)),
        ("chamada-com-mouse-larga", pt, Size::new(1600.0, 900.0), (900.0, 300.0)),
    ] {
        let view = CallView { sharing: Some(Some(false)), ..call(t, &snapshot, &[]) }.view();
        let mut screen = simulate(view, size);
        let at = iced::Point::new(at.0, at.1);
        screen.point_at(at);
        let _ =
            screen.simulate([iced::Event::Mouse(iced::mouse::Event::CursorMoved { position: at })]);
        let _ = std::fs::remove_file(folder.join(format!("{name}-wgpu.png")));
        let shot = screen.snapshot(&theme::new(Tone::Dark)).unwrap();
        assert!(shot.matches_image(folder.join(name)).unwrap());
    }
}

/// Mesmo quando tudo cai em meio ponto, o ícone fica no meio do botão, e o fundo o ocupa inteiro.
#[test]
fn icons_sit_in_the_middle_of_their_buttons() {
    use super::hubs::tool;
    for (size, offset) in [(40.0_f32, 10.25_f32), (40.0, 10.0), (40.0, 10.5), (40.0, 10.75)] {
        let add = tool(super::icons::Icon::Plus, theme::Kind::Quiet).width(size).height(size);
        let add = add.on_press(Message::Never);
        let view = super::frame::settled(iced::widget::container(add).padding(offset));
        let mut screen = simulate(view, Size::new(100.0, 100.0));
        screen.point_at((30.0, 30.0));
        let at = iced::mouse::Event::CursorMoved { position: (30.0, 30.0).into() };
        let _ = screen.simulate([iced::Event::Mouse(at)]);
        let picture = shot(&mut screen);
        let row = picture.height() * 30 / 100;
        let line: Vec<u8> = (0..picture.width()).map(|x| picture.get_pixel(x, row).0[0]).collect();
        let ends = |above: u8| {
            let first = line.iter().position(|it| *it > above).unwrap();
            (first, line.iter().rposition(|it| *it > above).unwrap() + 1)
        };
        let (fill, icon) = (ends(line[0] + 12), ends(150));
        #[allow(clippy::cast_sign_loss, clippy::cast_possible_truncation)]
        let whole = (size * 2.0) as usize;
        assert_eq!(fill.1 - fill.0, whole, "o fundo em {offset}: {fill:?}");
        let (left, right) = (icon.0 - fill.0, fill.1 - icon.1);
        assert!(left.abs_diff(right) <= 1, "em {offset}: {left} à esquerda, {right} à direita");
    }
}

/// O gato do topo não anda nem muda de tamanho entre o início e um servidor.
#[test]
fn the_cat_on_top_never_moves() {
    let t = Language::PortugueseBrazil.texts();
    let (servers, hubs) = hub(nekoyobu_hub::Role::Owner);
    let start = pixels(Home { servers: &servers, hubs: &hubs, ..home(t) }.view(), USUAL);
    let inside = pixels(hub_view(t, &servers, &hubs).view(HubPage::Talk(0)), USUAL);
    let scale = start.width() / 1280;
    let cat = |x: u32, y: u32| (x, y, start.get_pixel(x, y), inside.get_pixel(x, y));
    let area = (16 * scale..51 * scale).flat_map(|x| (4 * scale..48 * scale).map(move |y| (x, y)));
    let mut drawn = 0;
    for (x, y, one, other) in area.map(|(x, y)| cat(x, y)) {
        let away = one.0.iter().zip(other.0).map(|(a, b)| a.abs_diff(b)).max();
        assert!(away.unwrap() <= 2, "em {x}, {y}: {one:?} e {other:?}");
        drawn += u32::from(one.0[0] > 200);
    }
    assert!(drawn > 200, "o gato sumiu");
    // Ao lado dele, no início, o nome inteiro, que já ficou espremido até virar um traço.
    let bright = |x: u32| (10 * scale..44 * scale).any(|y| start.get_pixel(x, y).0[1] > 120);
    let name = (54 * scale..150 * scale).filter(|x| bright(*x)).count() as u32;
    assert!(name > 50 * scale, "{name}");
}

/// O total de pessoas online fica no alto do início, e some quando não se sabe.
#[test]
fn the_start_shows_how_many_are_online() {
    for language in Language::ALL {
        let t = language.texts();
        let words = (t.hub.online)("12");
        for size in [SMALLEST, USUAL] {
            let mut screen = simulate(home(t).view(), size);
            let at = screen.find(words.as_str()).unwrap().visible_bounds().unwrap();
            assert!(at.y < 50.0 && at.x < 340.0, "{at:?}");
            let mut screen = simulate(Home { online: None, ..home(t) }.view(), size);
            assert!(screen.find(words.as_str()).is_err());
        }
    }
}

/// Segurar alguém de um canal de voz e soltar em outro o leva, só para quem pode.
#[test]
fn people_are_dragged_between_voice_channels() {
    use iced::mouse::{Button, Event::*};
    let t = Language::PortugueseBrazil.texts();
    let (down, up) = (Some(ButtonPressed(Button::Left)), Some(ButtonReleased(Button::Left)));
    let right = Some(ButtonPressed(Button::Right));
    let leo = PublicKey([2; 32]);
    for (role, running, moves) in [
        (nekoyobu_hub::Role::Owner, "0.15.2", true),
        (nekoyobu_hub::Role::Owner, "0.14.2", false),
        (nekoyobu_hub::Role::Member, "0.15.2", false),
    ] {
        let (servers, mut hubs) = hub(role);
        hubs.lives[0].state.running = running.into();
        for voice in &mut hubs.lives[0].state.voices {
            voice.allowed = vec![leo, PublicKey([1; 32])];
        }
        let view = || hub_view(t, &servers, &hubs).view(HubPage::Talk(0));
        let mut screen = simulate(view(), USUAL);
        let mut place = |name: &str| {
            let bounds = screen.find(name).unwrap().visible_bounds().unwrap();
            (bounds.center_x(), bounds.center_y())
        };
        // “voz” com Gabriel e Leo, e “jogos”, vazio, embaixo.
        let from = (place("voz").0 + 20.0, place("voz").1 + 62.0);
        let to = (from.0, from.1 + 36.0);
        let sent = play(view(), &[(from.0, from.1, down), (to.0, to.1, None), (to.0, to.1, up)]);
        let is_carried =
            matches!(sent[..], [Message::Hub(HubMessage::Carry(0, who, 2))] if who == leo);
        assert_eq!(is_carried, moves, "{role:?} {running} {sent:?}");
        // Sem arrastar, continua abrindo o perfil.
        let sent = play(view(), &[(from.0, from.1, down), (from.0, from.1, up)]);
        assert!(
            matches!(sent[..], [Message::Profile(ProfileMessage::Open(who))] if who == leo),
            "{sent:?}"
        );
        // Solto no mesmo canal, nada muda.
        let near = (from.0 + 20.0, from.1 - 20.0);
        let sent =
            play(view(), &[(from.0, from.1, down), (near.0, near.1, None), (near.0, near.1, up)]);
        assert!(sent.is_empty(), "{sent:?}");
        let sent = play(view(), &[(from.0, from.1, right)]);
        assert!(
            matches!(sent[..], [Message::Menu(Some(Menu { target: Target::Member(0, who), .. }))]
                if who == leo),
            "{sent:?}"
        );
        // Quem pode, mas está em um servidor antigo, fica sabendo o que falta.
        let options = hub_view(t, &servers, &hubs).member_options(0, leo);
        let is_there = |it: &&Item<'_>| matches!(it, Item::More(_, Target::Carry(0, _)));
        assert_eq!(options.iter().any(|it| is_there(&it)), moves);
        let is_old =
            |it: &Item<'_>| matches!(it, Item::Action(_, Message::Hub(HubMessage::TooOld)));
        let can = role == nekoyobu_hub::Role::Owner;
        assert_eq!(options.iter().any(is_old), can && !moves);
    }
}

/// No botão direito sobre um membro, só quem cuida do servidor pode calar e banir, e nunca a quem
/// manda tanto quanto ele.
#[test]
fn members_have_options_for_who_runs_the_server() {
    use nekoyobu_hub::Role;
    let t = Language::PortugueseBrazil.texts();
    let [gabriel, leo, bia] = [1, 2, 3].map(|key| PublicKey([key; 32]));
    let labels = |role, who| -> Vec<String> {
        let (servers, mut hubs) = hub(role);
        hubs.lives[0].state.running = "0.15.2".into();
        let items = hub_view(t, &servers, &hubs).member_options(0, who);
        let name = |item| match item {
            Item::Action(label, _) | Item::Danger(label, _) => Some(label.to_owned()),
            _ => None,
        };
        items.into_iter().filter_map(name).collect()
    };
    // Leo está em um canal de voz, e Bia não.
    assert_eq!(labels(Role::Owner, leo), [t.hub.hush_here, t.hub.hush_all, t.hub.ban_here]);
    assert_eq!(labels(Role::Owner, bia), [t.hub.hush_all, t.hub.ban_here]);
    assert_eq!(labels(Role::Admin, bia), [t.hub.hush_all, t.hub.ban_here]);
    assert!(labels(Role::Admin, leo).is_empty(), "outro administrador");
    assert!(labels(Role::Owner, gabriel).is_empty(), "eu mesmo");
    assert!(labels(Role::Member, bia).is_empty());
    let (servers, hubs) = hub(Role::Owner);
    let view = || hub_view(t, &servers, &hubs).view(HubPage::Talk(0));
    let mut screen = simulate(view(), USUAL);
    let at = screen.find(t.hub.admin).unwrap().visible_bounds().unwrap().center();
    let right = Some(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Right));
    let sent = play(view(), &[(at.x, at.y, right)]);
    assert!(
        matches!(sent[..], [Message::Menu(Some(Menu { target: Target::Member(0, who), .. }))]
            if who == leo),
        "{sent:?}"
    );
    let dialog = hub_view(t, &servers, &hubs).dialog(HubDialog::Ban(0, leo), None);
    let sent = click(dialog, USUAL, t.hub.ban_here);
    assert!(matches!(sent[..], [Message::Hub(HubMessage::BanFrom(0, who))] if who == leo));
}

/// Na lista de um canal de voz, quem não ouve nada mostra os dois símbolos, e o botão de minimizar
/// não fica em cima de ninguém.
#[test]
fn minimizing_never_covers_anyone() {
    let t = Language::PortugueseBrazil.texts();
    for count in [2, 4, 9] {
        let people = room(count);
        for size in [USUAL, SMALLEST, Size::new(1000.0, 900.0)] {
            let view = || CallView { ..call(t, &people, &[]) }.view();
            let mut screen = simulate(view(), size);
            let names = people.people.iter().map(|person| person.name.clone());
            // O cartão vai além do nome: a margem dele até a borda cobre isso.
            for name in names {
                let Ok(found) = screen.find(name.as_str()) else { continue };
                assert!(found.bounds().x < size.width - 44.0, "{count} {size:?} {name}");
            }
            // No canto de cima da direita do palco, e só com o mouse na chamada.
            let at = (size.width - 10.0 - 6.0 - 16.0, 52.0 + 6.0 + 16.0);
            let press = Some(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left));
            let lift = Some(iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left));
            let mut screen = simulate(view(), size);
            screen.point_at(iced::Point::new(at.0, at.1));
            let _ = screen.simulate([press, lift].into_iter().flatten().map(iced::Event::Mouse));
            let sent: Vec<_> = screen.into_messages().collect();
            assert!(
                matches!(sent[..], [Message::PlaceCall(CallPlace::Small)]),
                "{size:?} {sent:?}"
            );
        }
    }
}

/// Só quem escreveu muda, e apagar pergunta antes.
#[test]
fn messages_can_be_changed_and_deleted_with_care() {
    use nekoyobu_hub::{Edit, Role};
    let t = Language::PortugueseBrazil.texts();
    let (servers, mut hubs) = hub(Role::Owner);
    hubs.page = Some(HubPage::Talk(0));
    hubs.lives[0].state.running = "0.15.3".into();
    let edit = |text: &str| Edit { at: 1_790_000_400_000, text: text.into(), signature: "".into() };
    let mine = |hubs: &mut Hubs| {
        let pages = &mut hubs.lives[0].state.pages;
        pages.values_mut().find_map(|it| it.all.iter_mut().find(|it| it.id == 2)).unwrap().edit =
            Some(edit("Domingo às nove"));
        hubs.lives[0].state.version += 1;
        hubs.lives[0].arrange(Some(PublicKey([1; 32])));
    };
    mine(&mut hubs);
    hubs.lives[0].state.edits = Some((2, vec![edit("Domingo às nove")]));
    let view = || hub_view(t, &servers, &hubs).view(HubPage::Talk(0));
    let mut screen = simulate(view(), USUAL);
    assert!(
        screen.find("Domingo às nove").is_ok()
            && screen.find("Boa! Sábado às nove, então?").is_err()
    );
    let edited = format!("({})", t.hub.edited);
    let sent = click(view(), USUAL, &edited);
    assert!(matches!(sent[..], [Message::Hub(HubMessage::ShowEdits(2))]), "{sent:?}");
    let dialog = || hub_view(t, &servers, &hubs).dialog(HubDialog::Edits(2), None);
    let mut screen = simulate(dialog(), USUAL);
    for words in ["Boa! Sábado às nove, então?", "Domingo às nove"] {
        assert!(screen.find(words).is_ok(), "{words}");
    }
    let dialog = hub_view(t, &servers, &hubs).dialog(HubDialog::Delete(2), None);
    let sent = click(dialog, USUAL, t.hub.delete);
    assert!(matches!(sent[..], [Message::Hub(HubMessage::Delete(2))]), "{sent:?}");
}

/// Compartilhando, o botão abre as opções acima dele. Sem compartilhar, vai direto à tela.
#[test]
fn sharing_opens_its_options_above_the_button() {
    let snapshot = room(2);
    for t in Language::ALL.map(Language::texts) {
        let live = |share_menu| {
            CallView { sharing: Some(Some(false)), share_menu, ..call(t, &snapshot, &[]) }.view()
        };
        let sent = click(live(false), USUAL, t.share.sharing);
        assert!(matches!(sent[..], [Message::ShareMenu]), "{sent:?}");
        let sent = click(call(t, &snapshot, &[]).view(), USUAL, t.share.button);
        assert!(matches!(sent[..], [Message::Share(ShareMessage::Open)]), "{sent:?}");
        for size in [SMALLEST, USUAL] {
            let sent = click(live(true), size, t.share.change);
            assert!(matches!(sent[..], [Message::Share(ShareMessage::Open)]), "{sent:?}");
            let sent = click(live(true), size, t.share.stop);
            assert!(matches!(sent[..], [Message::Share(ShareMessage::Stop)]), "{sent:?}");
        }
        let mut screen = simulate(live(true), USUAL);
        let mut place = |label: &str| screen.find(label).unwrap().visible_bounds().unwrap();
        let (button, stop) = (place(t.share.sharing), place(t.share.stop));
        assert!(stop.y + stop.height < button.y - 10.0 && (stop.x - button.x).abs() < 60.0);
    }
}

/// Quem eu silenciei fica com o contorno laranja, falando ou mudo, e na lista do servidor também.
#[test]
fn whom_i_silenced_looks_different() {
    use super::stage::{Status, voice_of};
    use super::theme::Voice;
    let (speaking, silenced) = ([PeerId(1)], [PeerId(1)]);
    let leo = person(PeerId(1), "Leo");
    let muted = Person { mic_muted: true, ..leo.clone() };
    let mine = Heard { speaking: &speaking, silenced: &silenced };
    let others = Heard { speaking: &speaking, silenced: &[] };
    assert_eq!([voice_of(&leo, mine), voice_of(&muted, mine)], [Voice::Silenced; 2]);
    assert_eq!([voice_of(&leo, others), voice_of(&muted, others)], [Voice::Speaking, Voice::Muted]);
    assert!(Status::of(&leo, mine).mic().is_some() && Status::of(&leo, others).mic().is_none());
    // Só sem microfone, e sem ouvir também: cores diferentes. O áudio reduzido, outra.
    let deaf = Person { deafened: true, reduced: 40, ..muted.clone() };
    let low = Person { reduced: 40, ..leo.clone() };
    let quiet = Heard { speaking: &[], silenced: &[] };
    assert_eq!([voice_of(&deaf, others), voice_of(&low, quiet)], [Voice::Deaf, Voice::Reduced]);
    assert!(Status::of(&low, quiet).cut().is_some() && Status::of(&deaf, quiet).cut().is_none());
    assert!(Status::of(&muted, quiet).mic().is_some() && Status::of(&deaf, quiet).mic().is_none());
}

/// A lista de amigos abre na tela do servidor, no lugar da de membros, em qualquer tamanho.
#[test]
fn friends_open_beside_a_server() {
    for t in Language::ALL.map(Language::texts) {
        let (servers, mut hubs) = hub(nekoyobu_hub::Role::Member);
        for size in [SMALLEST, USUAL] {
            hubs.friends = false;
            let view = |hubs: &Hubs| {
                let mut screen = simulate(hub_view(t, &servers, hubs).view(HubPage::Talk(0)), size);
                let id = format!("{}:", t.friends.your_id);
                let staff = format!("{} — 2", t.hub.staff);
                [id, staff].map(|it| screen.find(it.as_str()).is_ok())
            };
            assert_eq!(view(&hubs), [false, size == USUAL]);
            let sent = keyboard::sent_by(hub_view(t, &servers, &hubs).view(HubPage::Talk(0)), size);
            assert!(sent.iter().any(|it| matches!(it, Message::Hub(HubMessage::Friends))));
            hubs.friends = true;
            assert_eq!(view(&hubs), [true, false]);
        }
    }
}

/// A barra de volume segue o mouse, e a porcentagem volta a 100% com um clique.
#[test]
fn the_volume_bar_follows_the_mouse_and_resets() {
    use iced::mouse::{Button, Event::*};
    let (down, up) = (Some(ButtonPressed(Button::Left)), Some(ButtonReleased(Button::Left)));
    let bar = || {
        let bar = super::widgets::volume("Volume de Leo", 150, 200, |now| {
            Message::PersonVolume(PeerId(1), now)
        });
        iced::widget::container(bar).width(260).into()
    };
    let volumes = |sent: &[Message]| -> Vec<u16> {
        let read = |it: &Message| match it {
            Message::PersonVolume(_, now) => Some(*now),
            Message::Settle(it) => match &**it {
                Message::PersonVolume(_, now) => Some(*now),
                _ => None,
            },
            _ => None,
        };
        sent.iter().filter_map(read).collect()
    };
    let sent = play(bar(), &[(65.0, 40.0, down), (195.0, 40.0, None), (260.0, 90.0, up)]);
    assert_eq!(volumes(&sent)[0], 50, "{sent:?}");
    assert!(volumes(&sent).contains(&150) || volumes(&sent).last() == Some(&200), "{sent:?}");
    assert!(matches!(sent.last(), Some(Message::Persist)), "{sent:?}");
    let sent = play(bar(), &[(230.0, 12.0, down), (230.0, 12.0, up)]);
    assert!(matches!(sent[..], [Message::Settle(_)]) && volumes(&sent) == [100], "{sent:?}");
}

/// Muita gente assistindo, na menor janela, não empurra o nome da transmissão para fora.
#[test]
fn who_watches_leaves_room_for_the_name() {
    let t = Language::PortugueseBrazil.texts();
    let some = room(9);
    let mut shown = tiles();
    shown[0].watchers = (1..9).map(|id| Some(PeerId(id))).chain([None]).collect();
    let quality = "1440p · 60 FPS";
    for size in [USUAL, SMALLEST] {
        let view = CallView { tiles: &shown, sharing: Some(Some(false)), ..call(t, &some, &[]) };
        let mut screen = simulate(view.view(), size);
        let title = screen.find((t.share.their_screen)("Leo").as_str()).unwrap();
        let seen = title.visible_bounds().unwrap();
        assert!(seen.width >= title.bounds().width - 0.5, "{size:?}: {seen:?}");
        let more = if size == USUAL { "+5" } else { "+7" };
        assert!(screen.find(more).is_ok(), "{size:?}");
        assert!(screen.find(quality).is_ok(), "a dos outros continua");
    }
}

/// Clicar em alguém da chamada, ou no nome em cima das opções, abre o perfil.
#[test]
fn a_click_on_someone_opens_the_profile() {
    let t = Language::PortugueseBrazil.texts();
    let snapshot = room(2);
    let tiles = &tiles()[..1];
    let who =
        |sent: &[Message]| matches!(sent, [Message::Stage(StageMessage::Who(Some(PeerId(0))))]);
    let sent = click(call(t, &snapshot, &[]).view(), USUAL, "Leo");
    assert!(who(&sent), "{sent:?}");
    // Na faixa embaixo de uma transmissão também.
    let sent = click(CallView { tiles, ..call(t, &snapshot, &[]) }.view(), USUAL, "Leo");
    assert!(who(&sent), "{sent:?}");
    let mut snapshot = room(2);
    snapshot.people[0].identity = Some(PublicKey([8; 32]));
    let menu = Some(Menu { target: Target::Person(PeerId(0)), at: Some((600.0, 300.0).into()) });
    let view = || CallView { menu: menu.map(|it| (it, false)), ..call(t, &snapshot, &[]) }.view();
    let mut sent = keyboard::sent_by(view(), USUAL);
    let mut chosen = sent.drain(..).filter_map(|it| match it {
        Message::Chosen(message) => Some(*message),
        _ => None,
    });
    assert!(chosen.any(|it| matches!(it, Message::Profile(ProfileMessage::Open(_)))));
    let sent = click(view(), USUAL, t.room.silence);
    let [Message::Chosen(message)] = &sent[..] else { panic!("{sent:?}") };
    assert!(matches!(**message, Message::Silence(PeerId(0), true)));
}

/// Quem entra em um servidor vê um campo só. O código de dono aparece para quem hospeda.
#[test]
fn joining_a_server_asks_for_one_thing() {
    for language in Language::ALL {
        let t = language.texts();
        let servers = Vec::new();
        let mut hubs = Hubs::default();
        let view = |hubs: &Hubs, label: &str| {
            let dialog = hub_view(t, &servers, hubs).dialog(HubDialog::Enter, None);
            simulate(dialog, SMALLEST).find(label).is_ok()
        };
        assert!(view(&hubs, t.hub.i_host) && !view(&hubs, t.hub.code));
        hubs.asks_code = true;
        assert!(view(&hubs, t.hub.code));
    }
}

/// Como `photos`, com um canal na mão.
#[test]
#[ignore = "grava imagens em target/telas"]
fn photo_of_a_channel_in_hand() {
    use iced::mouse::{Button, Event::*};
    let t = Language::PortugueseBrazil.texts();
    let (servers, mut hubs) = hub(nekoyobu_hub::Role::Owner);
    hubs.lives[0].state.approval = Some(true);
    hubs.arranging = Some(0);
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/telas");
    for (name, from, down) in [("canal-na-mao", "# geral", 62.0), ("voz-na-mao", "voz", 120.0)] {
        let mut screen = simulate(hub_view(t, &servers, &hubs).view(HubPage::Talk(0)), USUAL);
        let mut at = screen.find(from).unwrap().visible_bounds().unwrap().center();
        screen.point_at(at);
        let _ = screen.simulate([iced::Event::Mouse(ButtonPressed(Button::Left))]);
        at.y += down;
        screen.point_at(at);
        let _ = screen.simulate([iced::Event::Mouse(CursorMoved { position: at })]);
        let _ = std::fs::remove_file(folder.join(format!("{name}-wgpu.png")));
        let shot = screen.snapshot(&theme::new(Tone::Dark)).unwrap();
        assert!(shot.matches_image(folder.join(name)).unwrap());
    }
}

/// A chave de aprovar sozinho só aparece para a administração.
#[test]
fn only_who_runs_the_server_opens_the_door() {
    let t = Language::PortugueseBrazil.texts();
    for (role, shows) in [(nekoyobu_hub::Role::Owner, true), (nekoyobu_hub::Role::Member, false)] {
        let (servers, mut hubs) = hub(role);
        hubs.lives[0].state.approval = Some(true);
        let view = || hub_view(t, &servers, &hubs).view(HubPage::Manage(0));
        let size = Size::new(1280.0, 1400.0);
        assert_eq!(simulate(view(), size).find(t.hub.open_door).is_ok(), shows);
        if shows {
            let sent = keyboard::sent_by(view(), size);
            let is_it = |it: &Message| matches!(it, Message::Hub(HubMessage::Approval(false)));
            assert!(sent.iter().any(is_it), "{sent:?}");
        }
    }
}

/// Na tela inicial, canal vazio não aparece, e a pessoa pode ver só os amigos.
#[test]
fn voices_show_only_who_the_person_wants() {
    let t = Language::PortugueseBrazil.texts();
    let (servers, mut hubs) = hub(nekoyobu_hub::Role::Owner);
    let has = |hubs: &Hubs, only_friends, me, name: &str| {
        let view = Home { servers: &servers, hubs, only_friends, me, ..home(t) }.list();
        simulate(view, USUAL).find(name).is_ok()
    };
    let (ana, me) = (Some(PublicKey([9; 32])), Some(PublicKey([1; 32])));
    assert!(has(&hubs, false, me, "Leo") && has(&hubs, true, me, "Leo"), "é amigo");
    assert!(!has(&hubs, false, me, "jogos"), "vazio");
    // Com um amigo no canal, quem está com ele também aparece.
    let state = &mut hubs.lives[0].state;
    state.members[2].online = true;
    state.members[2].key.0[31] = 77;
    let bia = state.members[2].key;
    state.voices[0].people.push(bia);
    assert!(has(&hubs, true, ana, "Leo") && has(&hubs, true, ana, "Bia Fernandes"));
    // Uma lista em que ninguém é amigo.
    for member in &mut hubs.lives[0].state.members {
        member.key.0[31] = 77;
    }
    for voice in &mut hubs.lives[0].state.voices {
        voice.people.iter_mut().for_each(|key| key.0[31] = 77);
    }
    assert!(has(&hubs, false, ana, "Leo") && has(&hubs, false, ana, "voz"));
    assert!(!has(&hubs, true, ana, "Leo") && !has(&hubs, true, ana, "voz"));
}

/// Clicar em um amigo abre a conversa no meio da tela, e o ícone ao lado, no lugar da lista. Com o
/// teclado também.
#[test]
fn friends_open_a_talk_in_the_middle_or_beside() {
    let t = Language::PortugueseBrazil.texts();
    let circle = circle();
    let leo = PublicKey([1; 32]);
    let view = || Home { friends: friends(t, &circle), ..home(t) }.view();
    let sent = keyboard::sent_by(view(), USUAL);
    let opens =
        |it: &Message| matches!(it, Message::Friends(FriendsMessage::Expand(key)) if *key == leo);
    let talks =
        |it: &Message| matches!(it, Message::Friends(FriendsMessage::Open(key)) if *key == leo);
    assert!(sent.iter().any(opens) && sent.iter().any(talks), "{sent:?}");
    let sent = click(view(), USUAL, "Leo");
    assert!(matches!(&sent[..], [one] if opens(one)), "{sent:?}");
}

/// No servidor, o nome abre o perfil: na conversa, entre os membros e no canal de voz.
#[test]
fn names_in_a_server_open_the_profile() {
    let t = Language::PortugueseBrazil.texts();
    let (servers, hubs) = hub(nekoyobu_hub::Role::Member);
    let mut screen = simulate(hub_view(t, &servers, &hubs).view(HubPage::Talk(0)), USUAL);
    screen.click("Bia Fernandes").unwrap();
    let sent: Vec<_> = screen.into_messages().collect();
    let bia = PublicKey([3; 32]);
    assert!(
        matches!(sent[..], [Message::Profile(ProfileMessage::Open(key))] if key == bia),
        "{sent:?}"
    );
}

/// Do perfil dá para escrever a qualquer pessoa, menos a quem bloqueei.
/// Alguém que não conheço.
fn stranger(t: &'static Texts, is_bot: bool) -> Profile<'static> {
    Profile {
        t,
        key: PublicKey([2; 32]),
        name: "Bia".into(),
        index: 2,
        photo: None,
        banner: None,
        effect: None,
        is_me: false,
        is_bot,
        screen: None,
        mood: None,
        phrase: None,
        playing: None,
        listening: None,
        places: Vec::new(),
        bond: None,
        has_friends: true,
        is_blocked: false,
        copied: None,
    }
}

#[test]
fn anyone_can_be_written_to_from_the_profile() {
    for language in Language::ALL {
        let t = language.texts();
        let profile = |bond, is_blocked| Profile { bond, is_blocked, ..stranger(t, false) };
        for bond in [None, Some(Bond::Friends), Some(Bond::Asked), Some(Bond::Wants)] {
            let sent = click(profile(bond, false).view(), USUAL, t.hub.open_chat);
            assert!(matches!(sent[..], [Message::Profile(ProfileMessage::Talk)]), "{sent:?}");
        }
        let mut screen = simulate(profile(None, true).view(), USUAL);
        assert!(screen.find(t.hub.open_chat).is_err());
    }
}

/// O quadro toma os cliques: dentro dele nada fecha, e fora dele, só ele.
#[test]
fn a_dialog_closes_only_from_outside() {
    use iced::mouse::{Button, Event};
    let press = |at: (f32, f32)| {
        let card = super::widgets::card(iced::widget::text("oi")).width(300);
        let dialog = super::dialog::over(None, card, Some(Message::Never));
        let mut screen = simulate(iced::widget::stack![home_now(), dialog].into(), USUAL);
        screen.point_at(iced::Point::new(at.0, at.1));
        let _ = screen.simulate([
            iced::Event::Mouse(Event::ButtonPressed(Button::Left)),
            iced::Event::Mouse(Event::ButtonReleased(Button::Left)),
        ]);
        screen.into_messages().collect::<Vec<_>>()
    };
    assert!(press((640.0, 400.0)).is_empty());
    // Por cima do botão de criar uma sala, que fica atrás.
    assert!(matches!(press((841.0, 141.0))[..], [Message::Never]));
}

/// Com animação, quem fecha vê o quadro sumir, e só então o programa fica sabendo.
#[test]
#[ignore = "liga a animação no programa inteiro: rodar sozinho"]
fn a_dialog_goes_away_before_it_closes() {
    use iced::keyboard::{self, Key, key};
    use iced::mouse::{Button, Event};
    super::motion::enable(true);
    let t = Language::PortugueseBrazil.texts();
    let press = |button| iced::Event::Mouse(Event::ButtonPressed(button));
    let release = |button| iced::Event::Mouse(Event::ButtonReleased(button));
    let escape = iced::Event::Keyboard(keyboard::Event::KeyPressed {
        key: Key::Named(key::Named::Escape),
        modified_key: Key::Named(key::Named::Escape),
        physical_key: key::Physical::Code(key::Code::Escape),
        location: keyboard::Location::Standard,
        modifiers: keyboard::Modifiers::default(),
        text: None,
        repeat: false,
    });
    let inside = iced::Point::new(620.0, 400.0);
    for (at, events) in [
        (iced::Point::new(5.0, 5.0), vec![press(Button::Left), release(Button::Left)]),
        (inside, vec![escape]),
        (inside, vec![press(Button::Left), release(Button::Left)]),
    ] {
        let cancel = super::widgets::action(t.actions.cancel, Kind::Secondary, 400.0).height(200);
        let dialog =
            super::dialog::over(None, cancel.on_press(Message::Never), Some(Message::Never));
        let mut screen = simulate(dialog, USUAL);
        let draw = |screen: &mut iced_test::Simulator<'_, Message>| {
            let now = iced::window::Event::RedrawRequested(std::time::Instant::now());
            let _ = screen.simulate([iced::Event::Window(now)]);
        };
        std::thread::sleep(std::time::Duration::from_millis(220));
        draw(&mut screen);
        screen.point_at(at);
        let _ = screen.simulate(events);
        let start = std::time::Instant::now();
        // Um segundo clique, enquanto some, não vale nada.
        let _ = screen.simulate([press(Button::Left), release(Button::Left)]);
        while start.elapsed() < std::time::Duration::from_millis(260) {
            draw(&mut screen);
            std::thread::sleep(std::time::Duration::from_millis(8));
        }
        let sent: Vec<_> = screen.into_messages().collect();
        assert!(matches!(sent[..], [Message::Never]), "{sent:?}");
    }
    super::motion::enable(false);
}

fn home_now() -> Element<'static, Message> {
    home(Language::PortugueseBrazil.texts()).view()
}

/// Dois amigos com quem se falou, um deles com uma mensagem por ler.
fn talked() -> Circle {
    let mut all = circle();
    let words = [(1, "Bora jogar hoje?", 1), (2, "Vi o seu perfil novo, ficou ótimo", 0)];
    for (key, text, unread) in words {
        let live = all.lives.entry(PublicKey([key; 32])).or_default();
        live.talk.chat.lines.push(Line {
            author: Author::Peer(PeerId(1)),
            name: "Leo".into(),
            private: false,
            text: text.into(),
            time: None,
            since: Some(1_790_000_000 - u64::from(key) * 60),
            at: std::time::Instant::now(),
            files: Vec::new(),
            number: 1,
            preview: None,
            waits_for: None,
            seems_late: None,
        });
        live.talk.chat.unread = unread;
    }
    all
}

/// Só as conversas particulares, e a última mensagem de cada uma. Desfocadas, dá para abrir igual.
#[test]
fn recent_chats_are_only_the_private_ones() {
    let all = talked();
    for language in Language::ALL {
        let t = language.texts();
        let (servers, hubs) = hub(nekoyobu_hub::Role::Member);
        let now = 1_790_000_400;
        let view = |blurs| {
            let friends = friends(t, &all);
            Home { servers: &servers, hubs: &hubs, now, blurs, friends, ..home(t) }.view()
        };
        for words in [t.home.talks, "Leo: Bora jogar hoje?"] {
            assert!(simulate(view(false), USUAL).find(words).is_ok(), "{words}");
        }
        assert!(simulate(view(false), USUAL).find("Toca dos gatos · # geral").is_err());
        for blurs in [false, true] {
            let sent = click(view(blurs), USUAL, "Leo: Bora jogar hoje?");
            let opens = matches!(sent[..], [Message::Friends(FriendsMessage::Expand(_))]);
            assert!(opens, "{sent:?}");
        }
        assert!(simulate(home(t).view(), USUAL).find(t.home.talks).is_err(), "sem nada, some");
    }
}

/// A sala em que já estou não é novidade.
#[test]
fn my_own_room_is_not_news() {
    let t = Language::PortugueseBrazil.texts();
    let rooms = saved_rooms();
    let key = rooms[0].key.clone();
    let open: HashSet<String> = [key.clone()].into();
    let is_news = |here| {
        let view = Home { rooms: &rooms, open: &open, here, ..home(t) }.view();
        simulate(view, USUAL).find(t.home.room_open).is_ok()
    };
    assert!(is_news(None) && !is_news(Some(key.as_str())));
}

/// A chamada em que estou vem primeiro, com quem está nela, e um clique volta a ela.
#[test]
fn my_call_comes_first_among_what_is_happening() {
    let (servers, hubs) = hub(nekoyobu_hub::Role::Member);
    for language in Language::ALL {
        let t = language.texts();
        let view = |place| {
            let mini = Some(Mini { place, ..mini(false) });
            Home { mini, servers: &servers, hubs: &hubs, ..home(t) }.view()
        };
        let sent = click(view(Some((0, 1))), USUAL, t.hub.back_to_call);
        assert!(matches!(sent[..], [Message::PlaceCall(CallPlace::Large)]), "{sent:?}");
        // Em uma sala, os canais de voz com gente continuam depois dela. No canal em que estou, só
        // a lista da esquerda o mostra de novo.
        let order = |view| {
            let sent = keyboard::sent_by(view, Size::new(USUAL.width, 1400.0));
            let wanted = |it: &&Message| {
                matches!(it, Message::PlaceCall(_) | Message::Hub(HubMessage::JoinVoice(0, 1)))
            };
            let all: Vec<_> = sent.iter().filter(wanted).collect();
            let joins = all.iter().filter(|it| matches!(it, Message::Hub(_))).count();
            (joins, matches!(all.last(), Some(Message::Hub(_))))
        };
        assert_eq!(order(view(None)), (2, true));
        assert_eq!(order(view(Some((0, 1)))).0, 1);
        assert!(simulate(home(t).view(), USUAL).find(t.hub.back_to_call).is_err());
        assert!(simulate(view(Some((0, 1))), USUAL).find(t.home.quiet).is_err());
    }
}

/// Os fixados no alto, uma pasta aberta, uma fechada e o resto como sempre.
fn sorted_friends<'a>(t: &'static Texts, circle: &'a Circle) -> FriendsView<'a> {
    static SORTED: LazyLock<(Vec<Friend>, Vec<Folder>)> = LazyLock::new(|| {
        let mut all =
            friends(Language::English.texts(), Box::leak(Box::default())).friends.to_vec();
        all[1].pinned = true;
        all[0].folder = "Time do CS".into();
        all[2].folder = "Trabalho".into();
        let folder = |name: &str, folded| Folder { name: name.into(), folded };
        (all, vec![folder("Time do CS", false), folder("Trabalho", true)])
    });
    FriendsView { friends: &SORTED.0, folders: &SORTED.1, ..friends(t, circle) }
}

#[test]
fn friends_are_kept_in_folders_and_pinned_on_top() {
    let all = circle();
    let size = Size::new(300.0, 1200.0);
    for language in Language::ALL {
        let t = language.texts();
        let view = || sorted_friends(t, &all).view();
        let place = |words: &str| {
            let found = simulate(view(), size).find(words);
            found.map(|it| it.visible_bounds().unwrap().y)
        };
        // Um fixado vem antes das pastas, e uma pasta, antes de quem não está em nenhuma.
        let (pinned, folder) = (place("Bia Fernandes").unwrap(), place("Time do CS").unwrap());
        let (inside, loose) =
            (place("Leo").unwrap(), place(&super::widgets::shorten("Um nome comprido demais", 22)));
        assert!(pinned < folder && folder < inside);
        assert!(loose.is_ok_and(|loose| inside < loose));
        assert!(place("Garçom Anônimo").is_err(), "a pasta dele está fechada");
        let sent = click(view(), size, "Trabalho");
        assert!(matches!(sent[..], [Message::Friends(FriendsMessage::Fold(1))]), "{sent:?}");
    }
}

/// A foto de um amigo é a mesma na lista e em Conversas recentes.
#[test]
fn a_friend_shows_the_same_photo_everywhere() {
    let t = Language::PortugueseBrazil.texts();
    let mut all = circle();
    let leo = PublicKey([1; 32]);
    all.lives.get_mut(&leo).unwrap().peer = Some(PeerId(1));
    let view = friends(t, &all);
    let theirs = view.portraits.of(Some(PeerId(1))).map(Handle::id);
    assert!(theirs.is_some());
    assert_eq!(view.photo(Some(leo), all.lives.get(&leo)).map(Handle::id), theirs);
    assert!(view.photo(Some(leo), None).is_none());
}

/// Levar o perfil para outro computador, passo a passo, nos três idiomas.
#[test]
fn a_profile_leaves_and_arrives_by_the_buttons() {
    let (devices, sounds) = (choices(), Sounds::default());
    let tall = Size::new(1280.0, 1400.0);
    let saved = Carry::Saved { code: "K7QW-MRT4-XH2P-ZN8C".into(), copied: None, links: false };
    let opening = |code: &str| {
        let file = std::sync::Arc::default();
        Carry::Opening { file, code: code.into(), is_wrong: false }
    };
    for language in Language::ALL {
        let t = language.texts();
        let press = |carrying: &Carry, in_call, label: &str| {
            let page = preferences(t, Tab::Profile, &sounds, &devices);
            click(Preferences { carrying, in_call, ..page }.view(), tall, label)
        };
        let s = &t.settings;
        let sent = press(&Carry::Idle, false, s.carry_out);
        assert!(matches!(sent[..], [Message::Carry(CarryMessage::Export)]), "{sent:?}");
        let sent = press(&Carry::Idle, false, s.carry_in);
        assert!(matches!(sent[..], [Message::Carry(CarryMessage::Import)]), "{sent:?}");
        // Em uma chamada, ninguém troca de identidade.
        assert!(press(&Carry::Idle, true, s.carry_in).is_empty());
        assert!(press(&opening(""), false, s.carry_in).is_empty());
        let sent = press(&opening("K7QW"), false, s.carry_in);
        assert!(matches!(sent[..], [Message::Carry(CarryMessage::Open)]), "{sent:?}");
        let page =
            Preferences { carrying: &saved, ..preferences(t, Tab::Profile, &sounds, &devices) };
        assert!(simulate(page.view(), tall).find("K7QW-MRT4-XH2P-ZN8C").is_ok());
        // Vincular pede um nome antes. Só o principal vincula, copia a conta e desvincula.
        let sent = press(&Carry::Idle, false, s.link);
        assert!(matches!(sent[..], [Message::Carry(CarryMessage::Link)]), "{sent:?}");
        assert!(press(&Carry::Naming(" ".into()), false, s.link).is_empty());
        let sent = press(&Carry::Naming("Notebook".into()), false, s.link);
        assert!(matches!(sent[..], [Message::Carry(CarryMessage::Make)]), "{sent:?}");
        for is_main in [true, false] {
            let computers = computers(is_main);
            let page = preferences(t, Tab::Profile, &sounds, &devices);
            let page = Preferences { computers: &computers, ..page };
            for label in [s.unlink, s.link, s.carry_out] {
                assert_eq!(simulate(page.view(), tall).find(label).is_ok(), is_main, "{label}");
            }
            if is_main {
                let sent = click(page.view(), tall, s.unlink);
                let asks = matches!(sent[..], [Message::Carry(CarryMessage::AskUnlink(Some(_)))]);
                assert!(asks, "{sent:?}");
            }
        }
    }
}

/// Dois computadores na conta, vistos do principal ou do outro.
fn computers(is_main: bool) -> crate::app::Computers {
    let one = |key: u8, name: &str, is_here| {
        let (since, name) = (1_790_000_000, name.to_owned());
        let computer = nekoyobu_storage::Computer { key: String::new(), name, since };
        (PublicKey([key; 32]), computer, is_here)
    };
    let all = vec![one(1, "GABRIEL-PC", is_main), one(2, "Notebook da sala", !is_main)];
    crate::app::Computers { all, is_main }
}

/// O que a rede precisa está à mão nas preferências, na menor janela.
#[test]
fn network_checks_are_reachable() {
    let devices = choices();
    let sounds = Sounds::default();
    for language in Language::ALL {
        let t = language.texts();
        for (firewall, label) in [
            (Firewall::Blocked, t.settings.firewall_open),
            (Firewall::Unasked, t.settings.firewall_allow),
        ] {
            let page = || Preferences {
                devices: Lobby { firewall, ..lobby(t, &devices) },
                ..preferences(t, Tab::Connection, &sounds, &devices)
            };
            let tall = Size::new(SMALLEST.width, 700.0);
            let sent = click(page().view(), tall, t.settings.check);
            assert!(matches!(sent[..], [Message::CheckNat]), "{sent:?}");
            if cfg!(windows) {
                let sent = click(page().view(), tall, label);
                assert!(matches!(sent[..], [Message::AllowFirewall]), "{sent:?}");
            }
        }
    }
}

/// Uma sala com gente chama para entrar, e quem está em uma chama os amigos.
#[test]
fn open_rooms_and_friends_are_one_click_away() {
    let mut saved = saved_rooms();
    saved[1].key = "aberta".into();
    let open = HashSet::from(["aberta".to_owned()]);
    let all = circle();
    for language in Language::ALL {
        let t = language.texts();
        let tall = Size::new(1280.0, 900.0);
        // Com um convite vazio, o outro “Entrar” está apagado.
        let view = Home { invite: "", rooms: &saved[1..2], open: &open, ..home(t) }.view();
        let mut sent = keyboard::sent_by(view, tall);
        sent.retain(|it| matches!(it, Message::Reopen(0)));
        assert_eq!(sent.len(), 2, "na lista, e no que está acontecendo agora");
        let friends = FriendsView { can_invite: true, ..friends(t, &all) };
        let mut keyboard = keyboard::sent_by(Home { friends, ..home(t) }.view(), tall);
        keyboard.retain(|it| matches!(it, Message::Friends(FriendsMessage::Invite(_))));
        // Os dois que estão online, e só eles.
        assert_eq!(keyboard.len(), 2);
    }
}

/// Os termos e a denúncia se resolvem na menor janela, nos três idiomas.
#[test]
fn safety_dialogs_are_reachable() {
    use super::safety::SafetyMessage as Said;
    let (log, about) = threat();
    let draft = safety::Draft { log, about, blocks: true };
    for language in Language::ALL {
        let t = language.texts();
        for size in [SMALLEST, USUAL] {
            let sent = click(safety::terms(t, true), size, t.safety.accept);
            assert!(matches!(sent[..], [Message::Safety(Said::AcceptTerms)]), "{sent:?}");
            let sent = click(safety::terms(t, true), size, t.safety.leave);
            assert!(matches!(sent[..], [Message::Safety(Said::RefuseTerms)]), "{sent:?}");
            let sent = click(safety::report(t, &draft, None), size, t.safety.report_save);
            assert!(matches!(sent[..], [Message::Safety(Said::Save)]), "{sent:?}");
            let sent = click(safety::report(t, &draft, None), size, t.actions.cancel);
            assert!(matches!(sent[..], [Message::Safety(Said::Cancel)]), "{sent:?}");
        }
    }
}

/// Uma mensagem de Leo com texto e três imagens, e uma minha com quatro, que Bia ainda recebe.
fn groups_chat() -> (Chat, Vec<Transfer>) {
    let (mut chat, _) = files_chat();
    let model = chat.lines[0].clone();
    let mut transfers = Vec::new();
    let mut message = |owner: Option<PeerId>, first: u32, count: u32, words: &str| {
        let mut line = model.clone();
        line.author = owner.map_or(Author::Me(first), Author::Peer);
        words.clone_into(&mut line.text);
        line.files = (first..first + count)
            .map(|number| {
                let id = FileId { owner, number };
                let size = [(480, 270), (300, 400), (400, 300)][number as usize % 3];
                let is_late = owner.is_some() && number == first + 2;
                let shown = Picture::Ready(picture(size), size);
                let picture = Some(if is_late { Picture::Waiting } else { shown });
                for (peer, done) in owner.map_or(vec![(0, 100), (1, 60)], |it| vec![(it.0, 40)]) {
                    let is_kept = done == 100 || (owner.is_some() && !is_late);
                    let state = if is_kept { TransferState::Kept } else { TransferState::Running };
                    let (peer, partial, path) = (PeerId(peer), None, None);
                    transfers.push(Transfer { id, peer, done, state, partial, path });
                }
                FileCard { id, size: 100, picture, ..model.files[0].clone() }
            })
            .collect();
        line
    };
    let lines = vec![
        message(Some(PeerId(0)), 10, 3, "olha os prints de ontem 😂"),
        message(None, 20, 4, ""),
    ];
    chat.lines = lines;
    (chat, transfers)
}

fn sketches(count: usize) -> Vec<Attachment> {
    let sizes = [(480, 270), (300, 900), (640, 640)];
    let one = |size| Attachment {
        path: "imagem.png".into(),
        name: "imagem.png".into(),
        size: 1_200,
        picture: Some(Picture::Ready(picture(size), size)),
    };
    sizes.into_iter().cycle().take(count).map(one).collect()
}

fn pings() -> &'static Pings {
    static PINGS: std::sync::OnceLock<Pings> = std::sync::OnceLock::new();
    PINGS.get_or_init(|| {
        let mut pings = Pings::default();
        let trips = [14, 0, 96, 231, 45, 8, 120, 33, 61, 1];
        let mut room = room(14);
        for (person, trip) in room.people.iter_mut().zip(trips.iter().cycle()) {
            person.round_trip = std::time::Duration::from_millis(*trip);
        }
        pings.follow(&room.people, std::time::Instant::now());
        pings
    })
}

fn doubted() -> &'static HashSet<PeerId> {
    static DOUBTED: std::sync::OnceLock<HashSet<PeerId>> = std::sync::OnceLock::new();
    DOUBTED.get_or_init(|| HashSet::from([PeerId(1)]))
}

fn shortcuts() -> &'static Shortcuts {
    static SHORTCUTS: std::sync::OnceLock<Shortcuts> = std::sync::OnceLock::new();
    SHORTCUTS.get_or_init(|| Shortcuts {
        push_to_talk: true,
        talk: Some("05".into()),
        toggle_mic: Some("ctrl+shift+4D".into()),
        toggle_deafen: None,
    })
}

fn audio() -> &'static Audio {
    static AUDIO: std::sync::OnceLock<Audio> = std::sync::OnceLock::new();
    AUDIO.get_or_init(|| {
        let mut audio = Audio::default();
        audio.set_volume_of("Leo", 160);
        audio
    })
}

fn video() -> &'static Video {
    static VIDEO: std::sync::OnceLock<Video> = std::sync::OnceLock::new();
    VIDEO.get_or_init(Video::default)
}

fn preferences<'a>(
    t: &'static Texts,
    tab: Tab,
    sounds: &'a Sounds,
    devices: &'a [DeviceChoice],
) -> Preferences<'a> {
    Preferences {
        servers: &[],
        hubs: no_hubs(),
        pin_form: None,
        has_pin: false,
        t,
        dark: true,
        tab,
        language: Language::Spanish,
        theme: ThemeChoice::Dark,
        nickname: "Gabriel",
        portraits: portraits(),
        bad_photo: false,
        sounds,
        shortcuts: shortcuts(),
        recording: None,
        robbed: None,
        nat: None,
        carrying: &Carry::Idle,
        devices: lobby(t, devices),
        video: video(),
        show_game: true,
        show_music: true,
        phrase: "",
        computers: Box::leak(Box::default()),
        overlay: None,
        cards: &[],
        auto_update: true,
        update: &Status::Latest,
        in_call: false,
        to_tray: Some(true),
        previews: true,
        only_friends: false,
        starts: false,
        code: Some("9BE7-N63F-9MHS"),
        code_copied: None,
        servers_test: None,
        safety: Safety { calls: Some(&[]), blocked: &[], friends: true, approval: true },
        show_level: true,
    }
}

/// Listras, para ver se a imagem cabe inteira.
fn picture((width, height): (u32, u32)) -> Handle {
    let pixels = (0..width * height).flat_map(|index| {
        let (x, y) = (index % width, index / width);
        let edge = x < 6 || y < 6 || x + 6 > width || y + 6 > height;
        if edge { [255, 56, 157, 255] } else { [30, (y * 200 / height) as u8 + 30, 140, 255] }
    });
    Handle::from_rgba(width, height, pixels.collect::<Vec<u8>>())
}

fn share_page(kinds: Kinds, selected: Option<SourceId>) -> Page {
    let source = |id, name: &str, size, process| Choosable {
        source: Source {
            id,
            name: name.to_owned(),
            size,
            hertz: 179,
            process,
            is_primary: id == SourceId::Monitor(1),
        },
        picture: (name != "Bloco de notas").then(|| picture((480, 480 * size.1 / size.0))),
    };
    let window = |id: isize, name: &str, size| {
        source(SourceId::Window(id), name, size, u32::try_from(id).ok())
    };
    let mut page = Page::new(SharedSound::Window, None);
    page.update(ShareMessage::Found(Found {
        sources: vec![
            source(SourceId::Monitor(1), "", (2560, 1440), None),
            source(SourceId::Monitor(2), "", (1920, 1080), None),
            window(3, "main.rs · Nekoyobu · Editor de código com nome comprido", (1920, 1040)),
            window(4, "Jogo de plataforma", (2560, 1440)),
            window(5, "Bloco de notas", (600, 900)),
            window(6, "Navegador", (900, 1200)),
        ],
        sound: true,
        programs: vec![(4, "Jogo de plataforma".into()), (6, "Navegador".into())],
        system_picks: false,
    }));
    page.update(ShareMessage::Kinds(kinds));
    if let Some(id) = selected {
        page.update(ShareMessage::Pick(id));
    }
    page
}

fn share<'a>(t: &'static Texts, page: &'a Page) -> Share<'a> {
    Share { t, page, video: video(), cards: &[], live: true, others: 4 }
}

const STREAM: Stream = Stream { size: (2560, 1440), fps: 60, has_sound: true };

/// As duas primeiras pessoas compartilham, e eu também.
fn screen_volume(owner: Owner) -> Option<u16> {
    (owner == Owner::Peer(PeerId(0))).then_some(80)
}

fn tiles() -> Vec<Tile> {
    let tile = |owner, name: &str, screen| Tile {
        owner,
        name: name.to_owned(),
        stream: STREAM,
        screen,
        picture: (owner == Owner::Me).then(|| picture((480, 270))),
        viewers: 0,
        watchers: Vec::new(),
        reduced: false,
        volume: screen_volume(owner),
        hushed: false,
        size: 1.0,
    };
    vec![
        tile(Owner::Peer(PeerId(0)), "Leo", Some(Arc::default())),
        tile(Owner::Peer(PeerId(1)), "Bia", None),
        tile(Owner::Me, "", None),
    ]
}

/// Eventos do mouse no palco, um depois do outro.
fn mouse(tiles: &[Tile], steps: &[(f32, f32, Option<iced::mouse::Event>)]) -> Vec<Message> {
    let snapshot = room(4);
    let t = Language::PortugueseBrazil.texts();
    play(CallView { tiles, ..call(t, &snapshot, &[]) }.view(), steps)
}

fn play(
    view: Element<'_, Message>,
    steps: &[(f32, f32, Option<iced::mouse::Event>)],
) -> Vec<Message> {
    let mut screen = simulate(view, USUAL);
    for (x, y, event) in steps {
        let at = iced::Point::new(*x, *y);
        screen.point_at(at);
        let moved = iced::mouse::Event::CursorMoved { position: at };
        let _ = screen.simulate([iced::Event::Mouse(moved)]);
        let _ = screen.simulate(event.map(iced::Event::Mouse));
    }
    screen.into_messages().collect()
}

/// Na janela de sempre, os botões de entrar aparecem inteiros, com tudo à vista em cima.
#[test]
fn the_buttons_before_joining_are_never_squeezed() {
    let devices = [];
    for language in Language::ALL {
        let t = language.texts();
        for (size, creating) in [(USUAL, true), (USUAL, false), (SMALLEST, true)] {
            let mut screen = simulate(Lobby { creating, ..lobby(t, &devices) }.view(), size);
            let label = screen.find(t.lobby.enter).unwrap().visible_bounds().unwrap();
            // Um clique na altura de um botão inteiro ainda é dele.
            for y in [-16.0, 16.0] {
                let view = Lobby { creating, ..lobby(t, &devices) }.view();
                let at = label.center();
                let (down, up) = (
                    iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left),
                    iced::mouse::Event::ButtonReleased(iced::mouse::Button::Left),
                );
                let mut screen = simulate(view, size);
                screen.point_at(iced::Point::new(at.x, at.y + y));
                let _ = screen.simulate([down, up].map(iced::Event::Mouse));
                let sent: Vec<_> = screen.into_messages().collect();
                assert!(matches!(sent[..], [Message::Enter]), "{size:?} {y}: {sent:?}");
            }
        }
    }
}

/// Só a imagem que está à vista, ou quase, pede para vir.
#[test]
fn pictures_of_a_server_come_as_they_are_seen() {
    let t = Language::PortugueseBrazil.texts();
    let (servers, hubs) = hub_with_pictures();
    let seen = |size| {
        let mut screen = simulate(hub_view(t, &servers, &hubs).view(HubPage::Talk(0)), size);
        for _ in 0..3 {
            let now = iced::window::Event::RedrawRequested(std::time::Instant::now());
            let _ = screen.simulate([iced::Event::Window(now)]);
        }
        let ids = screen.into_messages().filter_map(|message| match message {
            Message::Hub(HubMessage::Seen(_, id)) => Some(id),
            _ => None,
        });
        ids.collect::<HashSet<_>>().len()
    };
    assert_eq!(seen(iced::Size::new(1264.0, 1100.0)), 4);
    assert!(seen(SMALLEST) < 4, "as de cima esperam a pessoa chegar nelas");
}

#[test]
fn stage_is_arranged_with_the_mouse() {
    use iced::mouse::{Button, Event::ButtonPressed, Event::ButtonReleased};
    let tiles = tiles();
    let (down, up) = (Some(ButtonPressed(Button::Left)), Some(ButtonReleased(Button::Left)));
    // Leo à esquerda, Bia à direita e a minha embaixo, como na foto “palco”.
    let (leo, mine) = ((550.0, 150.0), (780.0, 480.0));
    let sent = mouse(&tiles, &[(leo.0, leo.1, down), (leo.0 + 2.0, leo.1, up)]);
    let first = Owner::Peer(PeerId(0));
    assert!(
        matches!(sent[..], [Message::Stage(StageMessage::Focus(Some(owner)))] if owner == first),
        "{sent:?}"
    );
    let sent = mouse(&tiles, &[(leo.0, leo.1, down), (650.0, 300.0, None), (mine.0, mine.1, up)]);
    assert!(
        matches!(sent[..], [Message::Stage(StageMessage::Swap(one, Owner::Me))] if one == first),
        "{sent:?}"
    );
    // Soltar fora de todas não muda nada, e nem conta como clique.
    assert!(mouse(&tiles, &[(leo.0, leo.1, down), (420.0, 500.0, up)]).is_empty());
    // Pelo canto, ela cresce.
    let corner = (768.0, 338.0);
    let sent = mouse(&tiles, &[(corner.0, corner.1, down), (corner.0 + 200.0, corner.1, up)]);
    assert!(
        matches!(sent[..], [Message::Stage(StageMessage::Size(owner, size))]
            if owner == first && size > 1.3 && size < 1.7),
        "{sent:?}"
    );
    // Sozinha, também muda de tamanho. Aqui, pela borda de baixo.
    let low = (780.0, 614.0);
    let sent = mouse(&tiles[..1], &[(low.0, low.1, down), (low.0, low.1 - 120.0, up)]);
    assert!(
        matches!(sent[..], [Message::Stage(StageMessage::Size(owner, size))]
            if owner == first && size > 0.4 && size < 0.8),
        "{sent:?}"
    );
    let right = Some(ButtonPressed(Button::Right));
    let sent = mouse(&tiles, &[(leo.0, leo.1, right)]);
    assert!(
        matches!(sent[..], [Message::Menu(Some(Menu { target: Target::Tile(owner), at: Some(_) }))]
            if owner == first),
        "{sent:?}"
    );
    // Clicar em qualquer lugar de uma que não assisto também começa a assistir.
    let sent = mouse(&tiles, &[(900.0, 120.0, down), (900.0, 120.0, up)]);
    assert!(
        matches!(sent[..], [Message::Stage(StageMessage::Watch(Feed::Screen, PeerId(1), true))]),
        "{sent:?}"
    );
    // “Assistir” não amplia nem arrasta.
    let sent = mouse(&tiles, &[(1003.0, 189.0, down), (1003.0, 189.0, up)]);
    assert!(
        matches!(sent[..], [Message::Stage(StageMessage::Watch(Feed::Screen, PeerId(1), true))]),
        "{sent:?}"
    );
}

/// Um link copia só ele, e a prévia também. O botão no canto dela abre no navegador.
#[test]
fn links_answer_to_the_mouse() {
    use iced::mouse::{Button, Event::ButtonPressed, Event::ButtonReleased, Event::CursorMoved};
    let t = Language::PortugueseBrazil.texts();
    let (chat, snapshot) = (linked_chat(), room(4));
    // O texto procurado diz onde clicar; o clique é de verdade, apertando e soltando.
    let press = |label: Option<&str>, away: (f32, f32)| {
        let view = CallView { side: Some(Side::Chat), chat: &chat, ..call(t, &snapshot, &[]) };
        let mut screen = simulate(view.view(), USUAL);
        let bounds = label.map(|label| screen.find(label).unwrap().visible_bounds().unwrap());
        let from = bounds.map_or(iced::Point::ORIGIN, |bounds| bounds.position());
        let position = iced::Point::new(from.x + away.0, from.y + away.1);
        screen.point_at(position);
        let steps =
            [CursorMoved { position }, ButtonPressed(Button::Left), ButtonReleased(Button::Left)];
        for event in steps {
            let _ = screen.simulate([iced::Event::Mouse(event)]);
        }
        screen.into_messages().collect::<Vec<_>>()
    };
    let gol = "https://youtu.be/abc123";
    let is_link = |sent: &[Message]| matches!(sent, [Message::Chat(ChatMessage::Link(0, link))] if link == gol);
    // No título e na imagem logo acima dele.
    let sent = press(Some("youtu.be"), (10.0, 5.0));
    assert!(is_link(&sent), "{sent:?}");
    let sent = press(Some("youtu.be"), (100.0, -60.0));
    assert!(is_link(&sent), "{sent:?}");
    // No próprio link, dentro do texto. Ao lado dele, copia a mensagem inteira.
    let sent = press(None, (1130.0, 143.0));
    assert!(is_link(&sent), "{sent:?}");
    let sent = press(None, (1030.0, 143.0));
    assert!(matches!(sent[..], [Message::Chat(ChatMessage::Copy(0))]), "{sent:?}");
}

/// Arrastar e girar a roda escolhem a parte da foto, e os botões decidem.
#[test]
fn photo_is_cropped_with_the_mouse() {
    use crate::app::PhotoMessage;
    use crate::portraits::Cut;
    use iced::mouse::{Button, Event::ButtonPressed, Event::CursorMoved, Event::WheelScrolled};
    let t = Language::PortugueseBrazil.texts();
    let (draft, cut) = (draft(), Cut { zoom: 200, ..Cut::default() });
    let middle = iced::Point::new(640.0, 340.0);
    let play = |steps: &[(iced::Point, iced::mouse::Event)]| {
        let mut screen = simulate(super::crop::view(t, (&draft, cut), (None, None), None), USUAL);
        for (at, event) in steps {
            screen.point_at(*at);
            let _ = screen.simulate([iced::Event::Mouse(*event)]);
        }
        screen.into_messages().collect::<Vec<_>>()
    };
    let to = iced::Point::new(700.0, 340.0);
    let sent = play(&[(middle, ButtonPressed(Button::Left)), (to, CursorMoved { position: to })]);
    // Para a direita, aparece o que estava à esquerda.
    let [Message::Photo(PhotoMessage::Cut(now))] = sent[..] else { panic!("{sent:?}") };
    assert!(now.x < 0.5 && (now.y - 0.5).abs() < 0.001, "{now:?}");
    let delta = iced::mouse::ScrollDelta::Lines { x: 0.0, y: 1.0 };
    let sent = play(&[(middle, WheelScrolled { delta })]);
    assert!(matches!(sent[..], [Message::Photo(PhotoMessage::Cut(Cut { zoom: 210, .. }))]));
    for size in [USUAL, SMALLEST] {
        let view = || super::crop::view(t, (&draft, cut), (None, None), None);
        let sent = click(view(), size, t.settings.photo_use);
        assert!(matches!(sent[..], [Message::Photo(PhotoMessage::Use)]), "{sent:?}");
        let sent = click(view(), size, t.actions.cancel);
        assert!(matches!(sent[..], [Message::Photo(PhotoMessage::Cancel)]), "{sent:?}");
    }
}

/// Em uma lista rolada, as opções abrem onde a pessoa clicou, e não onde aquilo estaria sem rolar.
#[test]
fn options_open_under_the_mouse_in_a_scrolled_list() {
    use iced::mouse::{Button, Event::ButtonPressed, Event::CursorMoved, Event::WheelScrolled};
    let position = iced::Point::new(60.0, 110.0);
    let opened = |scrolls: usize| {
        let row = |at| {
            super::menu::spot(iced::widget::space().width(iced::Fill).height(40), Target::Room(at))
        };
        let list = iced::widget::scrollable(iced::widget::column((0..60).map(row)));
        let mut screen = simulate(list.height(iced::Fill).into(), Size::new(300.0, 400.0));
        screen.point_at(position);
        let _ = screen.simulate([iced::Event::Mouse(CursorMoved { position })]);
        for _ in 0..scrolls {
            let delta = iced::mouse::ScrollDelta::Pixels { x: 0.0, y: -200.0 };
            let _ = screen.simulate([iced::Event::Mouse(WheelScrolled { delta })]);
        }
        let _ = screen.simulate([iced::Event::Mouse(ButtonPressed(Button::Right))]);
        let sent: Vec<_> = screen.into_messages().collect();
        let [Message::Menu(Some(Menu { target: Target::Room(at), at: Some(place) }))] = sent[..]
        else {
            panic!("{sent:?}")
        };
        (at, place)
    };
    assert_eq!(opened(0), (2, position));
    let (row, place) = opened(3);
    assert!(row > 10 && place == position, "{row} {place:?}");
}

/// Por cima de um vídeo do chat: o meio toca, o canto salva e o botão direito abre as opções.
#[test]
fn films_answer_to_the_mouse() {
    use iced::mouse::{Button, Event::ButtonPressed, Event::CursorMoved};
    let t = Language::PortugueseBrazil.texts();
    let (films, transfers) = films_chat();
    let snapshot = Snapshot { transfers, ..room(4) };
    let view = || CallView { side: Some(Side::Chat), chat: &films, ..call(t, &snapshot, &[]) };
    let press = |x, y, button| {
        let mut screen = simulate(view().view(), USUAL);
        let position = iced::Point::new(x, y);
        screen.point_at(position);
        for event in [CursorMoved { position }, ButtonPressed(button)] {
            let _ = screen.simulate([iced::Event::Mouse(event)]);
        }
        screen.into_messages().collect::<Vec<_>>()
    };
    let mine = films.lines[3].files[0].id;
    let sent = press(1130.0, 496.0, Button::Left);
    assert!(matches!(sent[..], [Message::Chat(ChatMessage::Play(id))] if id == mine), "{sent:?}");
    let sent = press(1230.0, 451.0, Button::Left);
    assert!(matches!(sent[..], [Message::Chat(ChatMessage::Accept(id))] if id == mine), "{sent:?}");
    let sent = press(1130.0, 496.0, Button::Right);
    let is_menu = matches!(sent[..], [Message::Menu(Some(Menu { target: Target::File(id), .. }))]
        if id == mine);
    assert!(is_menu, "{sent:?}");
    // Copiar só aparece no que já está neste computador.
    let options = |line: usize, label| {
        let target = Target::File(films.lines[line].files[0].id);
        let menu = Some((Menu { target, at: None }, false));
        let mut screen = simulate(CallView { menu, ..view() }.view(), USUAL);
        let _ = screen.click(label).ok()?;
        screen.into_messages().next()
    };
    assert!(matches!(options(0, t.files.copy_picture), Some(Message::Chosen(_))));
    assert!(matches!(options(3, t.files.copy_film), Some(Message::Chosen(_))));
    assert!(options(1, t.files.copy_film).is_none() && options(1, t.files.save).is_some());
}

/// Dois cliques na barra maximizam, e só. Mover depende de o mouse andar com o botão apertado.
#[test]
#[cfg_attr(not(windows), ignore = "no Linux a barra da janela é a do sistema")]
fn double_click_never_starts_a_move() {
    use iced::mouse::{Button, Event::ButtonPressed, Event::ButtonReleased};
    let (down, up) = (Some(ButtonPressed(Button::Left)), Some(ButtonReleased(Button::Left)));
    // Só a barra, para dois cliques seguidos valerem como duplo também em um computador lento.
    let bar = |steps: &[(f32, f32, Option<iced::mouse::Event>)]| {
        play(super::frame::bar(iced::widget::space()), steps)
    };
    let sent = bar(&[(400.0, 20.0, down), (400.0, 20.0, up), (400.0, 20.0, down)]);
    assert!(matches!(sent[..], [Message::Frame(FrameMessage::ToggleMaximize)]), "{sent:?}");
    // A mão treme no segundo clique, e continua sendo só isso.
    let steps = [(400.0, 20.0, down), (400.0, 20.0, up), (401.0, 20.0, down), (420.0, 9.0, None)];
    let sent = bar(&steps);
    assert!(matches!(sent[..], [Message::Frame(FrameMessage::ToggleMaximize)]), "{sent:?}");
    let sent = bar(&[(400.0, 20.0, down), (402.0, 20.0, None), (420.0, 24.0, None)]);
    assert!(matches!(sent[..], [Message::Frame(FrameMessage::Drag)]), "{sent:?}");
    // Em cima de um botão da barra, só o botão.
    let sent = mouse(&[], &[(1000.0, 26.0, down), (1000.0, 26.0, up)]);
    assert!(!sent.iter().any(|sent| matches!(sent, Message::Frame(_))), "{sent:?}");
}

/// As bordas da janela ficam nas bordas dela, e não embaixo da barra do topo.
#[test]
fn window_edges_are_at_the_window_edges() {
    use iced::window::Direction;
    let press = |x, y| {
        let mut screen = simulate(super::frame::around(false), USUAL);
        screen.point_at(iced::Point::new(x, y));
        let down = iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left);
        let _ = screen.simulate([iced::Event::Mouse(down)]);
        screen.into_messages().collect::<Vec<_>>()
    };
    let resizes = |sent: &[Message], to: Direction| {
        matches!(sent, [Message::Frame(FrameMessage::Resize(way))]
            if std::mem::discriminant(way) == std::mem::discriminant(&to))
    };
    // Embaixo de minimizar, e no resto da barra.
    for (x, y) in [(1165.0, 50.0), (640.0, 50.0), (640.0, 56.0), (640.0, 400.0)] {
        assert!(
            press(x, y).iter().all(|sent| !matches!(sent, Message::Frame(FrameMessage::Resize(_))))
        );
    }
    assert!(resizes(&press(640.0, 798.0), Direction::South));
    assert!(resizes(&press(640.0, 2.0), Direction::North));
    assert!(resizes(&press(2.0, 400.0), Direction::West));
    assert!(resizes(&press(1278.0, 798.0), Direction::SouthEast));
}

/// O som de quem acabou de se silenciar pode ainda estar chegando.
#[test]
fn muted_people_never_light_up() {
    use super::stage::is_talking;
    let (speaking, leo) = ([PeerId(1)], person(PeerId(1), "Leo"));
    assert!(is_talking(&leo, &speaking));
    assert!(!is_talking(&Person { mic_muted: true, ..leo.clone() }, &speaking));
    assert!(!is_talking(&Person { deafened: true, ..leo.clone() }, &speaking));
    assert!(!is_talking(&Person { connected: false, ..leo }, &speaking));
}

#[test]
fn sharing_and_watching_are_reachable_in_every_language_and_size() {
    let (snapshot, tiles) = (room(4), tiles());
    let leo = Owner::Peer(PeerId(0));
    for t in Language::ALL.map(Language::texts) {
        for size in [SMALLEST, USUAL] {
            let page = share_page(Kinds::Windows, Some(SourceId::Window(4)));
            let press = |label| click(share(t, &page).view(), size, label);
            assert!(matches!(press(t.share.update)[..], [Message::Share(ShareMessage::Start)]));
            // Parar fica nas opções do botão, na chamada.
            assert!(simulate(share(t, &page).view(), size).find(t.share.stop).is_err());
            assert!(matches!(press(t.actions.cancel)[..], [Message::Share(ShareMessage::Close)]));
            let sent = press(t.share.region);
            assert!(matches!(sent[..], [Message::Share(ShareMessage::Kinds(Kinds::Region))]));
            // Sem nada escolhido, não começa.
            let empty = share_page(Kinds::Windows, None);
            assert!(click(share(t, &empty).view(), size, t.share.update).is_empty());

            let view = |focus| {
                let sharing = Some(Some(false));
                CallView { tiles: &tiles, focus, sharing, ..call(t, &snapshot, &[]) }.view()
            };
            for label in [t.room.mic, t.room.leave] {
                assert_eq!(click(view(None), size, label).len(), 1, "{label}");
            }
            // Na menor janela, compartilhar fica só com o ícone.
            assert_eq!(simulate(view(None), size).find(t.share.sharing).is_ok(), size != SMALLEST);
            let shares = |it: &Message| matches!(it, Message::ShareMenu);
            assert!(keyboard::sent_by(view(None), size).iter().any(shares));
            // Em um quadro estreito, só o ícone.
            let sent = if simulate(view(None), size).find(t.share.watch).is_ok() {
                click(view(None), size, t.share.watch)
            } else {
                let watch = |it: &Message| {
                    matches!(it, Message::Stage(StageMessage::Watch(Feed::Screen, _, true)))
                };
                keyboard::sent_by(view(None), size).into_iter().filter(watch).collect()
            };
            assert!(
                matches!(
                    sent[..],
                    [Message::Stage(StageMessage::Watch(Feed::Screen, PeerId(1), true)), ..]
                ),
                "{sent:?}"
            );
            let name = (t.share.their_screen)("Leo");
            let sent = click(view(None), size, &name);
            assert!(matches!(sent[..], [Message::Stage(StageMessage::Focus(Some(_)))]));
            // Em destaque, clicar volta. O resto fica no botão direito.
            let sent = click(view(Some(leo)), size, &name);
            assert!(matches!(sent[..], [Message::Stage(StageMessage::Focus(None))]), "{sent:?}");
            let options = |target, focus, label| {
                let menu = Some(Menu { target, at: Some(iced::Point::new(size.width, 9.0)) });
                let sharing = Some(Some(false));
                let view = CallView {
                    tiles: &tiles,
                    focus,
                    menu: menu.map(|it| (it, false)),
                    sharing,
                    ..call(t, &snapshot, &[])
                };
                let mut sent = click(view.view(), size, label);
                match (sent.pop(), sent.pop()) {
                    (Some(Message::Chosen(message)), None) => *message,
                    other => panic!("“{label}”: {other:?}"),
                }
            };
            let on = Target::Tile(leo);
            let sent = options(on, None, t.share.full);
            assert!(matches!(sent, Message::Stage(StageMessage::Fill(owner)) if owner == leo));
            let sent = options(on, Some(leo), t.share.mosaic);
            assert!(matches!(sent, Message::Stage(StageMessage::Focus(None))));
            let sent = options(on, None, t.share.unwatch);
            assert!(matches!(
                sent,
                Message::Stage(StageMessage::Watch(Feed::Screen, PeerId(0), false))
            ));
            let sent = options(Target::Tile(Owner::Me), None, t.share.stop);
            assert!(matches!(sent, Message::Share(ShareMessage::Stop)));
            let sent = options(Target::Person(PeerId(0)), None, t.room.remove);
            assert!(matches!(sent, Message::Ask(Question::Remove(PeerId(0)))));
        }
        let full = CallView {
            tiles: &tiles,
            focus: Some(leo),
            full_screen: Some(true),
            ..call(t, &snapshot, &[])
        };
        let sent = click(full.view(), USUAL, t.share.leave_full);
        assert!(matches!(sent[..], [Message::Stage(StageMessage::FullScreen(false)), ..]));
        // Só no canto de baixo à direita, sem tapar a largura da tela.
        for size in [SMALLEST, USUAL, Size::new(2560.0, 1440.0)] {
            let mut screen = simulate(full.view(), size);
            for words in [(t.share.their_screen)("Leo").as_str(), t.share.leave_full] {
                let at = screen.find(words).unwrap().visible_bounds().unwrap();
                assert!(at.x > size.width - 270.0 && at.x + at.width < size.width - 16.0);
                assert!(at.y > size.height - 190.0 && at.y + at.height < size.height - 16.0);
            }
        }
    }
}

/// Um teste por idioma, para rodarem ao mesmo tempo.
fn main_buttons_are_reachable(language: Language) {
    let devices = choices();
    let (alone, full) = (room(0), room(14));
    let t = language.texts();
    for size in [SMALLEST, USUAL] {
        // Um botão só: com um convite no campo, ele entra.
        assert!(simulate(home(t).view(), size).find(t.home.create).is_err());
        let sent = click(home(t).view(), size, t.home.join_room);
        assert!(matches!(sent[..], [Message::PrepareJoin]), "{sent:?}");
        let saved = saved_rooms();
        let view = |forgetting| asked(Home { rooms: &saved, forgetting, ..home(t) });
        // Cada sala da lista abre a sua, com o teclado também.
        let sent = keyboard::sent_by(view(None), Size::new(size.width, 900.0));
        for index in 0..saved.len() {
            let is_it = |it: &Message| matches!(it, Message::Reopen(at) if *at == index);
            assert!(sent.iter().any(is_it), "{index}: {sent:?}");
        }
        if size == USUAL {
            let mut both = simulate(view(None), size);
            assert!(both.find(t.home.fixed).is_ok() && both.find(t.home.recent).is_ok());
            let sent = click(view(None), size, saved[0].name.as_str());
            assert!(matches!(sent[..], [Message::Reopen(0)]), "{sent:?}");
        }
        let sent = click(view(Some(0)), size, t.home.forget);
        assert!(matches!(sent[..], [Message::Forget(0)]), "{sent:?}");
        // Sem convite, só dá para criar.
        let uninvited = || Home { invite: "", ..home(t) }.view();
        assert!(simulate(uninvited(), size).find(t.home.join_room).is_err());
        assert!(matches!(click(uninvited(), size, t.home.create)[..], [Message::PrepareRoom]));
        for snapshot in [&alone, &full] {
            let view = || call(t, snapshot, &[]).view();
            let sent = click(view(), size, t.room.leave);
            assert!(matches!(sent[..], [Message::Leave]), "{sent:?}");
            let mut labels = vec![t.room.mic, t.room.all, t.room.invite];
            if size == USUAL {
                labels.extend([t.camera.button]);
            }
            for label in labels {
                assert_eq!(click(view(), size, label).len(), 1, "{label}");
            }
        }
        let lower = CallView { audio_menu: true, ..call(t, &full, &[]) };
        let sent = click(lower.view(), size, &(t.room.reduce)("50"));
        assert!(matches!(sent[..], [Message::Reduce(50)]), "{sent:?}");
        let menu = CallView { leave_menu: true, ..call(t, &full, &[]) };
        let sent = click(menu.view(), size, t.room.end);
        assert!(matches!(sent[..], [Message::Ask(Question::EndRoom), ..]), "{sent:?}");
        let asking = CallView { question: Some(Question::EndRoom), ..call(t, &full, &[]) };
        assert!(matches!(click(asking.view(), size, t.room.end)[..], [Message::Confirm]));
        assert!(matches!(click(asking.view(), size, t.actions.cancel)[..], [Message::Never, ..]));
        let page = CameraPage { cameras: Some(Vec::new()) };
        let choosing = || CallView { camera: Some(&page), ..call(t, &full, &[]) }.view();
        let sent = click(choosing(), size, t.camera.search);
        assert!(matches!(sent[..], [Message::Camera(CameraMessage::Search)]), "{sent:?}");
        let sent = click(choosing(), size, t.actions.cancel);
        assert!(matches!(sent[..], [Message::Camera(CameraMessage::Cancel)]), "{sent:?}");
        // Sem imagem na prévia, não dá para mostrar aos outros.
        assert!(click(choosing(), size, t.camera.start).is_empty());
        let (mut files, transfers) = files_chat();
        files.lines.truncate(1);
        let sharing = Snapshot { transfers, ..room(1) };
        let side = Some(Side::Chat);
        let open = || CallView { side, chat: &files, ..call(t, &sharing, &[]) }.view();
        let sent = click(open(), USUAL, t.files.accept);
        assert!(matches!(sent[..], [Message::Chat(ChatMessage::Accept(_))]), "{sent:?}");
        let sent = click(open(), USUAL, t.room.refuse);
        assert!(matches!(sent[..], [Message::Chat(ChatMessage::Stop(_))]), "{sent:?}");
        let mut chat = busy_chat();
        chat.write("oi");
        let open = |chat| CallView { side: Some(Side::Chat), chat, ..call(t, &full, &[]) };
        let sent = click(open(&chat).view(), USUAL, "Bora depois?");
        assert!(matches!(sent[..], [Message::Chat(ChatMessage::Copy(3))]), "{sent:?}");
        let sent = click(call(t, &full, &[]).view(), size, t.chat.button);
        assert!(matches!(sent[..], [Message::ToggleSide(Side::Chat)]), "{sent:?}");
        let sent = click(call(t, &full, &[]).view(), USUAL, t.friends.title);
        assert!(matches!(sent[..], [Message::ToggleSide(Side::Friends)]), "{sent:?}");
        let one = room(1);
        let open = || CallView { side: Some(Side::People), ..call(t, &one, &[]) }.view();
        let sent = click(open(), size, t.room.remove);
        assert!(matches!(sent[..], [Message::Ask(Question::Remove(_))]), "{sent:?}");
        // O volume aparece, e só muda pelas opções.
        let sent = click(call(t, &one, &[]).view(), USUAL, "160%");
        assert!(matches!(sent[..], [Message::Stage(StageMessage::Who(Some(_)))]), "{sent:?}");
        let sent = click(open(), size, t.room.make_host);
        assert!(matches!(sent[..], [Message::MakeHost(_)]), "{sent:?}");
        for tab in Tab::ALL {
            let sounds = Sounds::default();
            let view = preferences(t, tab, &sounds, &devices).view();
            assert!(matches!(click(view, size, t.settings.back)[..], [Message::CloseSettings]));
        }
    }
    for size in [SMALLEST, USUAL] {
        let sent = click(lobby(t, &devices).view(), size, t.lobby.enter);
        assert!(matches!(sent[..], [Message::Enter]), "{sent:?}");
    }
}

#[test]
fn main_buttons_are_reachable_in_portuguese() {
    main_buttons_are_reachable(Language::PortugueseBrazil);
}

#[test]
fn main_buttons_are_reachable_in_english() {
    main_buttons_are_reachable(Language::English);
}

#[test]
fn main_buttons_are_reachable_in_spanish() {
    main_buttons_are_reachable(Language::Spanish);
}

#[test]
fn without_a_nickname_the_program_asks_and_locked_is_locked() {
    let t = Language::PortugueseBrazil.texts();
    let nameless = Home { nickname: "  ", invite: "", ..home(t) };
    // Os botões atendem, e o programa pergunta o nome antes: ver `app::guide`.
    let sent = click(nameless.view(), USUAL, t.home.create);
    assert!(matches!(sent[..], [Message::PrepareRoom]), "{sent:?}");
    let snapshot = room(2);
    let mut mute = MuteState::default();
    mute.toggle_deafen();
    let locked = CallView { mute, ..call(t, &snapshot, &[]) };
    assert!(click(locked.view(), USUAL, t.room.mic_locked).is_empty());
}

/// Largura do texto desenhado com um dos arquivos da Figtree.
fn width(text: &str, size: f32, file: usize) -> f32 {
    let face = ttf_parser::Face::parse(fonts::FILES[file], 0).unwrap();
    let advance = |letter| {
        let glyph = face.glyph_index(letter).unwrap_or_else(|| panic!("sem {letter:?}"));
        u32::from(face.glyph_hor_advance(glyph).unwrap())
    };
    #[allow(clippy::cast_precision_loss)]
    let units = text.chars().map(advance).sum::<u32>() as f32;
    units * size / f32::from(face.units_per_em())
}

#[test]
fn every_label_fits_its_fixed_button() {
    const SEMIBOLD: usize = 2;
    const BOLD: usize = 3;
    for language in Language::ALL {
        let t = language.texts();
        let (h, r, s, a) = (&t.home, &t.room, &t.settings, &t.actions);
        let x = &t.share;
        let large = [r.remove, h.join, h.create, t.lobby.enter, r.end, r.copy, r.copied, r.renew];
        let small = [h.paste, r.leave];
        let mut labels = Vec::new();
        labels.extend([x.start, x.update, x.stop].map(|l| (l, theme::LARGE, 14.0, BOLD, 0.0)));
        labels.extend([x.mosaic, x.leave_full].map(|l| (l, theme::LARGE, 12.0, BOLD, 0.0)));
        labels.extend([x.unwatch, x.full, x.refresh].map(|l| (l, theme::MEDIUM, 12.0, BOLD, 0.0)));
        labels.push((x.watch, theme::LARGE, 14.0, BOLD, 0.0));
        labels
            .extend([x.button, x.sharing].map(|l| (l, theme::SHARE_NARROW, 13.0, SEMIBOLD, 25.0)));
        labels.push((x.settings, 206.0, 13.0, SEMIBOLD, 25.0));
        labels.push((t.update.tab, 206.0, 13.0, SEMIBOLD, 25.0));
        labels.push((t.about.tab, 206.0, 13.0, SEMIBOLD, 25.0));
        let y = &t.safety;
        labels.push((y.tab, 206.0, 13.0, SEMIBOLD, 25.0));
        labels
            .extend([y.accept, y.report_save, y.block].map(|l| (l, theme::LARGE, 14.0, BOLD, 0.0)));
        labels.push((y.leave, theme::MEDIUM, 14.0, BOLD, 0.0));
        let f = &t.friends;
        labels.push((f.add, theme::SMALL, 14.0, BOLD, 0.0));
        let unread = format!("{} (9+)", f.title);
        labels.push((&unread, theme::SMALL, 12.0, SEMIBOLD, 22.0));
        labels.push((f.switch_on, theme::MEDIUM, 14.0, BOLD, 0.0));
        labels.extend([f.copy, f.copied].map(|l| (l, theme::SMALL, 12.0, BOLD, 0.0)));
        let answers = [f.accept, f.refuse, f.yes_remove, y.block, a.cancel];
        labels.extend(answers.map(|l| (l, super::friends::ANSWER, 12.0, BOLD, 0.0)));
        labels.push((s.configure, theme::LARGE, 14.0, BOLD, 0.0));
        labels.push((s.photo_choose, theme::LARGE, 12.0, BOLD, 0.0));
        labels.push((s.photo_remove, theme::MEDIUM, 12.0, BOLD, 0.0));
        labels.push((s.profile, 206.0, 13.0, SEMIBOLD, 25.0));
        labels.push((t.about.see_policy, theme::LARGE, 14.0, BOLD, 0.0));
        labels.push((s.firewall_allow, theme::LARGE, 14.0, BOLD, 0.0));
        let g = &t.hub;
        labels.extend(
            [g.export, g.leave, g.erase, g.remove, g.create, g.enter]
                .map(|l| (l, theme::LARGE, 14.0, BOLD, 0.0)),
        );
        labels.extend(
            [g.create, g.older, g.promote, g.demote, g.give_sure, g.drop_sure]
                .map(|l| (l, theme::MEDIUM, 12.0, BOLD, 0.0)),
        );
        labels.push((g.manage, theme::MEDIUM, 12.0, SEMIBOLD, 22.0));
        labels.extend([g.manage, g.open].map(|l| (l, theme::SMALL, 12.0, BOLD, 0.0)));
        labels.push((g.save, theme::SMALL, 14.0, BOLD, 0.0));
        labels.extend([s.carry_in, s.carry_out].map(|l| (l, theme::LARGE, 14.0, BOLD, 0.0)));
        labels.extend([s.firewall_open, s.check].map(|l| (l, theme::LARGE, 14.0, BOLD, 0.0)));
        labels.extend(
            [t.update.install, t.update.get, r.accept, r.refuse]
                .map(|l| (l, theme::MEDIUM, 12.0, BOLD, 0.0)),
        );
        labels.push((s.firewall_open, theme::MEDIUM, 12.0, BOLD, 0.0));
        let safe = [y.report, y.unblock, y.open_folder];
        labels.extend(safe.map(|l| (l, theme::MEDIUM, 12.0, BOLD, 0.0)));
        labels
            .extend([t.update.check, t.update.install].map(|l| (l, theme::LARGE, 14.0, BOLD, 0.0)));
        labels.extend(large.map(|label| (label, theme::LARGE, 14.0, BOLD, 0.0)));
        labels.extend(small.map(|label| (label, theme::SMALL, 14.0, BOLD, 0.0)));
        labels.push((a.cancel, theme::MEDIUM, 14.0, BOLD, 0.0));
        labels.push((r.choose_other, theme::MEDIUM, 12.0, BOLD, 0.0));
        labels.push((s.meeting_test, theme::LARGE, 14.0, BOLD, 0.0));
        labels.push((r.renew, theme::LARGE, 12.0, BOLD, 0.0));
        labels.push((r.remove, 96.0, 12.0, BOLD, 0.0));
        labels.push((r.make_host, 132.0, 12.0, BOLD, 0.0));
        labels.extend(
            [a.dismiss, a.cancel, s.listen, r.accept, r.refuse, h.reopen, h.forget]
                .map(|label| (label, theme::SMALL, 12.0, BOLD, 0.0)),
        );
        // Com ícone: tamanho do texto mais 4, e o espaço entre os dois.
        labels.push((h.settings, theme::MEDIUM, 12.0, SEMIBOLD, 22.0));
        labels.extend(
            [r.invite, r.copied, s.back, f.title]
                .map(|label| (label, theme::SMALL, 12.0, SEMIBOLD, 22.0)),
        );
        let k = &t.keys;
        labels.push((k.press, theme::LARGE, 13.0, SEMIBOLD, 0.0));
        labels.push((k.choose, theme::LARGE, 13.0, SEMIBOLD, 0.0));
        let media = [
            k.waiting,
            k.talking,
            r.mic,
            r.mic_muted,
            r.mic_locked,
            r.mic_missing,
            r.all,
            r.all_muted,
        ];
        labels.extend(media.map(|label| (label, theme::MEDIA_NARROW, 13.0, SEMIBOLD, 25.0)));
        let cam = &t.camera;
        labels.extend(
            [cam.button, cam.button_on]
                .map(|label| (label, theme::MEDIA_NARROW, 13.0, SEMIBOLD, 25.0)),
        );
        labels.push((r.settings, theme::MEDIA, 13.0, SEMIBOLD, 25.0));
        labels.push((r.float, super::call::FLOAT_NARROW, 13.0, SEMIBOLD, 25.0));
        labels.push((cam.start, theme::LARGE, 14.0, BOLD, 0.0));
        let f = &t.files;
        labels.push((f.accept, super::files::ACCEPT, 12.0, BOLD, 0.0));
        labels.push((f.show, theme::MEDIUM, 12.0, BOLD, 0.0));
        labels.extend([f.pause, f.resume].map(|label| (label, theme::SMALL, 12.0, BOLD, 0.0)));
        labels.push((cam.search, theme::LARGE, 12.0, BOLD, 0.0));
        labels.extend([cam.hide, cam.show].map(|l| (l, theme::MEDIUM, 12.0, BOLD, 0.0)));
        labels.extend(
            [s.voice, s.sounds, s.look, s.connection, t.keys.tab]
                .map(|label| (label, 206.0, 13.0, SEMIBOLD, 25.0)),
        );
        for (label, space, size, file, icon) in labels {
            let space = space - f32::from(theme::BUTTON_PADDING) * 2.0 - icon;
            let needed = width(label, size, file);
            assert!(needed <= space, "{language}: “{label}” precisa de {needed:.0}, há {space}");
        }
    }
}

/// `cargo test -p nekoyobu photos -- --ignored` grava as telas em `target/telas`.
#[test]
#[ignore = "grava imagens para conferir a olho"]
fn photos() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/telas");
    // `FOTOS=voz,conversa` tira só as que começam assim, e deixa as outras como estão.
    let only = std::env::var("FOTOS").unwrap_or_default();
    let only: Vec<_> = only.split(',').filter(|name| !name.is_empty()).collect();
    if only.is_empty() {
        let _ = std::fs::remove_dir_all(&folder);
    } else {
        for file in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            if only.iter().any(|it| name.starts_with(it)) {
                std::fs::remove_file(file.path()).unwrap();
            }
        }
    }
    let devices = choices();
    let sounds = Sounds::default();
    let (alone, some, full) = (room(0), room(4), room(14));
    let speaking = [PeerId(0)];
    let (pt, en, es) =
        (Language::PortugueseBrazil.texts(), Language::English.texts(), Language::Spanish.texts());
    let wanted = |name: &str| only.is_empty() || only.iter().any(|it| name.starts_with(it));
    let photo = |name: &str, dark: bool, size: Size, element: Element<'_, Message>| {
        if !wanted(name) {
            return;
        }
        let shot = simulate(element, size)
            .snapshot(&theme::new(if dark { Tone::Dark } else { Tone::Light }))
            .unwrap();
        assert!(shot.matches_image(folder.join(name)).unwrap());
    };
    photo("inicio-sem-convite", true, USUAL, Home { invite: "", ..home(pt) }.view());
    let saved = saved_rooms();
    let renaming = Some((0, "Toca dos gatos"));
    let view = Home { invite: "", rooms: &saved, renaming, ..home(pt) };
    photo("inicio-nome-da-sala", true, USUAL, asked(view));
    let returning = Home { invite: "", rooms: &saved, forgetting: Some(2), ..home(pt) };
    photo("inicio-salas", true, USUAL, asked(returning));
    let recent = Home { invite: "", rooms: &saved[1..], ..home(es) };
    photo("inicio-sem-fixadas", false, USUAL, recent.view());
    let back = Lobby { creating: false, ..lobby(es, &devices) };
    photo("lobby-volta", false, USUAL, back.view());
    for tab in Tab::ALL {
        let page = preferences(pt, tab, &sounds, &devices);
        photo(&format!("larga-{tab:?}").to_lowercase(), true, WIDE, page.view());
    }
    let returning = Home { invite: "", rooms: &saved, ..home(pt) };
    photo("larga-inicio", true, WIDE, returning.view());
    photo("larga-lobby", true, WIDE, lobby(pt, &devices).view());
    photo("larga-chamada", true, WIDE, call(pt, &some, &speaking).view());
    let page = share_page(Kinds::Windows, Some(SourceId::Window(3)));
    photo("larga-tela", true, WIDE, share(pt, &page).view());
    photo("inicio", true, USUAL, home(pt).view());
    let ready = Status::Ready("0.3.0".into());
    // Avisos por cima da tela, e uma sala com gente.
    let toasts = || {
        vec![
            Topic::Room
                .toast((pt.room.wants_in)("Leo"))
                .action(pt.room.refuse, Kind::Secondary, Message::DismissNotice)
                .action(pt.room.accept, Kind::Primary, Message::DismissNotice),
            Topic::Trouble.toast(pt.end.no_path).close(Message::DismissNotice),
            Topic::Update
                .toast((pt.update.ready)("0.11.0"))
                .action(pt.update.install, Kind::Primary, Message::InstallUpdate)
                .close(Message::DismissNotice),
        ]
    };
    // Cada assunto, com a sua cor.
    let h = &pt.hub;
    for (name, dark, topics) in [
        (
            "avisos-pessoas",
            true,
            [
                Topic::Friend.toast((pt.friends.asked_you)("Marina")).press(Message::Tick),
                Topic::Room.toast((pt.room.wants_in)("Leo")),
                Topic::Server.toast((h.knocked)("Duda", "Toca dos gatos")),
            ],
        ),
        (
            "avisos-conversa",
            false,
            [
                Topic::Call.toast((pt.friends.missed)("Bia")),
                Topic::Message.toast((h.marked)("Ana", "#jogos")),
                Topic::Reminder.toast((pt.chat.reminded)("Ana: sábado às nove")),
            ],
        ),
        (
            "avisos-programa",
            true,
            [
                Topic::Update.toast((pt.update.ready)("0.22.0")),
                Topic::Done.toast(h.invite_copied),
                Topic::Fault.toast(pt.room.missing_title),
            ],
        ),
    ] {
        let topics = topics.map(|toast| toast.close(Message::DismissNotice)).into();
        let back = Home { dark, ..home(pt) }.view();
        photo(name, dark, USUAL, iced::widget::stack![back].push(toast::view(topics, &[])).into());
    }
    let mut rooms = saved.clone();
    rooms[1].key = "aberta".into();
    let open_too = HashSet::from(["aberta".to_owned()]);
    let base = Home { invite: "", rooms: &rooms, open: &open_too, ..home(pt) };
    let view = iced::widget::stack![base.view()].push(toast::view(toasts(), &[]));
    photo("toasts", true, USUAL, view.into());
    let small = Home { dark: false, ..home(es) }.view();
    let view = iced::widget::stack![small].push(toast::view(toasts(), &[]));
    photo("toasts-min", false, SMALLEST, view.into());
    // Um servidor novo, o que fica neste computador, e um endereço em que ninguém atende.
    let (mut mine, mut at_home) = hub(nekoyobu_hub::Role::Owner);
    let view = |t, servers: &[SavedServer], hubs: &Hubs, page, name: &str, size| {
        photo(name, size != SMALLEST, size, hub_view(t, servers, hubs).view(page));
    };
    let address = std::mem::take(&mut at_home.address);
    view(pt, &mine, &at_home, HubPage::Manage(1), "hospedar-novo", USUAL);
    view(es, &mine, &at_home, HubPage::Manage(1), "hospedar-novo-min-es", SMALLEST);
    (mine[0].here, mine[0].address) = (true, "K7QW-MRT4-XH2P".into());
    at_home.address = mine[0].address.clone();
    let place = r"C:\Users\Leo\Documents\Nekoyobu\Somente os de verdade";
    at_home.lives[0].folder = Some(place.into());
    at_home.folder = Some(place.into());
    for (name, t, size) in [("hospedar-pasta", pt, USUAL), ("hospedar-pasta-min-es", es, SMALLEST)]
    {
        let hub = hub_view(t, &mine, &at_home);
        let ask = hub.dialog(HubDialog::Host, None);
        photo(
            name,
            size != SMALLEST,
            size,
            iced::widget::stack![hub.view(HubPage::Manage(0)), ask].into(),
        );
    }
    at_home.lives[0].state.approval = Some(false);
    at_home.arranging = Some(0);
    view(pt, &mine, &at_home, HubPage::Talk(0), "canais-soltos", USUAL);
    view(es, &mine, &at_home, HubPage::Manage(0), "porta-aberta-min-es", Size::new(840.0, 2400.0));
    view(pt, &mine, &at_home, HubPage::Manage(0), "hospedar-aqui", Size::new(1280.0, 1000.0));
    (mine[1].address, mine[1].seen) = (address, Default::default());
    at_home.lives[1].state.is_silent = true;
    view(pt, &mine, &at_home, HubPage::Talk(1), "hospedar-ninguem", USUAL);
    view(es, &mine, &at_home, HubPage::Talk(1), "hospedar-ninguem-min-es", SMALLEST);
    // Quem chega sem ser conhecido, e uma sala salva que outra pessoa abriu.
    let doubts = |t: &'static Texts| {
        let id = "K7QW-MRT4-XH2P";
        let words = format!("{} {}.", (t.room.wants_in)("Leo"), (t.room.their_code)(id));
        vec![
            Toast::new(|c| c.warning, format!("{words} {}", t.room.namesake))
                .icon(super::icons::Icon::Enter)
                .action(t.room.refuse, Kind::Secondary, Message::DismissNotice)
                .action(t.room.accept, Kind::Primary, Message::DismissNotice),
            Toast::new(|c| c.warning, (t.room.strange_host)("Leo", id))
                .icon(super::icons::Icon::Shield)
                .action(t.room.stay_out, Kind::Secondary, Message::DismissNotice)
                .action(t.room.enter_anyway, Kind::Primary, Message::DismissNotice),
        ]
    };
    let view = iced::widget::stack![home(pt).view()].push(toast::view(doubts(pt), &[]));
    photo("desconhecidos", true, USUAL, view.into());
    let small = Home { dark: false, ..home(es) }.view();
    let view = iced::widget::stack![small].push(toast::view(doubts(es), &[]));
    photo("desconhecidos-min-es", false, SMALLEST, view.into());
    let mut some_people = room(3);
    some_people.people[2].unproven = true;
    let checked = [nekoyobu_storage::KnownPerson {
        key: PublicKey([0; 32]).to_string(),
        checked: true,
        ..Default::default()
    }];
    let list =
        CallView { side: Some(Side::People), known: &checked, ..call(pt, &some_people, &[]) };
    photo("participantes-codigo", true, Size::new(1280.0, 1000.0), list.view());
    let (mut held, mut offered) = files_chat();
    held.lines.truncate(1);
    held.lines[0].files[0].name = "print.png".into();
    held.lines[0].files[0].size = 2_400_000;
    offered.truncate(1);
    offered[0].state = TransferState::Offered;
    let sharing = Snapshot { transfers: offered, ..room(2) };
    let view = CallView { side: Some(Side::Chat), chat: &held, ..call(pt, &sharing, &[]) };
    photo("imagem-de-desconhecido", true, USUAL, view.view());
    // Respostas, fixadas, enquete, denúncias e sons.
    let (servers, mut lively) = lively_hub();
    lively.page = Some(HubPage::Talk(0));
    lively.reason = "Está me ofendendo desde ontem.".into();
    let options = ["Dust 2", "Mirage", "Nuke", ""].map(str::to_owned).to_vec();
    lively.poll = crate::app::extra::Draft { question: "Que mapa?".into(), options, many: false };
    let shown = |t, dark, hubs| {
        let view = hub_view(t, &servers, hubs);
        HubView { home: Home { dark, ..view.home }, ..view }
    };
    photo("conversa", true, USUAL, shown(pt, true, &lively).view(HubPage::Talk(0)));
    photo("conversa-min-es", false, SMALLEST, shown(es, false, &lively).view(HubPage::Talk(0)));
    for (name, all) in
        [("conversa-voz-recolhida", vec![1]), ("conversa-vozes-recolhidas", vec![1, 2])]
    {
        let mut some = servers.clone();
        some[0].shut = all;
        let view = hub_view(pt, &some, &lively);
        let view = HubView { home: Home { dark: true, ..view.home }, ..view };
        photo(name, true, USUAL, view.view(HubPage::Talk(0)));
    }
    // O que alguém diz de uma vez fica junto: o nome só no começo, e as marcas ao lado.
    let (_, mut quick) = lively_hub();
    quick.page = Some(HubPage::Talk(0));
    let live = &mut quick.lives[0];
    let all = &mut live.state.pages.get_mut(&1).unwrap().all;
    all.drain(..2);
    let first = all[0].clone();
    for (id, text) in (10..).zip(["Um", "Dois, com **força**", "Três", "Outra, bem depois"]) {
        let mut next = first.clone();
        (next.id, next.post.reply, next.quoted) = (id, None, None);
        next.post.text = text.into();
        next.post.at += if id == 13 { 600_000 } else { 1000 };
        next.pinned = id == 11;
        all.insert(usize::try_from(id - 9).unwrap(), next);
    }
    live.state.version += 1;
    live.arrange(Some(PublicKey([1; 32])));
    photo("conversa-seguidas", true, USUAL, shown(pt, true, &quick).view(HubPage::Talk(0)));
    let mut hovered = simulate(shown(pt, true, &lively).view(HubPage::Talk(0)), USUAL);
    hovered.point_at(iced::Point::new(500.0, 520.0));
    let shot = hovered.snapshot(&theme::new(Tone::Dark)).unwrap();
    assert!(
        !wanted("conversa-mouse") || shot.matches_image(folder.join("conversa-mouse")).unwrap()
    );
    drop(hovered);
    let (title, items) = shown(pt, true, &lively).said_options(2).unwrap();
    let at = Some(iced::Point::new(620.0, 300.0));
    let menu = super::menu::view(title, items, at, USUAL);
    let below = shown(pt, true, &lively).view(HubPage::Talk(0));
    photo("conversa-menu", true, USUAL, iced::widget::stack![below, menu].into());
    for (name, dialog) in [
        ("conversa-fixadas", HubDialog::Pins),
        ("conversa-enquete-nova", HubDialog::Poll),
        ("conversa-denunciar", HubDialog::Report(1)),
    ] {
        for (name, t, dark, size) in
            [(name.to_owned(), pt, true, USUAL), (format!("{name}-min-es"), es, false, SMALLEST)]
        {
            let view = shown(t, dark, &lively);
            let layers =
                iced::widget::stack![view.view(HubPage::Talk(0)), view.dialog(dialog, None)];
            photo(&name, dark, size, layers.into());
        }
    }
    let (deskers, desk) = desk_hub();
    for (name, me) in [("atendimento", 1), ("atendimento-membro", 2)] {
        let view = hub_view(pt, &deskers, &desk);
        let view = HubView { me: Some(PublicKey([me; 32])), ..view };
        photo(name, true, USUAL, view.view(HubPage::Talk(0)));
    }
    let view = hub_view(es, &deskers, &desk);
    photo("atendimento-min-es", false, SMALLEST, view.view(HubPage::Talk(0)));
    let mut kinds = desk_hub().1;
    kinds.editing = Some(crate::app::Editing::Mode(1));
    let view = hub_view(pt, &deskers, &kinds).view(HubPage::Manage(0));
    photo("atendimento-tipo", true, Size::new(1264.0, 1500.0), view);
    use crate::app::picker;
    let recent = ["🔥", "💀", "🫡"].map(str::to_owned);
    let all = stickers();
    for (name, page, group, typed) in [
        ("emojis", picker::Page::Emojis, None, ""),
        ("emojis-gestos", picker::Page::Emojis, Some(1), ""),
        ("emojis-busca", picker::Page::Emojis, None, "coraç"),
        ("stickers", picker::Page::Stickers, None, ""),
    ] {
        for (name, t, dark, size) in
            [(name.to_owned(), pt, true, USUAL), (format!("{name}-min-es"), es, false, SMALLEST)]
        {
            let (wish, typed) = (super::menu::Wish::Room, typed.to_owned());
            let at = Some(iced::Point::new(size.width - 90.0, size.height - 30.0));
            let picker = picker::Picker { wish, at, page, typed, group };
            let view = super::picker::view(t, &picker, &recent, Some(&all), size);
            let below = shown(t, dark, &lively).view(HubPage::Talk(0));
            photo(&name, dark, size, iced::widget::stack![below, view].into());
        }
    }
    let tall = Size::new(1264.0, 1500.0);
    photo("conversa-gerenciar", true, tall, shown(pt, true, &lively).view(HubPage::Manage(0)));
    let (sorted, mut grouped) = sorted_hub();
    grouped.page = Some(HubPage::Talk(0));
    photo("categorias", true, USUAL, hub_view(pt, &sorted, &grouped).view(HubPage::Talk(0)));
    grouped.editing = Some(crate::app::Editing::Category(1));
    grouped.category_name = "Counter-Strike".into();
    let page = hub_view(pt, &sorted, &grouped).view(HubPage::Manage(0));
    photo("categorias-gerenciar", true, Size::new(1264.0, 1500.0), page);
    grouped.arranging = Some(0);
    photo("categorias-ordem", true, USUAL, hub_view(pt, &sorted, &grouped).view(HubPage::Talk(0)));
    // Backup, já ligado, e trazer um de volta.
    let (mut hosted, mut keeping) = hub(nekoyobu_hub::Role::Owner);
    hosted[0].here = true;
    keeping.page = Some(HubPage::Manage(0));
    keeping.backup = nekoyobu_storage::SavedBackup {
        folder: "C:/Users/Gabriel/OneDrive/Backup Toca dos gatos".into(),
        code: "K7QWM-RT4XH-2PZN8-CWE3R-TY5UJ".into(),
        locked: true,
        ..Default::default()
    };
    keeping.backup_status = Some(nekoyobu_server::backup::Status {
        last: Some(1_790_000_000),
        is_busy: false,
        trouble: None,
    });
    keeping.restoring = crate::app::backup::Restoring {
        folder: Some("D:/Backup Toca dos gatos".into()),
        copies: vec![1_790_000_000, 1_789_900_000],
        picked: Some(1_790_000_000),
        ..Default::default()
    };
    for (name, dialog) in [("backup", HubDialog::Backup), ("backup-volta", HubDialog::Restore)] {
        for (name, t, dark, size) in
            [(name.to_owned(), pt, true, USUAL), (format!("{name}-min-es"), es, false, SMALLEST)]
        {
            let view = hub_view(t, &hosted, &keeping);
            let layers =
                iced::widget::stack![view.view(HubPage::Manage(0)), view.dialog(dialog, None)];
            photo(&name, dark, size, layers.into());
        }
    }
    let create = hub_view(pt, &hosted, &keeping).dialog(HubDialog::Create, None);
    photo("backup-criar", true, USUAL, create);
    // Os sons do grupo, ao lado da chamada.
    let mut sounding = call(pt, &full, &speaking);
    sounding.home = Home { hubs: &lively, servers: &servers, ..sounding.home };
    photo("voz-sons", true, USUAL, CallView { side: Some(Side::Sounds), ..sounding }.view());
    // Mensagens de voz: a de outra pessoa, a minha e uma sendo gravada.
    let (mut spoken, mut kept) = files_chat();
    spoken.lines.truncate(3);
    let names = ["audio-20261225-130512-12s.ogg", "musica da turma.ogg", "print.png"];
    for (line, name) in spoken.lines.iter_mut().zip(names) {
        line.files[0].name = name.into();
        line.files[0].size = 96_000;
        line.files[0].id.owner = Some(PeerId(9));
    }
    kept.truncate(3);
    for it in &mut kept {
        (it.state, it.id.owner) = (TransferState::Kept, Some(PeerId(9)));
    }
    let tone = nekoyobu_audio::note::pack(&vec![0.1; 48_000 * 12]).unwrap();
    let tone = nekoyobu_audio::note::Sound::read(&tone).unwrap();
    let heard = crate::film::Showing::start_audio(spoken.lines[1].files[0].id, tone, None, 0);
    heard.go_to(0.4);
    std::thread::sleep(std::time::Duration::from_millis(300));
    let talking = Snapshot { transfers: kept, ..room(2) };
    let showing = Some(&heard);
    let view = call(pt, &talking, &[]);
    let view = CallView { side: Some(Side::Chat), chat: &spoken, showing, ..view };
    photo("voz-no-chat", true, USUAL, view.view());
    let mut glued = Chat::default();
    glued.lines.clone_from(&spoken.lines);
    glued.lines[0].files.clear();
    glued.lines[0].text = "bora hoje 🔥 às nove 😂".into();
    glued.lines[1].files.clear();
    glued.lines[1].text = "💀🫡".into();
    glued.lines[2].text.clear();
    glued.lines[2].files[0].name = "sticker-1.png".into();
    glued.lines[2].files[0].picture = Some(stickers()[1].picture.clone());
    let view = call(pt, &talking, &[]);
    let view = CallView { side: Some(Side::Chat), chat: &glued, showing: None, ..view };
    photo("figura-no-chat", true, USUAL, view.view());
    let recorder = nekoyobu_audio::note::Recorder::start(None, |_| {}).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1200));
    spoken.recorder = Some(recorder);
    let view = CallView { side: Some(Side::Chat), chat: &spoken, ..call(es, &talking, &[]) };
    photo("voz-gravando-min-es", false, SMALLEST, view.view());
    drop(spoken);
    lively.lives[0].talk.chat.recorder = nekoyobu_audio::note::Recorder::start(None, |_| {}).ok();
    std::thread::sleep(std::time::Duration::from_millis(1200));
    photo(
        "voz-gravando-servidor",
        true,
        USUAL,
        hub_view(pt, &servers, &lively).view(HubPage::Talk(0)),
    );
    lively.lives[0].talk.chat.recorder = None;
    let (servers, hubs) = hub(nekoyobu_hub::Role::Owner);
    let view = |t, page| hub_view(t, &servers, &hubs).view(page);
    photo("servidor", true, USUAL, view(pt, HubPage::Talk(0)));
    // Alguém me marcou aqui e em outro canal, e um terceiro está silenciado.
    let (mut listed, mut marked) = hub(nekoyobu_hub::Role::Member);
    {
        let live = &mut marked.lives[0];
        let pages = live.state.pages.get_mut(&1).unwrap();
        pages.all[2].post.text =
            "@Gabriel, leva a @Leo também? O mapa é https://exemplo.com".into();
        let mut other = pages.clone();
        other.all.iter_mut().for_each(|said| said.post.channel = 2);
        live.state.pages.insert(2, other);
        live.state.channels[2].last = 5;
        live.talk.chat.lines.clear();
        live.arrange(Some(PublicKey([1; 32])));
        live.talk.chat.draft = "bora @".into();
        listed[0].quiet.insert("3".into(), u64::MAX);
    }
    photo("servidor-marcas", true, USUAL, hub_view(pt, &listed, &marked).view(HubPage::Talk(0)));
    let light = hub_view(es, &listed, &marked);
    let light = HubView { home: Home { dark: false, ..light.home }, ..light };
    photo("servidor-marcas-min-es", false, SMALLEST, light.view(HubPage::Talk(0)));
    let (title, items) = light.sign_options(0, nekoyobu_hub::Sign::Text(2)).unwrap();
    assert!(matches!(items[..], [Item::More(_, Target::QuietChannel(0, 2))]), "só o silenciar");
    let at = Some(iced::Point::new(420.0, 260.0));
    let menu = super::menu::view(title, items, at, SMALLEST);
    let below = light.view(HubPage::Talk(0));
    let (_, mut moods) = hub(nekoyobu_hub::Role::Member);
    let state = &mut moods.lives[0].state;
    state.grades = vec![nekoyobu_hub::Grade {
        id: 1,
        name: "Moderador".into(),
        color: 3,
        powers: Vec::new(),
        apart: None,
    }];
    let looks = [(Mood::Online, ""), (Mood::Away, "volto às nove"), (Mood::Busy, "")];
    for (member, (mood, phrase)) in state.members.iter_mut().zip(looks) {
        (member.mood, member.phrase, member.online) = (mood, phrase.into(), true);
        member.grades = vec![1];
    }
    let robot = nekoyobu_hub::Member {
        key: PublicKey([8; 32]),
        name: "Robô da toca".into(),
        bot: true,
        grades: Vec::new(),
        ..state.members[0].clone()
    };
    state.members.push(nekoyobu_hub::Member { role: nekoyobu_hub::Role::Member, ..robot });
    for (name, t, dark, size) in
        [("membros-status", pt, true, USUAL), ("membros-status-min-es", es, false, SMALLEST)]
    {
        moods.friends = false;
        photo(name, dark, size, hub_view(t, &servers, &moods).view(HubPage::Talk(0)));
    }
    {
        let (_, mut newest) = newest_hub();
        newest.page = Some(HubPage::Manage(0));
        newest.more.bot = "DJ da toca".into();
        photo(
            "novo-gerenciar",
            true,
            Size::new(1500.0, 1700.0),
            hub_view(pt, &servers, &newest).view(HubPage::Manage(0)),
        );
        for (name, dialog) in [
            ("novo-convite", HubDialog::Invite),
            ("novo-bot", HubDialog::Bot),
            ("novo-apelido", HubDialog::Nick(0, PublicKey([2; 32]))),
        ] {
            for (t, dark, size, end) in [(pt, true, USUAL, ""), (es, false, SMALLEST, "-min-es")] {
                let view = hub_view(t, &servers, &newest).dialog(dialog, None);
                let layers = iced::widget::stack![
                    hub_view(t, &servers, &newest).view(HubPage::Manage(0)),
                    view
                ];
                photo(&format!("{name}{end}"), dark, size, layers.into());
            }
        }
        newest.more.made = Some(nekoyobu_hub::BotKey {
            address: "turma.exemplo.com".into(),
            server: PublicKey([9; 32]),
            seed: [7; 32],
        });
        let view = hub_view(pt, &servers, &newest).dialog(HubDialog::Bot, None);
        photo(
            "novo-bot-chave",
            true,
            USUAL,
            iced::widget::stack![hub_view(pt, &servers, &newest).view(HubPage::Manage(0)), view]
                .into(),
        );
        let texts = [
            "**Sábado às nove**, e *sem atraso*! O mapa é `de_nuke`.",
            "O final do filme: ||o mordomo **era** o vilão|| quem diria",
            "Rode assim:\n```\nnekoyobu-servidor bot chave -- python dj.py\nsegunda linha\n```\ne pronto, @Leozinho",
        ];
        let live = &mut newest.lives[0];
        let all = &mut live.state.pages.get_mut(&1).unwrap().all;
        all.truncate(3);
        for (said, text) in all.iter_mut().zip(texts) {
            (said.post.text, said.post.files) = (text.into(), Vec::new());
            (said.edit, said.reactions) = (None, Vec::new());
        }
        live.state.version += 1;
        live.arrange(Some(PublicKey([1; 32])));
        newest.page = Some(HubPage::Talk(0));
        let chat = |t, hubs| hub_view(t, &servers, hubs).view(HubPage::Talk(0));
        photo("novo-estilos", true, USUAL, chat(pt, &newest));
        photo("novo-estilos-min-es", false, SMALLEST, chat(es, &newest));
    }
    photo("servidor-canal-menu", false, SMALLEST, iced::widget::stack![below, menu].into());
    photo("servidor-min-es", false, SMALLEST, view(es, HubPage::Talk(0)));
    let mut graded = hub(nekoyobu_hub::Role::Owner).1;
    {
        use nekoyobu_hub::{Access, Grade, Power};
        let state = &mut graded.lives[0].state;
        state.running = env!("CARGO_PKG_VERSION").into();
        let grade = |id, name: &str, color, powers| {
            let apart = Some(id == 1);
            Grade { id, name: name.into(), color, powers, apart }
        };
        state.grades = vec![
            grade(1, "Mesa de RPG", 0, Vec::new()),
            grade(2, "Moderação", 5, vec![Power::Messages, Power::People]),
        ];
        state.members[1].grades = vec![1, 2];
        state.members[2].grades = vec![1];
        state.channels[1].access = Some(Access::Only(vec![1]));
        state.voices[1].access = Some(Access::Only(Vec::new()));
        state.banned = vec![state.waiting[0].clone()];
        state.version += 1;
    }
    let beside = Home { servers: &servers, hubs: &graded, rooms: &saved, ..home(pt) };
    photo("inicio-faixa-min", false, SMALLEST, Home { dark: false, ..beside }.view());
    photo("servidor-cargos", true, USUAL, hub_view(pt, &servers, &graded).view(HubPage::Talk(0)));
    graded.editing = Some(crate::app::Editing::Channel(2));
    let tall = iced::Size::new(1264.0, 1400.0);
    photo("servidor-quem-ve", true, tall, hub_view(pt, &servers, &graded).view(HubPage::Manage(0)));
    graded.editing = Some(crate::app::Editing::Grade(2));
    graded.grade_name = "Moderação".into();
    photo("servidor-cargo", true, tall, hub_view(pt, &servers, &graded).view(HubPage::Manage(0)));
    graded.editing = Some(crate::app::Editing::Member(PublicKey([2; 32])));
    photo(
        "servidor-membro-en",
        false,
        tall,
        hub_view(en, &servers, &graded).view(HubPage::Manage(0)),
    );
    let there = |t| Home { servers: &servers, hubs: &hubs, mini: Some(mini(false)), ..home(t) };
    let in_call = there(pt).hub();
    photo("servidor-chamada", true, USUAL, in_call.view(HubPage::Talk(0)));
    photo("servidor-chamada-min", false, SMALLEST, in_call.view(HubPage::Talk(0)));
    let channel = room(4);
    photo("inicio-chamada", true, USUAL, there(pt).view());
    let mut shut = servers.clone();
    shut[0].shut = vec![hubs.lives[0].state.voices[0].id];
    shut[0].quiet.insert(SavedServer::WHOLE.into(), u64::MAX);
    let calm = Home { servers: &shut, hubs: &hubs, ..home(pt) };
    let (title, items) = calm.hub().server_menu(0).unwrap();
    let at = Some(iced::Point::new(120.0, 130.0));
    let menu = super::menu::view(title, items, at, USUAL);
    photo("servidor-recolhido", true, USUAL, calm.view());
    photo("servidor-menu", true, USUAL, iced::widget::stack![calm.view(), menu].into());
    let ask = there(es).hub().dialog(HubDialog::Leave(0), None);
    photo(
        "servidor-sair-min-es",
        false,
        SMALLEST,
        iced::widget::stack![there(es).view(), ask].into(),
    );
    photo("inicio-chamada-min-es", false, SMALLEST, there(es).view());
    // Três por linha, com quem não cabe contado no fim.
    let mut crowd = hub(nekoyobu_hub::Role::Member);
    let state = &mut crowd.1.lives[0].state;
    let one = state.members[1].clone();
    for number in 10..18 {
        let member = nekoyobu_hub::Member { key: PublicKey([number; 32]), ..one.clone() };
        state.members.push(member);
    }
    state.voices[1].people = state.members.iter().map(|it| it.key).collect();
    let mut third = state.voices[1].clone();
    (third.id, third.name) = (3, "uma conversa de nome comprido".into());
    third.people = vec![PublicKey([2; 32]), PublicKey([3; 32])];
    state.voices.push(third);
    let many = Home { servers: &crowd.0, hubs: &crowd.1, ..there(pt) };
    photo("inicio-grade", true, USUAL, many.view());
    // A conversa de um canal de voz ao lado da chamada, com o menu de alguém.
    let mut voiced = hub(nekoyobu_hub::Role::Owner);
    let live = &mut voiced.1.lives[0];
    live.state.running = "0.15.2".into();
    live.state.approval = Some(true);
    live.state.members[1].hushed = vec![1];
    let talk = nekoyobu_hub::Channel {
        circle: None,
        locked: None,
        id: 50,
        name: "voz".into(),
        keep_days: None,
        last: 9,
        access: None,
        slow: None,
        mode: None,
    };
    live.state.voices[0].talk = Some(talk.clone());
    live.state.voices[1].talk =
        Some(nekoyobu_hub::Channel { id: 51, name: "jogos".into(), last: 4, ..talk });
    let pages = live.state.pages.remove(&1).unwrap();
    live.state.pages.insert(50, pages);
    live.channel = Some(50);
    live.arrange(Some(PublicKey([1; 32])));
    let people = Snapshot {
        people: room(2)
            .people
            .into_iter()
            .zip([2, 3])
            .map(|(person, key)| Person { identity: Some(PublicKey([key; 32])), ..person })
            .collect(),
        ..room(2)
    };
    for (name, t, size, target) in [
        ("voz-com-chat", pt, USUAL, None),
        ("voz-com-chat-menu", pt, USUAL, Some(Target::Person(PeerId(0)))),
        ("voz-com-chat-min-es", es, SMALLEST, None),
    ] {
        let place = Some((0, 1));
        let mini = Mini { place, am_speaking: true, others: &people.people, ..mini(true) };
        let home = Home { servers: &voiced.0, hubs: &voiced.1, mini: Some(mini), ..home(t) };
        let at = Some((420.0, 180.0).into());
        let menu = target.map(|target| (Menu { target, at }, false));
        let view = CallView {
            home,
            server: Some(0),
            side: Some(crate::ui::call::Side::Chat),
            menu,
            ..call(t, &people, &[])
        };
        photo(name, size != SMALLEST, size, view.view());
    }
    // Um bot tocando ao vivo, sem ninguém compartilhar a tela.
    let song = |live, lasts| nekoyobu_hub::Music {
        voice: 1,
        by: PublicKey([2; 32]),
        title: "Rádio Toca".into(),
        sha256: String::new(),
        size: 0,
        lasts,
        at: 0,
        live,
    };
    let (radio, samba) = (song(true, 0), song(false, 214_000));
    for (name, t, size, music) in [
        ("voz-radio", pt, USUAL, (&radio, 0, true)),
        ("voz-musica", pt, USUAL, (&samba, 61_000, false)),
        ("voz-radio-min-es", es, SMALLEST, (&radio, 0, true)),
    ] {
        let home = Home { servers: &voiced.0, hubs: &voiced.1, ..home(t) };
        let view = CallView { home, server: Some(0), music: Some(music), ..call(t, &people, &[]) };
        photo(name, size != SMALLEST, size, view.view());
    }
    voiced.1.page = Some(HubPage::Talk(0));
    let members = hub_view(pt, &voiced.0, &voiced.1);
    let items = members.member_options(0, PublicKey([2; 32]));
    let items = std::iter::once(Item::Profile(PublicKey([2; 32]))).chain(items).collect();
    let menu = crate::ui::menu::view("Leo".into(), items, Some((1000.0, 200.0).into()), USUAL);
    let page = members.view(HubPage::Talk(0));
    photo("servidor-membro-menu", true, USUAL, iced::widget::stack![page, menu].into());
    let ban = members.dialog(HubDialog::Ban(0, PublicKey([2; 32])), None);
    let page = members.view(HubPage::Talk(0));
    photo("servidor-banir", true, USUAL, iced::widget::stack![page, ban].into());
    let (title, items) = members.carry_list(0, PublicKey([2; 32])).unwrap();
    let menu = crate::ui::menu::view(title, items, Some((160.0, 290.0).into()), USUAL);
    let page = members.view(HubPage::Talk(0));
    photo("servidor-mover-para", true, USUAL, iced::widget::stack![page, menu].into());
    let live = members.dialog(HubDialog::CarryLive(0, PublicKey([2; 32]), 2), None);
    let page = members.view(HubPage::Talk(0));
    photo("servidor-mover-transmitindo", true, USUAL, iced::widget::stack![page, live].into());
    // Em uma chamada, entrar em outra pergunta antes.
    for (name, t, dark, size) in
        [("trocar-chamada", pt, true, USUAL), ("trocar-chamada-min-es", es, false, SMALLEST)]
    {
        let (servers, mut hubs) = hub(nekoyobu_hub::Role::Member);
        hubs.going = Some(crate::app::Going::named("Counter-Strike"));
        let home =
            Home { servers: &servers, hubs: &hubs, mini: Some(mini(false)), dark, ..home(t) };
        let ask = home.hub().dialog(HubDialog::Switch, None);
        photo(name, dark, size, iced::widget::stack![home.view(), ask].into());
    }
    // Segurança: o que se liga, o código, as senhas de reserva e o registro.
    let mut staff = hub(nekoyobu_hub::Role::Owner);
    staff.1.page = Some(HubPage::Manage(0));
    let state = &mut staff.1.lives[0].state;
    let rules = nekoyobu_hub::Rules { relay: true, hidden: true, strict: false, guarded: false };
    (state.running, state.rules) = (env!("CARGO_PKG_VERSION").into(), Some(rules));
    state.members[1].guarded = true;
    state.members[2].bot = true;
    for (channel, slow) in state.channels.iter_mut().zip([0, 30, 300]) {
        channel.slow = Some(slow);
    }
    let named =
        |key: u8, name: &str| nekoyobu_hub::Named { key: PublicKey([key; 32]), name: name.into() };
    let deeds = {
        use nekoyobu_hub::Deed;
        let (leo, duda) = (named(2, "Leo"), named(4, "Duda"));
        [
            Deed::Approval { on: true },
            Deed::Slowed { place: "# jogos".into(), seconds: 30 },
            Deed::Deleted { who: leo.clone(), place: "# geral".into() },
            Deed::Hushed { who: duda.clone(), place: None, on: true },
            Deed::Granted { who: leo.clone(), grades: vec!["Moderação".into(), "Jogos".into()] },
            Deed::ChannelRenamed { from: "# bagunça".into(), to: "# memes".into() },
            Deed::Admitted { who: duda },
            Deed::Role { who: leo, role: nekoyobu_hub::Role::Admin },
            Deed::NewDevice,
        ]
    };
    let log = deeds.into_iter().enumerate().map(|(at, deed)| nekoyobu_hub::Record {
        id: 100 - at as i64,
        at: 1_790_000_000_000 - at as u64 * 3_700_000,
        by: if at % 3 == 2 { named(2, "Leo") } else { named(1, "Gabriel") },
        deed,
    });
    state.log = Some((log.collect(), true));
    staff.1.editing = Some(crate::app::Editing::Slow(2));
    photo(
        "seguranca-gerenciar",
        true,
        USUAL,
        hub_view(pt, &staff.0, &staff.1).view(HubPage::Manage(0)),
    );
    let above = |name: &str, dark, size, t, hubs: &Hubs, dialog| {
        let view = hub_view(t, &staff.0, hubs);
        let layers = iced::widget::stack![view.view(HubPage::Manage(0)), view.dialog(dialog, None)];
        photo(name, dark, size, layers.into());
    };
    above("seguranca-registro", true, USUAL, pt, &staff.1, HubDialog::Log);
    above("seguranca-registro-min-es", false, SMALLEST, es, &staff.1, HubDialog::Log);
    let guard: nekoyobu_hub::Guard = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ".parse().unwrap();
    let drawn = iced::widget::qr_code::Data::new(guard.link("Toca dos gatos")).unwrap();
    staff.1.guarding = Some(crate::app::Guarding { guard, picture: drawn });
    above("seguranca-ligar", true, USUAL, pt, &staff.1, HubDialog::Guard);
    above("seguranca-ligar-min-es", false, SMALLEST, es, &staff.1, HubDialog::Guard);
    staff.1.lives[0].state.spare = (1..=8).map(|at| format!("K{at}QW-MR{at}T")).collect();
    above("seguranca-reserva", true, USUAL, pt, &staff.1, HubDialog::Guard);
    staff.1.lives[0].state.phase = nekoyobu_hub::Phase::Guarded;
    staff.1.lives[0].state.channels.clear();
    photo("seguranca-codigo", true, USUAL, hub_view(pt, &staff.0, &staff.1).view(HubPage::Talk(0)));
    let delete = members.dialog(HubDialog::Delete(2), None);
    let page = members.view(HubPage::Talk(0));
    photo("servidor-apagar", true, USUAL, iced::widget::stack![page, delete].into());
    let edit = |text: &str| nekoyobu_hub::Edit {
        at: 1_790_000_900_000,
        text: text.into(),
        signature: String::new(),
    };
    let mut changed = hub(nekoyobu_hub::Role::Admin);
    changed.1.page = Some(HubPage::Talk(0));
    let live = &mut changed.1.lives[0];
    live.state.running = "0.15.3".into();
    let said = live.state.pages.get_mut(&1).unwrap().all.iter_mut().find(|it| it.id == 2);
    said.unwrap().edit = Some(edit("Boa! Domingo às nove, então?"));
    live.state.edits = Some((2, vec![edit("Boa! Domingo às nove, então?")]));
    live.state.version += 1;
    live.arrange(Some(PublicKey([1; 32])));
    live.rewrite_for_photo(2);
    let old = hub_view(pt, &changed.0, &changed.1);
    let edits = old.dialog(HubDialog::Edits(2), None);
    let page = old.view(HubPage::Talk(0));
    photo("servidor-versoes", true, USUAL, iced::widget::stack![page, edits].into());
    photo("servidor-editando", true, USUAL, old.view(HubPage::Talk(0)));
    let small = hub_view(es, &changed.0, &changed.1);
    photo("servidor-editando-min-es", false, SMALLEST, small.view(HubPage::Talk(0)));
    // O jogo aberto, em cima da chamada e do meu perfil. No cartão da sala, quem chamar de novo.
    let game: &'static nekoyobu_video::Game = Box::leak(Box::new(nekoyobu_video::Game {
        source: Source {
            id: SourceId::Window(7),
            name: "Counter-Strike 2".into(),
            size: (1920, 1080),
            hertz: 0,
            process: None,
            is_primary: false,
        },
        program: "cs2".into(),
        running: std::time::Duration::from_secs(4980),
        icon: None,
    }));
    photo("jogo-inicio", true, USUAL, Home { game: Some(game), ..home(pt) }.view());
    let with_game = |t, mini| Home { game: Some(game), mini, ..home(t) };
    photo("jogo-chamada", true, USUAL, with_game(pt, Some(mini(false))).view());
    photo("jogo-min-es", false, SMALLEST, with_game(es, None).view());
    let again =
        CallView { absent: 3, home: with_game(pt, Some(mini(true))), ..call(pt, &alone, &[]) };
    photo("chamar-todos", true, USUAL, again.view());
    let again = CallView { absent: 3, ..call(es, &alone, &[]) };
    photo("chamar-todos-min-es", false, SMALLEST, again.view());
    // A tela que assisto, com a chamada minimizada, e as opções dela.
    let mut shown = tiles();
    shown[0].hushed = true;
    let people = room(4);
    let spot = super::pip::Spot::default();
    let layers = iced::widget::stack![with_game(pt, Some(mini(false))).view()];
    let small = super::pip::view(pt, &shown[0], true, true, spot).unwrap();
    photo("miniatura", true, USUAL, layers.push(small).into());
    let layers = iced::widget::stack![Home { mini: Some(mini(false)), ..home(es) }.view()];
    let small = super::pip::view(es, &shown[0], true, true, spot).unwrap();
    photo("miniatura-min-es", false, SMALLEST, layers.push(small).into());
    let target = super::menu::Target::Tile(Owner::Peer(PeerId(0)));
    let at = Some(iced::Point::new(520.0, 260.0));
    let menu = Some((super::menu::Menu { target, at }, false));
    let options = CallView { tiles: &shown, menu, ..call(pt, &people, &[]) };
    photo("transmissao-opcoes", true, USUAL, options.view());
    let focus = Some(Owner::Peer(PeerId(0)));
    let large = CallView { tiles: &shown, focus, ..call(pt, &people, &[]) };
    photo("transmissao-ampliada", true, USUAL, large.view());
    // Um amigo chamando.
    let called = crate::app::Called {
        key: PublicKey([1; 32]),
        name: "Leo".into(),
        room: "Leo e Gabriel".into(),
        invite: Invite::new(Vec::new()).unwrap(),
        at: std::time::Instant::now(),
    };
    let ring = |t| super::ring::Ring { t, called: &called, index: 1, photo: None };
    let layers = |t| iced::widget::stack![home(t).view()];
    photo("chamando", true, USUAL, layers(pt).push(ring(pt).over()).into());
    photo("chamando-min-es", false, SMALLEST, layers(es).push(ring(es).over()).into());
    photo("chamando-janela", true, super::ring::SIZE, ring(pt).alone());
    // Quem está usando, e o PIN.
    let shown = |id: &str, name: &str, has_pin| crate::app::Shown {
        profile: nekoyobu_storage::profiles::Profile {
            id: id.into(),
            name: name.into(),
            photo: None,
            motion: None,
            has_pin,
        },
        photo: None,
        film: None,
    };
    let mut gate = crate::app::Gate {
        all: vec![shown("", "Gabriel", true), shown("2", "Bia Fernandes", false)],
        ..Default::default()
    };
    photo("perfis", true, USUAL, super::gate::view(pt, true, &gate));
    for (name, t, size) in [("perfis-versao", pt, USUAL), ("perfis-versao-min-es", es, SMALLEST)] {
        let toast = Topic::Update.toast((t.update.ready)("0.21.0"));
        let toast = toast.icon(super::icons::Icon::Refresh).close(Message::DismissNotice);
        let toast =
            toast.action(t.update.install, super::theme::Kind::Primary, Message::InstallUpdate);
        let toast = super::toast::view(vec![toast], &[]);
        photo(
            name,
            true,
            size,
            iced::widget::stack![super::gate::view(t, true, &gate)].push(toast).into(),
        );
    }
    gate.all.push(shown("3", "Trabalho", false));
    gate.managing = true;
    photo("perfis-min-es", false, SMALLEST, super::gate::view(es, false, &gate));
    gate.step = crate::app::Step::Elsewhere;
    photo("perfis-outro-computador", true, USUAL, super::gate::view(pt, true, &gate));
    photo("perfis-outro-computador-min-es", false, SMALLEST, super::gate::view(es, false, &gate));
    gate.typed = "4321".into();
    gate.trouble = Some(nekoyobu_storage::pin::Trouble::Wrong);
    gate.step = crate::app::Step::Pin { id: String::new(), removes: false };
    photo("perfis-pin", true, USUAL, super::gate::view(pt, true, &gate));
    let form = crate::app::PinForm { new: "4321".into(), ..Default::default() };
    let quiet = nekoyobu_storage::Sounds::default();
    let usual = || preferences(pt, Tab::Profile, &quiet, &[]);
    let (listed, guards) = lively_hub();
    let mut guards = guards;
    guards.lives[0].state.rules =
        Some(nekoyobu_hub::Rules { relay: true, hidden: true, strict: false, guarded: true });
    let safe = |t| {
        let base = preferences(t, Tab::Security, &quiet, &[]);
        Preferences { servers: &listed, hubs: &guards, ..base }
    };
    photo("pref-seguranca", true, USUAL, safe(pt).view());
    photo("pref-seguranca-min-es", false, SMALLEST, safe(es).view());
    let asking = Preferences { pin_form: Some(&form), has_pin: true, ..safe(pt) };
    photo("perfis-trocar-pin", true, USUAL, asking.view());
    let form = crate::app::PinForm { old: "4321".into(), drops: true, ..Default::default() };
    let asking = Preferences { pin_form: Some(&form), has_pin: true, ..safe(pt) };
    photo("perfis-tirar-pin", true, USUAL, asking.view());
    photo("pref-seguranca-pin", true, USUAL, Preferences { has_pin: true, ..safe(pt) }.view());
    let smallest = Preferences { has_pin: true, ..safe(es) };
    photo("pref-seguranca-pin-min-es", false, SMALLEST, smallest.view());
    photo("perfis-meu-perfil", true, USUAL, usual().view());
    // Canais com PIN, e os só de alguns.
    let (closed, mut doors) = door_hub();
    let free = doors.lives[0].channel;
    let door = |t, doors: &'static Hubs| {
        let closed: &'static [SavedServer] = Box::leak(closed.clone().into_boxed_slice());
        hub_view(t, closed, doors)
    };
    let fixed = |doors: &Hubs| -> &'static Hubs {
        let (_, mut new) = door_hub();
        new.lives[0].channel = doors.lives[0].channel;
        new.editing = doors.editing;
        new.some.clone_from(&doors.some);
        new.pin.clone_from(&doors.pin);
        new.page = doors.page;
        Box::leak(Box::new(new))
    };
    doors.lives[0].channel = Some(doors.lives[0].state.channels[1].id);
    doors.pin = "1234".into();
    let now = fixed(&doors);
    photo("porta-pin", true, USUAL, door(pt, now).view(HubPage::Talk(0)));
    photo("porta-pin-min-es", false, SMALLEST, door(es, now).view(HubPage::Talk(0)));
    let dialog = HubDialog::Pin(0, Sign::Voice(now.lives[0].state.voices[1].id));
    let below = door(pt, now).view(HubPage::Talk(0));
    photo(
        "porta-voz",
        true,
        USUAL,
        iced::widget::stack![below, door(pt, now).dialog(dialog, None)].into(),
    );
    doors.lives[0].channel = free;
    doors.pin.clear();
    doors.page = Some(HubPage::Manage(0));
    doors.some = vec![PublicKey([1; 32]), PublicKey([2; 32])];
    for (name, channel) in [("porta-gerenciar", 1), ("porta-gerenciar-alguns", 2)] {
        let id = doors.lives[0].state.channels[channel].id;
        doors.editing = Some(crate::app::Editing::Channel(id));
        let now = fixed(&doors);
        photo(name, true, USUAL, door(pt, now).view(HubPage::Manage(0)));
        let small = format!("{name}-min-es");
        photo(&small, false, SMALLEST, door(es, now).view(HubPage::Manage(0)));
    }
    let now = fixed(&doors);
    let below = door(pt, now).view(HubPage::Manage(0));
    let dialog = door(pt, now).dialog(HubDialog::Circle(Sign::Text(1)), None);
    photo("porta-escolher", true, USUAL, iced::widget::stack![below, dialog].into());
    let below = door(es, now).view(HubPage::Manage(0));
    let dialog = door(es, now).dialog(HubDialog::Circle(Sign::Text(1)), None);
    photo("porta-escolher-min-es", false, SMALLEST, iced::widget::stack![below, dialog].into());
    let guide = crate::app::Guide::default();
    let layers = iced::widget::stack![home(pt).view(), guide.view(pt, true, None)];
    photo("guia-nome", true, USUAL, layers.into());
    let named = crate::app::Guide::named();
    let layers = iced::widget::stack![home(pt).view(), named.view(pt, true, None)];
    photo("guia-comeco", true, USUAL, layers.into());
    let layers = iced::widget::stack![home(es).view(), named.view(es, false, None)];
    photo("guia-comeco-min-es", false, SMALLEST, layers.into());
    let wants = Friend {
        name: "Marina Prado".into(),
        code: "9be7-20c4-7f1a-5d33".into(),
        bond: Bond::Wants,
        ..Friend::default()
    };
    let layers =
        iced::widget::stack![home(pt).view(), super::friends::request(pt, (1, &wants), None)];
    photo("pedido-amizade", true, USUAL, layers.into());
    let told = Toast::new(|c| c.accent, (pt.friends.asked_you)("Marina Prado"))
        .icon(super::icons::Icon::Friend)
        .press(Message::DismissNotice)
        .close(Message::DismissNotice);
    let layers = iced::widget::stack![home(pt).view()].push(toast::view(vec![told], &[]));
    photo("pedido-aviso", true, USUAL, layers.into());
    // Banners, amigos ao lado e quem eu silenciei.
    let wide = |shape: crate::portraits::Shape, from: [u8; 3], to: [u8; 3]| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let tall = (480.0 / shape.ratio()) as u32;
        let picture = image::RgbImage::from_fn(480, tall, |x, y| {
            let part = (x + y) as f32 / (480 + tall) as f32;
            image::Rgb(std::array::from_fn(|at| {
                let (one, two) = (f32::from(from[at]), f32::from(to[at]));
                (one + (two - one) * part) as u8
            }))
        });
        let mut file = std::io::Cursor::new(Vec::new());
        picture.write_to(&mut file, image::ImageFormat::Jpeg).unwrap();
        nekoyobu_network::Look { still: Some(file.into_inner().into()), motion: None }
    };
    let mut signed = hub(nekoyobu_hub::Role::Admin);
    signed.1.page = Some(HubPage::Talk(0));
    signed.1.lives[0].state.running = "0.15.4".into();
    let key = signed.1.lives[0].state.key.unwrap();
    let mut faces = Portraits::default();
    let colors = [([90, 20, 160], [250, 90, 60]), ([20, 60, 120], [240, 180, 40])];
    let places = [
        (Sign::Server, colors[0]),
        (Sign::Voice(1), colors[1]),
        (Sign::Voice(2), ([10, 90, 60], [160, 230, 90])),
        (Sign::Text(2), ([200, 200, 220], [250, 250, 255])),
    ];
    for (of, (from, to)) in places {
        faces.set_sign((key, of), wide(crate::portraits::shape_of(of), from, to));
        let face = nekoyobu_hub::Face { still: String::new(), motion: None };
        signed.1.lives[0].state.signs.push((of, face));
    }
    let silenced = [nekoyobu_storage::KnownPerson {
        key: PublicKey([1; 32]).to_string(),
        silenced: true,
        ..Default::default()
    }];
    let banners = HubView {
        portraits: &faces,
        me: Some(PublicKey([3; 32])),
        home: Home {
            portraits: &faces,
            known: &silenced,
            servers: &signed.0,
            hubs: &signed.1,
            ..home(pt)
        },
        ..hub_view(pt, &signed.0, &signed.1)
    };
    photo("servidor-banners", true, USUAL, banners.view(HubPage::Talk(0)));
    photo("servidor-banners-gerenciar", true, USUAL, banners.view(HubPage::Manage(0)));
    signed.1.friends = true;
    let beside = hub_view(pt, &signed.0, &signed.1);
    photo("servidor-amigos", true, USUAL, beside.view(HubPage::Talk(0)));
    let beside = hub_view(es, &signed.0, &signed.1);
    photo("servidor-amigos-min-es", false, SMALLEST, beside.view(HubPage::Talk(0)));
    let heard = Heard { speaking: &speaking, silenced: &[PeerId(0)] };
    let shown = CallView { heard, tiles: &tiles(), ..call(pt, &some, &speaking) };
    photo("palco-silenciado", true, USUAL, shown.view());
    let shown = CallView { heard, ..call(pt, &some, &speaking) };
    photo("chamada-silenciado", true, USUAL, shown.view());
    let mut asking = Hubs { asks_code: true, ..Hubs::default() };
    for (name, asks) in [("servidor-entrar-simples", false), ("servidor-entrar-dono", true)] {
        asking.asks_code = asks;
        let dialog = hub_view(pt, &voiced.0, &asking).dialog(HubDialog::Enter, None);
        photo(name, true, USUAL, iced::widget::stack![home(pt).view(), dialog].into());
    }
    photo("inicio-grade-min-es", false, SMALLEST, Home { t: es, ..many }.view());
    let base = |snapshot| {
        let home = Home { mini: Some(mini(true)), ..there(pt) };
        CallView { server: Some(0), home, ..call(pt, snapshot, &[]) }
    };
    photo("canal-voz-larga", true, WIDE, base(&channel).view());
    let voices = CallView { side: Some(Side::People), ..base(&channel) };
    photo("canal-voz", true, USUAL, voices.view());
    photo("canal-voz-so", true, USUAL, base(&alone).view());
    let telas = tiles();
    photo("canal-voz-telas", true, USUAL, CallView { tiles: &telas, ..base(&channel) }.view());
    let (with_pictures, pictures) = hub_with_pictures();
    let pictures = |t| hub_view(t, &with_pictures, &pictures).view(HubPage::Talk(0));
    photo("servidor-imagens", true, iced::Size::new(1264.0, 1100.0), pictures(pt));
    photo("servidor-imagens-min-en", false, SMALLEST, pictures(en));
    photo("servidor-gerenciar", true, USUAL, view(pt, HubPage::Manage(0)));
    let mut giving = hub(nekoyobu_hub::Role::Owner).1;
    (giving.lives[0].state.running, giving.giving) = ("0.12.1".into(), Some(PublicKey([2; 32])));
    photo("servidor-posse", true, USUAL, hub_view(pt, &servers, &giving).view(HubPage::Manage(0)));
    let (_, mut guest) = hub(nekoyobu_hub::Role::Member);
    guest.address = "turma.exemplo.com".into();
    let state = &mut guest.lives[0].state;
    state.members[0].role = nekoyobu_hub::Role::Member;
    (state.waiting, state.banned) = Default::default();
    let mut joined = servers.clone();
    joined[0].setup.clear();
    photo("servidor-membro", true, USUAL, hub_view(pt, &joined, &guest).view(HubPage::Manage(0)));
    let view_small = hub_view(es, &joined, &guest).view(HubPage::Manage(0));
    photo("servidor-membro-min-es", false, SMALLEST, view_small);
    photo("servidor-gerenciar-min-en", false, SMALLEST, view(en, HubPage::Manage(0)));
    let above = |screen: Element<'static, Message>, dialog| {
        Element::from(iced::widget::stack![screen, dialog])
    };
    let frost = Box::leak(Box::new(blurred(home(pt).view())));
    let (list, mut waiting) = hub(nekoyobu_hub::Role::Member);
    waiting.lives[0].state = nekoyobu_hub::State::default();
    let waiting = hub_view(pt, &list, &waiting).view(HubPage::Talk(0));
    photo("servidor-ligando", true, USUAL, waiting);
    for (name, dialog) in [("entrar", HubDialog::Enter), ("criar", HubDialog::Create)] {
        let dialog = hub_view(pt, &servers, &hubs).dialog(dialog, Some(&*frost));
        photo(&format!("servidor-{name}"), true, USUAL, above(home(pt).view(), dialog));
    }
    let wide = picture((480, 192));
    let (tune, sleeve) = (tune(), picture((112, 112)));
    let shown = |t: &'static Texts, banner, bond| Profile {
        t,
        key: PublicKey([2; 32]),
        name: "Bia Fernandes".into(),
        index: 2,
        photo: portraits().of(None),
        banner,
        effect: None,
        is_me: false,
        is_bot: false,
        screen: None,
        mood: Some(Mood::Busy),
        phrase: None,
        playing: Some((playing(), None)),
        listening: Some((&tune, Some(&sleeve))),
        places: vec![Place {
            server: "Toca dos gatos",
            role: Some(t.hub.admin),
            grades: vec![("guarda", 2), ("mesa", 4)],
        }],
        bond,
        has_friends: true,
        is_blocked: false,
        copied: None,
    };
    for (name, t, dark, size, profile) in [
        ("perfil-amigo", pt, true, USUAL, shown(pt, Some(&wide), Some(Bond::Friends))),
        ("perfil-novo", pt, true, USUAL, shown(pt, None, None)),
        ("perfil-bot", pt, true, USUAL, Profile { is_bot: true, ..shown(pt, None, None) }),
        (
            "perfil-frase",
            pt,
            true,
            USUAL,
            Profile { phrase: Some("Só mais uma partida"), ..shown(pt, Some(&wide), None) },
        ),
        (
            "perfil-frase-longa-min-es",
            es,
            false,
            SMALLEST,
            Profile {
                phrase: Some("Vuelvo a las diez, si el jefe final me deja vivir hoy, amigos"),
                ..shown(es, None, None)
            },
        ),
        (
            "perfil-transmitindo",
            pt,
            true,
            USUAL,
            Profile { screen: Some((PeerId(1), false)), ..shown(pt, None, Some(Bond::Friends)) },
        ),
        ("perfil-min-es", es, false, SMALLEST, shown(es, Some(&wide), None)),
    ] {
        let dialog = super::dialog::over(Some(&*frost), profile.view(), None);
        photo(name, dark, size, above(home(t).view(), dialog));
    }
    let with_servers = Home { servers: &servers, hubs: &hubs, rooms: &saved, ..home(pt) };
    let (now, only) = (1_790_000_400, saved_rooms());
    let spoken = talked();
    let one =
        Home { servers: &joined, hubs: &guest, now, friends: friends(pt, &spoken), ..with_servers };
    let filed = Home { friends: sorted_friends(pt, &spoken), invite: "", ..one };
    photo("inicio-pastas", true, USUAL, filed.view());
    let filed = Home { dark: false, t: es, friends: sorted_friends(es, &spoken), ..filed };
    photo("inicio-pastas-min-es", false, Size::new(1280.0, 720.0), filed.view());
    photo("inicio-desfoque", true, Size::new(1280.0, 1000.0), Home { blurs: true, ..one }.view());
    // No tema todo preto, a tela inicial, um servidor, a chamada e as Preferências.
    for (name, view) in [
        ("oled-inicio", one.view()),
        ("oled-servidor", hub_view(pt, &servers, &hubs).view(HubPage::Talk(0))),
        ("oled-chamada", call(pt, &some, &speaking).view()),
        ("oled-aparencia", preferences(pt, Tab::Look, &sounds, &devices).view()),
    ] {
        let shot = simulate(view, USUAL).snapshot(&theme::new(Tone::Oled)).unwrap();
        assert!(!wanted(name) || shot.matches_image(folder.join(name)).unwrap());
    }
    photo("inicio-conversas", true, USUAL, one.view());
    photo(
        "inicio-conversas-min-es",
        false,
        SMALLEST,
        Home { rooms: &only[..1], t: es, ..one }.view(),
    );
    photo("inicio-servidores", true, USUAL, with_servers.view());
    photo("pref-perfil", true, USUAL, preferences(pt, Tab::Profile, &sounds, &devices).view());
    let mine = Preferences {
        in_call: true,
        bad_photo: true,
        ..preferences(es, Tab::Profile, &sounds, &devices)
    };
    photo("pref-perfil-min-es", false, SMALLEST, mine.view());
    let carried = Carry::Saved { code: "K7QW-MRT4-XH2P-ZN8C".into(), copied: None, links: false };
    let file = std::sync::Arc::default();
    let opening = Carry::Opening { file, code: "K7QW".into(), is_wrong: true };
    let page =
        |t, carrying| Preferences { carrying, ..preferences(t, Tab::Profile, &sounds, &devices) };
    photo("pref-perfil-salvo", true, USUAL, page(pt, &carried).view());
    photo("pref-perfil-abrindo-en", false, USUAL, page(en, &opening).view());
    const TALL: Size = Size::new(1280.0, 1400.0);
    let (main, guest) = (computers(true), computers(false));
    let of = |t, computers| Preferences { computers, ..page(t, &Carry::Idle) };
    photo("computadores", true, TALL, of(pt, &main).view());
    photo("computadores-outro-es", false, TALL, of(es, &guest).view());
    let over = Some((nekoyobu_window::Corner::TopRight, 70));
    for (name, t, size) in [
        ("pref-overlay", pt, USUAL),
        ("pref-overlay-larga-en", en, WIDE),
        ("pref-overlay-min-es", es, SMALLEST),
    ] {
        let page = Preferences { overlay: over, ..preferences(t, Tab::Games, &sounds, &devices) };
        photo(name, true, size, page.view());
    }
    let talking = [(0, None, "Gabriel"), (1, None, "Leo"), (2, None, "Um nome comprido demais")];
    for (name, dark, people) in [("overlay", true, 3), ("overlay-clara", false, 1)] {
        let some = talking.iter().take(people).copied().collect();
        photo(name, dark, super::overlay::size(people), super::overlay::view(some, portraits()));
    }
    let naming = Carry::Naming("Notebook".into());
    photo("computadores-nome", true, TALL, page(pt, &naming).view());
    let linked = Carry::Saved { code: "K7QW-MRT4-XH2P-ZN8C".into(), copied: None, links: true };
    photo("computadores-codigo", true, TALL, page(pt, &linked).view());
    let ask = super::preferences::unlink(pt, (PublicKey([2; 32]), "Notebook da sala"), None);
    let layers = iced::widget::stack![of(pt, &main).view(), ask];
    photo("computadores-desvincular", true, USUAL, layers.into());
    let out = crate::app::Gate { step: crate::app::Step::Unlinked, ..Default::default() };
    photo("computadores-fora", true, USUAL, super::gate::view(pt, true, &out));
    photo("computadores-fora-min-es", false, SMALLEST, super::gate::view(es, false, &out));
    photo("inicio-sem-nome", true, USUAL, Home { nickname: "", ..home(pt) }.view());
    let about = preferences(pt, Tab::Updates, &sounds, &devices);
    let about = Preferences { update: &ready, in_call: true, ..about };
    photo("pref-sobre", true, USUAL, about.view());
    for (name, status) in [
        ("versao-achada", Status::Found("0.9.0".into())),
        ("versao-vindo", Status::Downloading("0.9.0".into(), 42)),
    ] {
        let page = preferences(pt, Tab::Updates, &sounds, &devices);
        photo(name, true, USUAL, Preferences { update: &status, ..page }.view());
    }
    let draft = draft();
    let cut = crate::portraits::Cut { x: 0.62, y: 0.4, zoom: 160, ..Default::default() };
    photo("recorte", true, USUAL, super::crop::view(pt, (&draft, cut), (None, None), None));
    let wide = crate::portraits::Cut::new(crate::portraits::Shape::Wide);
    photo("recorte-banner", true, USUAL, super::crop::view(pt, (&draft, wide), (None, None), None));
    let channel = |is_voice| Some(super::crop::Channel { name: "Counter-Strike".into(), is_voice });
    let strip = crate::portraits::Cut::new(crate::portraits::Shape::Strip);
    photo(
        "recorte-canal",
        true,
        USUAL,
        super::crop::view(pt, (&draft, strip), (channel(true), None), None),
    );
    let glued = crate::portraits::Cut::new(crate::portraits::Shape::Sticker);
    let look = crate::stickers::Look { form: crate::stickers::Form::Rounded, outline: true };
    let sample = crate::stickers::make(&draft, glued, look, 180);
    let sample = Some(Handle::from_rgba(180, 180, sample.into_raw()));
    let mut making = picker::Making::default();
    (making.look, making.sample) = (look, sample);
    for (name, t, dark, size) in
        [("sticker", pt, true, USUAL), ("sticker-min-es", es, false, SMALLEST)]
    {
        let view = super::crop::view(t, (&draft, glued), (None, Some(&making)), None);
        photo(name, dark, size, view);
    }
    let away = crate::portraits::Cut { zoom: 30, x: 0.0, ..strip }.inside(draft.size);
    photo(
        "recorte-canal-longe-min-es",
        false,
        SMALLEST,
        super::crop::view(es, (&draft, away), (channel(false), None), None),
    );
    photo(
        "recorte-min-es",
        false,
        SMALLEST,
        super::crop::view(es, (&draft, cut), (None, None), None),
    );
    photo(
        "inicio-min-es",
        false,
        SMALLEST,
        Home { dark: false, bad_invite: true, ..home(es) }.view(),
    );
    photo("lobby", true, USUAL, lobby(pt, &devices).view());
    let usual = lobby(pt, &devices);
    photo("lobby-guardar", true, USUAL, usual.view());
    let usual = lobby(es, &devices);
    photo("lobby-guardar-min-es", false, SMALLEST, usual.view());
    let joining = Lobby { creating: false, owns: false, ..lobby(pt, &devices) };
    photo("lobby-entrar", true, USUAL, joining.view());
    photo("lobby-camera", true, USUAL, Lobby { camera_on: true, ..joining }.view());
    let silent = Lobby { has_microphone: false, ..lobby(en, &devices) };
    photo("lobby-min-en", false, SMALLEST, silent.view());
    photo("vazia", true, USUAL, call(pt, &alone, &[]).view());
    let light = CallView { dark: false, copied: true, ..call(es, &alone, &[]) };
    photo("vazia-min-es", false, SMALLEST, light.view());
    photo("chamada", true, USUAL, call(pt, &some, &speaking).view());
    let menu = |target, x, y| Some((Menu { target, at: Some(iced::Point::new(x, y)) }, false));
    let louder = CallView {
        menu: menu(Target::Person(PeerId(0)), 700.0, 330.0),
        ..call(pt, &some, &speaking)
    };
    photo("chamada-volume", true, USUAL, louder.view());
    // Eu e a segunda pessoa com o áudio reduzido, e o menu que faz isso.
    let mut lower = room(4);
    lower.people[1].reduced = 75;
    lower.people[1].returning = false;
    lower.people[1].connected = true;
    let mut mute = MuteState::default();
    mute.reduce(50);
    let sharing = Some(Some(false));
    let tiles_now = tiles();
    let view = CallView { sharing, share_menu: true, ..call(pt, &lower, &[]) };
    photo("compartilhar-opcoes", true, USUAL, view.view());
    let view = CallView { sharing, share_menu: true, ..call(es, &lower, &[]) };
    photo("compartilhar-opcoes-min-es", true, SMALLEST, view.view());
    let view = CallView { mute, sharing, audio_menu: true, ..call(pt, &lower, &[]) };
    photo("audio-reduzido", true, USUAL, view.view());
    let view = CallView { mute, sharing, tiles: &tiles_now, ..call(pt, &lower, &[]) };
    photo("audio-reduzido-palco", true, USUAL, view.view());
    let view = CallView { dark: false, mute, sharing, audio_menu: true, ..call(es, &lower, &[]) };
    photo("audio-reduzido-min-es", false, SMALLEST, view.view());
    let mut chat = busy_chat();
    chat.write("Mensagem que estou escrevendo");
    let late = Snapshot { undelivered: vec![(1, PeerId(1))], ..room(4) };
    let talking = CallView { side: Some(Side::Chat), chat: &chat, ..call(pt, &late, &speaking) };
    photo("chat", true, USUAL, talking.view());
    let linked = linked_chat();
    let view = || CallView { side: Some(Side::Chat), chat: &linked, ..call(pt, &late, &speaking) };
    let mut screen = simulate(view().view(), USUAL);
    let at = iced::Point::new(1130.0, 330.0);
    screen.point_at(at);
    let moved = iced::mouse::Event::CursorMoved { position: at };
    let _ = screen.simulate([iced::Event::Mouse(moved)]);
    let shot = screen.snapshot(&theme::new(Tone::Dark)).unwrap();
    assert!(!wanted("chat-link") || shot.matches_image(folder.join("chat-link")).unwrap());
    let mut linked = linked_chat();
    linked.lines[0].preview.as_mut().unwrap().picture = None;
    let view =
        CallView { dark: false, side: Some(Side::Chat), chat: &linked, ..call(es, &late, &[]) };
    photo("chat-link-min-es", false, SMALLEST, view.view());
    let (mut files, transfers) = files_chat();
    let sharing = Snapshot { transfers, ..room(4) };
    let view = CallView { side: Some(Side::Chat), chat: &files, ..call(pt, &sharing, &[]) };
    photo("arquivos", true, Size::new(1280.0, 1000.0), view.view());
    // Imagens aparecem na conversa, sem precisar aceitar.
    let mut album = files_chat().0;
    album.lines.drain(..2);
    for (line, size) in album.lines.iter_mut().zip([(480, 270), (300, 900)]) {
        let file = &mut line.files[0];
        file.picture = Some(Picture::Ready(picture(size), size));
    }
    let view = CallView { side: Some(Side::Chat), chat: &album, ..call(pt, &sharing, &[]) };
    photo("imagens", true, USUAL, view.view());
    let (films, transfers) = films_chat();
    let coming = Snapshot { transfers, ..room(4) };
    let view = || CallView { side: Some(Side::Chat), chat: &films, ..call(pt, &coming, &[]) };
    photo("videos", true, USUAL, view().view());
    // Com o mouse em cima, aparecem os botões, e a dica do que está embaixo dele.
    for (name, x, y) in [("mouse-video", 1180.0, 450.0), ("mouse-dica", 756.0, 26.0)] {
        let mut screen = simulate(view().view(), USUAL);
        let at = iced::Point::new(x, y);
        screen.point_at(at);
        let moved = iced::mouse::Event::CursorMoved { position: at };
        let _ = screen.simulate([iced::Event::Mouse(moved)]);
        let shot = screen.snapshot(&theme::new(Tone::Dark)).unwrap();
        assert!(!wanted(name) || shot.matches_image(folder.join(name)).unwrap());
    }
    let film = films.lines[1].files[0].id;
    let view = CallView { menu: menu(Target::File(film), 1100.0, 500.0), ..view() };
    photo("videos-opcoes", true, USUAL, view.view());
    album.enlarged = Some(album.lines[1].files[0].id);
    let view = CallView { side: Some(Side::Chat), chat: &album, ..call(pt, &sharing, &[]) };
    photo("imagens-ampliada", true, USUAL, view.view());
    files.lines.drain(..3);
    for (name, size) in [("mapa.zip", 50_541_363), ("anotações da campanha.txt", 1_200)] {
        files.files.push(Attachment { path: name.into(), name: name.into(), size, picture: None });
    }
    let view =
        CallView { dark: false, side: Some(Side::Chat), chat: &files, ..call(es, &sharing, &[]) };
    photo("arquivos-min-es", false, SMALLEST, view.view());
    // Amigos: a lista, a conversa e a chamada com ela ao lado.
    fn amid<'a>(rooms: &'a [SavedRoom], all: &'a Circle) -> Home<'a> {
        let t = Language::PortugueseBrazil.texts();
        Home { invite: "", rooms, friends: friends(t, all), ..home(t) }
    }
    fn amid_es(all: &Circle) -> Home<'_> {
        let t = Language::Spanish.texts();
        Home { friends: friends(t, all), ..home(t) }
    }
    let mut all = circle();
    // Um joga, outro está ocupado e o terceiro, ausente.
    let moods = [Mood::Online, Mood::Busy, Mood::Away];
    for (index, mood) in (1..=3_u8).zip(moods) {
        if let Some(live) = all.lives.get_mut(&PublicKey([index; 32])) {
            live.snapshot.people = vec![person(PeerId(index.into()), "Leo")];
            let person = &mut live.snapshot.people[0];
            person.mood = mood;
            person.playing = (index == 1).then(|| playing().clone());
            person.phrase =
                if index == 2 { "Só mais uma partida e já vou".into() } else { String::new() };
        }
    }
    photo("amigos", true, USUAL, amid(&saved, &all).view());
    for (name, t, dark, size) in [
        ("amigos-em-outro", Language::PortugueseBrazil.texts(), true, USUAL),
        ("amigos-em-outro-min-es", Language::Spanish.texts(), false, SMALLEST),
    ] {
        let friends = FriendsView { elsewhere: true, ..friends(t, &all) };
        photo(name, dark, size, Home { friends, dark, ..home(t) }.view());
    }
    // Os status, no meu cartão.
    let t = Language::PortugueseBrazil.texts();
    let (wide, game) = (picture((480, 192)), game_icon());
    let mine = |t: &'static Texts, at, banner| {
        let me = Profile {
            name: "Gabriel".into(),
            index: 0,
            is_me: true,
            photo: portraits().of(None),
            banner,
            mood: Some(Mood::Busy),
            phrase: Some("Só mais uma partida"),
            playing: Some((playing(), None)),
            listening: Some((&tune, Some(&sleeve))),
            ..stranger(t, false)
        };
        super::menu::card(me.small(Some(super::profile::Mine { chosen: Mood::Busy, at })), at)
    };
    let mut quiet = MuteState::new(true);
    let me = Home { mood: Mood::Busy, mute: quiet, ..amid(&saved, &all) };
    let at = Some(iced::Point::new(60.0, 740.0));
    let list = mine(t, at, Some(&wide));
    // A miniatura de um amigo, ao lado dele na lista.
    let target =
        iced::Rectangle::new(iced::Point::new(1000.0, 200.0), iced::Size::new(270.0, 52.0));
    for (name, dark, tune) in [
        ("cartao", true, Some((&tune, Some(&sleeve)))),
        ("cartao-clara", false, Some((&tune, None))),
        ("cartao-sem-musica", true, None),
    ] {
        let card = Profile {
            banner: Some(&wide),
            mood: Some(Mood::Online),
            playing: tune.is_none().then(|| (playing(), Some(&game))),
            listening: tune,
            ..stranger(t, false)
        };
        let card = super::peek::float(card.small(None), super::peek::Spot::Beside(target));
        let back = Home { dark, ..amid(&saved, &all) };
        photo(name, dark, USUAL, iced::widget::stack![back.view(), card].into());
    }
    photo("status", true, USUAL, iced::widget::stack![me.view(), list].into());
    quiet.toggle_deafen();
    let phrase = "Vuelvo a las diez, espérame";
    let small = Home { mood: Mood::Away, phrase, mute: quiet, dark: false, ..amid_es(&all) };
    let list = mine(Language::Spanish.texts(), at, None);
    photo("status-min-es", false, SMALLEST, iced::widget::stack![small.view(), list].into());
    photo("larga-amigos", true, WIDE, amid(&saved, &all).view());
    all.trouble = Some(Trouble::BadId);
    photo("amigos-min-es", false, SMALLEST, Home { dark: false, ..amid_es(&all) }.view());
    all.trouble = None;
    let leo = PublicKey([1; 32]);
    all.asking = Some((code(leo), Doubt::Block));
    photo("amigos-bloquear", true, USUAL, amid(&saved, &all).view());
    all.asking = Some((code(leo), Doubt::Erase));
    photo("amigos-apagar", true, USUAL, amid(&saved, &all).view());
    photo("amigos-apagar-min-es", false, SMALLEST, Home { dark: false, ..amid_es(&all) }.view());
    all.asking = None;
    all.open = Some(leo);
    let talk = &mut all.lives.get_mut(&leo).unwrap().talk;
    talk.chat.choose(Recipient { id: Some(PeerId(1)), name: "Leo".into() });
    let said = |author, name: &str, text: &str| Line {
        author,
        name: name.into(),
        private: true,
        text: text.into(),
        time: Some((21, 7)),
        since: None,
        at: std::time::Instant::now(),
        files: Vec::new(),
        number: 0,
        preview: None,
        waits_for: None,
        seems_late: None,
    };
    talk.chat.add(said(Author::Peer(PeerId(1)), "Leo", "Bora jogar hoje?"));
    talk.chat.add(said(Author::Me(1), "Leo", "Bora! Abro a sala às nove."));
    let old = Line {
        since: Some(1_790_000_000),
        time: None,
        files: vec![FileCard {
            id: FileId { owner: Some(crate::past::OLD), number: 1 },
            name: "mapa.png".into(),
            size: 2_400_000,
            from: "Leo".into(),
            picture: None,
            mine: None,
            passing: false,
        }],
        ..said(Author::Peer(PeerId(1)), "Leo", "Olha onde eu parei")
    };
    talk.chat.precede(&[old]);
    let late = said(Author::Me(0), "Leo", "Você está aí?");
    talk.chat.add(Line { waits_for: Some("Leo".into()), ..late });
    for words in ["1", "2", "**3** e pronto"] {
        talk.chat.add(said(Author::Me(0), "Leo", words));
    }
    photo("amigos-conversa", true, USUAL, amid(&saved, &all).view());
    all.is_large = true;
    photo("amigos-chat", true, USUAL, amid(&saved, &all).view());
    // Os efeitos em volta da foto: na chamada, no perfil e onde se escolhe.
    let mut around = Portraits::default();
    for (index, ready) in (0..).zip(crate::effect::Ready::ALL) {
        let made = ready.made().unwrap();
        let look = nekoyobu_network::Look {
            still: Some(made.photo.into()),
            motion: made.motion.map(Into::into),
        };
        around.set_effect((index > 0).then(|| PeerId(index - 1)), look);
    }
    let around: &Portraits = Box::leak(Box::new(around));
    let there = room(4);
    let usual = tiles().remove(1);
    let names = [None, Some(0), Some(1), Some(2), Some(3)];
    let present: Vec<_> = names
        .map(|id| Tile {
            owner: Owner::Person(id.map(PeerId)),
            name: "Leo".into(),
            ..usual.clone()
        })
        .into();
    let worn = CallView { portraits: around, tiles: &present, ..call(pt, &there, &[]) };
    photo("efeitos-chamada", true, USUAL, worn.view());
    for (index, name) in (0..).zip(["fogo", "neve", "petalas"]) {
        let effect = around.effect((index > 0).then(|| PeerId(index - 1)));
        let who = || Profile { effect, banner: Some(&wide), ..stranger(pt, false) };
        let corner = super::peek::Spot::At(Some((20.0, 20.0).into()));
        let small = super::peek::float(who().small(None), corner);
        let card = super::dialog::over(None, who().view(), Some(Message::Never));
        let both = iced::widget::stack![card, small];
        photo(&format!("efeitos-perfil-{name}"), true, USUAL, both.into());
    }
    for (name, t, dark, size) in
        [("efeitos-escolher", pt, true, USUAL), ("efeitos-escolher-min-es", es, false, SMALLEST)]
    {
        let page = preferences(t, Tab::Profile, &sounds, &devices);
        let page = Preferences { portraits: around, dark, ..page };
        photo(name, dark, size, page.view());
    }
    photo("amigos-chat-largo", true, WIDE, amid(&saved, &all).view());
    photo("amigos-chat-min-es", false, SMALLEST, Home { dark: false, ..amid_es(&all) }.view());
    all.is_large = false;
    let side = Some(Side::Friends);
    let beside = CallView { side, friends: friends(pt, &all), ..call(pt, &some, &speaking) };
    photo("chamada-amigos", true, USUAL, beside.view());
    all.open = Some(PublicKey([3; 32]));
    photo("amigos-conversa-min-es", false, SMALLEST, Home { dark: false, ..amid_es(&all) }.view());
    let off = FriendsView { is_on: false, ..friends(pt, &all) };
    photo("amigos-desligada", true, USUAL, Home { friends: off, ..home(pt) }.view());
    // O firewall bloqueando, e uma rede restrita.
    let page = Preferences {
        devices: Lobby { firewall: Firewall::Blocked, ..lobby(pt, &devices) },
        nat: Some(NatTest::Done(Nat::Strict)),
        ..preferences(pt, Tab::Connection, &sounds, &devices)
    };
    photo("firewall-pref", true, USUAL, page.view());
    // O menu do ícone ao lado do relógio, na janela dele.
    for (name, mute, is_dark) in [
        ("bandeja", None, true),
        ("bandeja-chamada", Some(MuteState::new(false)), true),
        ("bandeja-chamada-es", Some(MuteState::new(true)), false),
    ] {
        let menu = crate::tray::menu(if is_dark { pt } else { es }, mute, true);
        photo(name, is_dark, super::tray::size(&menu), super::tray::view(menu));
    }
    // Privacidade, denúncia e termos.
    let (log, about) = threat();
    let logs = [log.clone(), crate::journal::CallLog { room: "Toca".into(), ..log.clone() }];
    let blocked = [(PublicKey([9; 32]), "Eva".to_owned())];
    let filled = Safety { calls: Some(&logs), blocked: &blocked, friends: true, approval: true };
    let page =
        |t, safety| Preferences { safety, ..preferences(t, Tab::Privacy, &sounds, &devices) };
    photo("privacidade", true, Size::new(1280.0, 1000.0), page(pt, filled).view());
    photo("privacidade-larga", true, WIDE, page(pt, filled).view());
    let many = vec![log.clone(); 9];
    let lots = Safety { calls: Some(&many), ..filled };
    photo("privacidade-muitas", true, Size::new(1280.0, 1000.0), page(pt, lots).view());
    photo("privacidade-todas", true, USUAL, safety::all_calls(pt, &many, None));
    photo("privacidade-todas-min-es", false, SMALLEST, safety::all_calls(es, &many, None));
    photo("sobre", true, USUAL, preferences(pt, Tab::About, &sounds, &devices).view());
    let nothing = Safety { calls: Some(&[]), blocked: &[], friends: true, approval: true };
    photo("privacidade-min-es", false, SMALLEST, page(es, nothing).view());
    let draft = safety::Draft { log, about, blocks: true };
    photo("denuncia", true, USUAL, safety::report(pt, &draft, None));
    photo("denuncia-min-es", false, SMALLEST, safety::report(es, &draft, None));
    photo("termos", true, USUAL, safety::terms(pt, true));
    photo("termos-min-es", false, SMALLEST, safety::terms(es, false));
    // Texto e imagens em uma mensagem só, e as que ainda não foram, à vista antes de enviar.
    let (mut group, transfers) = groups_chat();
    let grouped = Snapshot { transfers, ..room(4) };
    let tall = Size::new(1280.0, 1000.0);
    for (name, count, size) in
        [("anexos-uma", 1, tall), ("anexos-dez", 10, tall), ("anexos-min", 10, SMALLEST)]
    {
        group.files = sketches(count);
        let view = CallView { side: Some(Side::Chat), chat: &group, ..call(pt, &grouped, &[]) };
        photo(name, true, size, view.view());
    }
    let view = CallView { dropping: true, ..call(pt, &some, &[]) };
    photo("arquivos-soltar", true, USUAL, view.view());
    let mut unread = Chat::default();
    for _ in 0..12 {
        unread.announce("Privada de Ana Clara".into(), "Já volto pro microfone.");
    }

    let closed = CallView { chat: &unread, ..call(pt, &some, &speaking) };
    photo("chat-aviso", true, USUAL, closed.view());
    unread.read();
    unread.choose(Recipient { id: Some(PeerId(9)), name: "Duda".into() });
    let lost = CallView {
        dark: false,
        side: Some(Side::Chat),
        chat: &unread,
        ..call(es, &some, &speaking)
    };
    photo("chat-min-es", false, SMALLEST, lost.view());
    let (searching, none) = (CameraPage::default(), CameraPage { cameras: Some(Vec::new()) });
    let choosing = CallView { camera: Some(&none), ..call(pt, &some, &speaking) };
    photo("camera-nenhuma", true, USUAL, choosing.view());
    let choosing = CallView { dark: false, camera: Some(&searching), ..call(es, &some, &[]) };
    photo("camera-min-es", false, SMALLEST, choosing.view());
    // O caso mais apertado: tudo ligado na menor janela.
    let crowded =
        CallView { camera_on: true, sharing: Some(Some(false)), ..call(en, &some, &speaking) };
    photo("barra-min-en", true, SMALLEST, crowded.view());
    photo("barra", true, USUAL, CallView { camera_on: true, ..call(pt, &some, &[]) }.view());
    let mut mute = MuteState::default();
    mute.toggle_deafen();
    let missing =
        CallView { mute, am_speaking: false, has_microphone: false, ..call(en, &full, &speaking) };
    photo("chamada-min-en", true, SMALLEST, missing.view());
    let asking = CallView {
        dark: false,
        question: Some(Question::Remove(PeerId(0))),
        ..call(pt, &some, &speaking)
    };
    photo("encerrar", false, USUAL, asking.view());
    let entering = Snapshot { phase: Phase::Entering, ..room(0) };
    photo("entrando", true, USUAL, call(pt, &entering, &[]).view());
    photo("pref-voz", true, USUAL, preferences(pt, Tab::Voice, &sounds, &devices).view());
    let keys = preferences(pt, Tab::Keys, &sounds, &devices);
    photo("pref-atalhos", true, USUAL, keys.view());
    let keys = Preferences {
        shortcuts: Box::leak(Box::new(Shortcuts { push_to_talk: true, ..Shortcuts::default() })),
        recording: Some(Action::Talk),
        robbed: Some(Action::ToggleMic),
        ..preferences(es, Tab::Keys, &sounds, &devices)
    };
    photo("pref-atalhos-min-es", false, SMALLEST, keys.view());
    let mut push = MuteState::default();
    push.set_push_to_talk(true);
    push.hold_to_talk(true);
    photo("barra-falando", true, USUAL, CallView { mute: push, ..call(pt, &some, &[]) }.view());
    photo("pref-sons", false, USUAL, preferences(es, Tab::Sounds, &sounds, &devices).view());
    let look = preferences(en, Tab::Look, &sounds, &devices);
    photo("pref-visual", true, SMALLEST, look.view());
    let answer = ServersTest::Done(vec![true, false]);
    let tested = Preferences {
        servers_test: Some(&answer),
        ..preferences(pt, Tab::Connection, &sounds, &devices)
    };
    photo("pref-conexao", true, USUAL, tested.view());
    photo(
        "pref-conexao-min",
        false,
        SMALLEST,
        preferences(es, Tab::Connection, &sounds, &devices).view(),
    );

    let page = share_page(Kinds::Windows, Some(SourceId::Window(3)));
    photo("tela-janelas", true, Size::new(1264.0, 1000.0), share(pt, &page).view());
    photo("tela-janelas-min-es", false, SMALLEST, share(es, &page).view());
    let mut page = share_page(Kinds::Region, Some(SourceId::Monitor(1)));
    page.update(ShareMessage::Region(Region { x: 0.2, y: 0.3, width: 0.5, height: 0.4 }));
    page.update(ShareMessage::Sound(SoundChoice::Programs));
    page.update(ShareMessage::Program(4, true));
    let mut linux = Page::new(SharedSound::Window, None);
    let picked = |sources| {
        let programs = vec![(4, "Firefox".into())];
        ShareMessage::Found(Found { sources, sound: true, programs, system_picks: true })
    };
    linux.update(picked(Vec::new()));
    linux.update(ShareMessage::Refused("org.freedesktop.portal.ScreenCast".into()));
    photo("tela-linux-vazia", false, SMALLEST, share(es, &linux).view());
    let source = |id| Choosable {
        source: Source {
            id,
            name: String::new(),
            size: (1920, 1080),
            hertz: 0,
            process: None,
            is_primary: false,
        },
        picture: Some(picture((480, 270))),
    };
    linux.update(picked(vec![source(SourceId::Window(2)), source(SourceId::Monitor(1))]));
    linux.update(ShareMessage::Sound(SoundChoice::Programs));
    photo("tela-linux", true, USUAL, share(pt, &linux).view());
    photo("tela-regiao", true, Size::new(1264.0, 1500.0), share(pt, &page).view());
    let mut shown = tiles();
    shown[0].watchers = vec![None, Some(PeerId(1))];
    let mut watched = tiles();
    watched[2].viewers = 2;
    watched[2].watchers = vec![Some(PeerId(0)), Some(PeerId(1))];
    let staged = |focus, shown| CallView {
        tiles: shown,
        focus,
        sharing: Some(Some(false)),
        ..call(pt, &some, &speaking)
    };
    photo("palco", true, USUAL, staged(None, &shown).view());
    photo("palco-min", true, SMALLEST, staged(None, &shown).view());
    let leo = Some(Owner::Peer(PeerId(0)));
    photo("palco-destaque", true, USUAL, staged(leo, &shown).view());
    photo("palco-destaque-min", true, SMALLEST, staged(leo, &shown).view());
    let options =
        CallView { menu: menu(Target::Tile(Owner::Me), 1270.0, 700.0), ..staged(None, &watched) };
    photo("palco-opcoes", true, USUAL, options.view());
    let options = CallView {
        menu: menu(Target::Tile(Owner::Peer(PeerId(0))), 400.0, 200.0),
        ..staged(leo, &shown)
    };
    photo("palco-opcoes-min", true, SMALLEST, options.view());
    let mut loud = shown.clone();
    loud[0].volume = Some(150);
    let options = |dark, size: Size| {
        let options = CallView {
            menu: menu(Target::Tile(Owner::Peer(PeerId(0))), 400.0, 160.0),
            ..staged(None, &loud)
        };
        photo(if dark { "volume" } else { "volume-claro" }, dark, size, options.view());
    };
    options(true, USUAL);
    options(false, USUAL);
    let mut sized = tiles();
    sized[0].size = 2.4;
    let camera = |owner, name: &str| Tile {
        owner,
        name: name.into(),
        volume: Some(100),
        ..tiles().remove(1)
    };
    let extra = [
        camera(Owner::Camera(None), "Gabriel"),
        camera(Owner::Camera(Some(PeerId(2))), "Ana Clara"),
    ];
    sized.extend(extra.clone());
    photo("palco-tamanhos", true, USUAL, staged(None, &sized).view());
    let mut faces = extra.to_vec();
    faces.extend(
        [(0, "Leo"), (1, "Bia"), (3, "Mateus")].map(|(id, name)| Tile {
            screen: None,
            ..camera(Owner::Person(Some(PeerId(id))), name)
        }),
    );
    let only = CallView { sharing: None, camera_on: true, ..staged(None, &faces) };
    photo("palco-cameras", true, USUAL, only.view());
    let mine = CallView { dark: false, sharing: Some(Some(true)), ..staged(None, &watched[2..]) };
    photo("palco-minha", false, USUAL, mine.view());
    let full = CallView { full_screen: Some(true), ..staged(leo, &shown) };
    photo("palco-cheia", true, USUAL, full.view());
    photo("palco-cheia-min", true, SMALLEST, CallView { t: es, ..full }.view());
    photo("pref-transmissao", true, USUAL, preferences(pt, Tab::Stream, &sounds, &devices).view());

    let mut busy = room(4);
    let panel =
        CallView { side: Some(Side::People), leave_menu: true, ..call(pt, &busy, &speaking) };
    photo("painel", true, Size::new(1280.0, 1300.0), panel.view());
    let mut quiet = MuteState::default();
    quiet.toggle_mic();
    let small = |hovered| Float {
        nickname: "Gabriel",
        snapshot: &some,
        tiles: &[],
        faces: &[],
        shows: None,
        heard: Heard { speaking: &speaking, silenced: &[] },
        am_speaking: false,
        mute: quiet,
        portraits: portraits(),
        hovered,
    };
    photo("flutuante", true, super::float::USUAL, small(false).view());
    let crowd = Float { snapshot: &room(14), ..small(false) };
    photo("flutuante-cheia", true, super::float::SMALLEST, crowd.view());
    photo("flutuante-mouse", true, super::float::SMALLEST, small(true).view());
    let owner = Snapshot { is_host: false, ..room(2) };
    let tall = CallView { side: Some(Side::People), ..call(pt, &owner, &speaking) };
    photo("painel-dono", true, Size::new(1000.0, 1000.0), tall.view());
    busy.phase = Phase::Reconnecting;
    busy.is_host = false;
    let small = CallView { dark: false, side: Some(Side::People), ..call(es, &busy, &speaking) };
    photo("painel-min-es", false, SMALLEST, small.view());
    let mut wide = room(0);
    wide.reach = Reach::MeetingDown;
    photo("vazia-bloqueada-min", true, SMALLEST, call(pt, &wide, &[]).view());
    wide.reach = Reach::Meeting;
    let met = wide.invite.as_mut().unwrap();
    met.server = Some("turma.exemplo.workers.dev".into());
    photo("vazia-encontro", true, USUAL, call(pt, &wide, &[]).view());
    wide.invite = None;
    wide.reach = Reach::Checking;
    photo("vazia-preparando", true, USUAL, call(pt, &wide, &[]).view());
}

/// Quem está ausente ou ocupado se lê na lista de membros. Quem está online tem só a bolinha.
#[test]
fn members_tell_how_they_are() {
    let (servers, mut hubs) = lively_hub();
    let leo = |hubs: &mut Hubs, mood, online| {
        (hubs.lives[0].state.members[1].mood, hubs.lives[0].state.members[1].online) =
            (mood, online);
    };
    for language in Language::ALL {
        let t = language.texts();
        let has = |hubs: &Hubs, words: &str| {
            let page = hub_view(t, &servers, hubs).view(HubPage::Talk(0));
            simulate(page, USUAL).find(words).is_ok()
        };
        for (mood, words) in [(Mood::Away, t.moods.away), (Mood::Busy, t.moods.busy)] {
            leo(&mut hubs, Mood::Online, true);
            assert!(!has(&hubs, words), "{words}");
            leo(&mut hubs, mood, true);
            assert!(has(&hubs, words), "{words}");
            // Fora do ar, o que havia antes não vale mais.
            leo(&mut hubs, mood, false);
            assert!(!has(&hubs, words), "{words}");
        }
    }
}

/// Um bot aparece na lista, e não conta como uma pessoa online.
#[test]
fn bots_are_not_counted_as_people() {
    let t = Language::PortugueseBrazil.texts();
    let (servers, mut hubs) = lively_hub();
    let has = |hubs: &Hubs, words: &str| {
        let page = hub_view(t, &servers, hubs).view(HubPage::Talk(0));
        simulate(page, USUAL).find(words).is_ok()
    };
    let staff = |count: usize| format!("{} — {count}", t.hub.staff);
    hubs.lives[0].state.members[2].online = true;
    assert_eq!(hubs.lives[0].state.online(), 3);
    assert!(has(&hubs, &staff(2)) && has(&hubs, &format!("{} — 1", t.moods.online)));
    hubs.lives[0].state.members[1].bot = true;
    hubs.lives[0].state.members[2].bot = true;
    assert_eq!(hubs.lives[0].state.online(), 1);
    assert!(has(&hubs, &(t.hub.online)("1")) && has(&hubs, &staff(1)));
    // Só com bots, o grupo fica sem número.
    assert!(has(&hubs, t.moods.online) && has(&hubs, "Bia Fernandes"));
}

/// Um bot tem a marca ao lado do nome, e ninguém lhe pede amizade por ali. A de antes da 0.20.0 dá
/// para tirar, e não para pôr: agora um bot é criado como um.
#[test]
fn nobody_befriends_a_bot() {
    let (servers, mut hubs) = lively_hub();
    let bia = PublicKey([3; 32]);
    hubs.lives[0].state.keeps = true;
    hubs.page = Some(HubPage::Talk(0));
    for language in Language::ALL {
        let t = language.texts();
        for (is_bot, made) in [(false, false), (true, false), (true, true)] {
            let member = &mut hubs.lives[0].state.members[2];
            (member.bot, member.made) = (is_bot, made);
            let page = hub_view(t, &servers, &hubs).view(HubPage::Talk(0));
            assert_eq!(simulate(page, USUAL).find(t.hub.bot).is_ok(), is_bot);
            let items = hub_view(t, &servers, &hubs).member_options(0, bia);
            let unmarks = items.iter().any(|item| {
                matches!(item, Item::Action(label, Message::Hub(HubMessage::Bot(0, key, false)))
                    if *label == t.hub.bot_unmark && *key == bia)
            });
            assert_eq!(unmarks, is_bot && !made);
            let profile = stranger(t, is_bot);
            assert_eq!(simulate(profile.view(), USUAL).find(t.friends.befriend).is_ok(), !is_bot);
        }
    }
}

/// Convites, bots, apelido, música, quem escreve e o canal de quem está ausente: o que se clica manda
/// o que se espera, nos três idiomas e na menor janela.
#[test]
fn what_is_new_in_a_server_works_with_a_click() {
    let (servers, mut hubs) = newest_hub();
    let send = |t, hubs: &Hubs, page, words: &str| {
        click(hub_view(t, &servers, hubs).view(page), TALL, words)
    };
    const TALL: Size = Size::new(1500.0, 3200.0);
    let page = HubPage::Manage(0);
    hubs.page = Some(page);
    for language in Language::ALL {
        let t = language.texts();
        let sent = send(t, &hubs, page, t.hub.invite_new);
        assert!(matches!(sent[..], [Message::Hub(HubMessage::Open(Some(HubDialog::Invite)))]));
        let sent = send(t, &hubs, page, t.hub.bot_new);
        assert!(matches!(sent[..], [Message::Hub(HubMessage::Open(Some(HubDialog::Bot)))]));
        for (dialog, words) in [
            (HubDialog::Invite, t.hub.invite_new),
            (HubDialog::Nick(0, PublicKey([2; 32])), t.hub.save),
        ] {
            for size in [USUAL, SMALLEST] {
                let view = hub_view(t, &servers, &hubs).dialog(dialog, None);
                let sent = keyboard::sent_by(view, size);
                let is_it = |it: &Message| {
                    matches!(
                        (it, dialog),
                        (Message::Hub(HubMessage::More(MoreMessage::Invite)), HubDialog::Invite)
                            | (Message::Hub(HubMessage::More(MoreMessage::SaveNick)), _)
                    )
                };
                assert!(sent.iter().any(is_it), "{words}: {sent:?}");
            }
        }
        // Sem nome, o bot não se cria. Criado, a chave aparece inteira e se copia.
        let view = |hubs: &Hubs| {
            let sent =
                keyboard::sent_by(hub_view(t, &servers, hubs).dialog(HubDialog::Bot, None), USUAL);
            sent.iter().any(|it| matches!(it, Message::Hub(HubMessage::More(MoreMessage::MakeBot))))
        };
        hubs.more.bot.clear();
        assert!(!view(&hubs));
        hubs.more.bot = "DJ".into();
        assert!(view(&hubs));
        let bot = nekoyobu_hub::BotKey {
            address: "a.com".into(),
            server: PublicKey([9; 32]),
            seed: [1; 32],
        };
        hubs.more.made = Some(bot.clone());
        let mut screen =
            simulate(hub_view(t, &servers, &hubs).dialog(HubDialog::Bot, None), SMALLEST);
        assert!(screen.find(bot.to_string()).is_ok());
        drop(screen);
        hubs.more.made = None;
        // Quem escreve aparece em cima do campo, no canal dele.
        hubs.lives[0].state.typing[0].2 = std::time::Instant::now();
        let mut talk = simulate(hub_view(t, &servers, &hubs).view(HubPage::Talk(0)), USUAL);
        assert!(talk.find((t.hub.typing_one)("Leozinho")).is_ok());
    }
}

/// Um servidor de nível 5, com tudo o que a 0.20.0 trouxe.
fn newest_hub() -> (Vec<SavedServer>, Hubs) {
    use nekoyobu_hub::{Invitation, Named, Rest};
    let (servers, mut hubs) = lively_hub();
    let state = &mut hubs.lives[0].state;
    (state.is_newest, state.keeps) = (true, true);
    let by = Named { key: PublicKey([1; 32]), name: "Gabriel".into() };
    let soon = crate::journal::now() + 3 * 3600 * 1000 + 5_000;
    let invite = |code: &str, until, left, grade| Invitation {
        code: code.into(),
        by: by.clone(),
        until,
        left,
        grade,
    };
    state.grades =
        vec![Grade { id: 1, name: "Visita".into(), color: 2, powers: Vec::new(), apart: None }];
    state.invites = vec![
        invite("K7QW-2MRT-XH4P-ZN8C", Some(soon), Some(5), Some(1)),
        invite("CASW-AVAB-KXLR-HTKY", None, None, None),
    ];
    state.rest = Some(Rest { voice: 1, minutes: 15 });
    let leo = &mut state.members[1];
    (leo.real, leo.name, leo.color) = (Some("Leo".into()), "Leozinho".into(), Some(3));
    let robot = nekoyobu_hub::Member {
        key: PublicKey([8; 32]),
        name: "DJ da toca".into(),
        role: nekoyobu_hub::Role::Member,
        bot: true,
        made: true,
        real: None,
        color: None,
        grades: Vec::new(),
        ..state.members[0].clone()
    };
    state.members.push(robot);
    state.typing = vec![(1, PublicKey([2; 32]), std::time::Instant::now())];
    hubs.more.nick = "Leozinho".into();
    hubs.more.color = Some(3);
    hubs.more.hours = Some(24);
    (servers, hubs)
}

/// Um canal trancado, um só de Leo e Bia, um pedido à espera e um que não vejo.
fn door_hub() -> (Vec<SavedServer>, Hubs) {
    use nekoyobu_hub::{Apart, Named, Proposal};
    let (servers, mut hubs) = lively_hub();
    let named = |number: u8, name: &str| Named { key: PublicKey([number; 32]), name: name.into() };
    let some = vec![named(2, "Leo"), named(3, "Bia Fernandes")];
    let state = &mut hubs.lives[0].state;
    state.keeps = true;
    state.channels[1].locked = Some(true);
    state.voices[1].locked = Some(true);
    state.channels[2].circle = Some(some.iter().map(|it| it.key).collect());
    state.circles.apart =
        vec![Apart { of: Sign::Text(90), place: "# surpresa".into(), people: some.clone() }];
    state.circles.proposals = vec![Proposal {
        id: 7,
        of: Sign::Text(1),
        place: "# geral".into(),
        by: some[0].clone(),
        people: some,
        waiting: vec![named(1, "Gabriel")],
    }];
    hubs.page = Some(HubPage::Talk(0));
    (servers, hubs)
}

/// Sem o PIN não há conversa nem onde escrever, e quem administra responde aos pedidos.
#[test]
fn a_closed_channel_asks_for_its_pin() {
    use crate::app::DoorMessage;
    let (servers, mut hubs) = door_hub();
    let (voice, locked) = (hubs.lives[0].state.voices[1].id, hubs.lives[0].state.channels[1].id);
    for language in Language::ALL {
        let t = language.texts();
        for size in [USUAL, SMALLEST] {
            hubs.lives[0].channel = Some(locked);
            hubs.pin = "1234".into();
            let page = || hub_view(t, &servers, &hubs).view(HubPage::Talk(0));
            let mut seen = simulate(page(), size);
            assert!(seen.find((t.hub.pin_ask)("# jogos").as_str()).is_ok());
            assert!(seen.find(t.chat.hint).is_err(), "não há onde escrever");
            let sent = click(page(), size, t.hub.enter);
            let is_it = |it: &Message| {
                matches!(it, Message::Hub(HubMessage::Door(DoorMessage::Unlock(0, Sign::Text(id))))
                    if *id == locked)
            };
            assert!(sent.iter().any(is_it), "{sent:?}");
            drop(seen);
            let dialog = HubDialog::Pin(0, Sign::Voice(voice));
            let dialog = hub_view(t, &servers, &hubs).dialog(dialog, None);
            let sent = click(dialog, size, t.hub.enter);
            assert!(matches!(
                sent[..],
                [Message::Hub(HubMessage::Door(DoorMessage::Unlock(0, Sign::Voice(_))))]
            ));
            let manage = hub_view(t, &servers, &hubs).view(HubPage::Manage(0));
            let sent = click(manage, size, t.hub.some_agree);
            assert!(matches!(
                sent[..],
                [Message::Hub(HubMessage::Door(DoorMessage::Answer(7, true)))]
            ));
            hubs.pin.clear();
            let page = hub_view(t, &servers, &hubs).view(HubPage::Talk(0));
            assert!(click(page, size, t.hub.enter).is_empty(), "sem PIN, nada");
        }
        hubs.some = vec![PublicKey([2; 32])];
        let dialog = hub_view(t, &servers, &hubs).dialog(HubDialog::Circle(Sign::Text(1)), None);
        let sent = click(dialog, USUAL, t.hub.some_ask);
        assert!(matches!(sent[..], [Message::Hub(HubMessage::Door(DoorMessage::Ask(_)))]));
    }
}

/// Algo que aparece em cima do campo, como a lista de quem marcar, não tira o cursor dele.
#[test]
fn what_shows_above_the_field_keeps_the_cursor_in_it() {
    use iced::advanced::text::Renderer as Words;
    use iced::advanced::widget::tree::{Tag, Tree};
    type Field = iced::widget::text_input::State<<iced::Renderer as Words>::Paragraph>;
    fn field(tree: &mut Tree) -> Option<&mut Field> {
        if tree.tag == Tag::of::<Field>() {
            return Some(tree.state.downcast_mut());
        }
        tree.children.iter_mut().find_map(field)
    }
    let t = Language::PortugueseBrazil.texts();
    let (servers, mut hubs) = lively_hub();
    let mut tree = Tree::new(hub_view(t, &servers, &hubs).compose(&hubs.lives[0]));
    field(&mut tree).unwrap().focus();
    for (draft, offers) in [("oi ", false), ("oi @", true), ("oi @b", true), ("oi ", false)] {
        hubs.lives[0].talk.chat.write(draft);
        let view = hub_view(t, &servers, &hubs).compose(&hubs.lives[0]);
        tree.diff(&view);
        assert!(field(&mut tree).unwrap().is_focused(), "{draft}");
        drop(view);
        let page = hub_view(t, &servers, &hubs).view(HubPage::Talk(0));
        assert_eq!(simulate(page, USUAL).find("Leo").is_ok() && draft.contains('@'), offers);
    }
}

/// O nome no alto das opções de uma mensagem abre o perfil de quem escreveu, mesmo que seja eu.
#[test]
fn a_message_leads_to_its_author() {
    let t = Language::PortugueseBrazil.texts();
    let (servers, mut hubs) = lively_hub();
    hubs.page = Some(HubPage::Talk(0));
    let all = hubs.lives[0].state.pages[&1].all.clone();
    let me = hub_view(t, &servers, &hubs).me.unwrap();
    assert!(all.iter().any(|it| it.author == me) && all.iter().any(|it| it.author != me));
    for running in [env!("CARGO_PKG_VERSION"), "0.17.0"] {
        hubs.lives[0].state.running = running.into();
        for said in &all {
            let (_, items) = hub_view(t, &servers, &hubs).said_options(said.id).unwrap();
            assert!(matches!(items[0], Item::Profile(key) if key == said.author));
            // Reagir está sempre ali. Em um servidor antigo, diz o que falta.
            let reacts = items.iter().any(|item| match item {
                Item::More(label, _) => *label == t.hub.react && running != "0.17.0",
                Item::Action(label, Message::Hub(HubMessage::TooOld)) => *label == t.hub.react,
                _ => false,
            });
            assert!(reacts, "{running}");
        }
    }
}

/// O que fecha some aos poucos, e enquanto some não segura nem o mouse nem a tela.
#[test]
#[ignore = "liga a animação no programa inteiro: rodar sozinho"]
fn what_closes_leaves_softly_and_out_of_the_way() {
    use super::motion::{enable, grow, passing, slide, unfold};
    enable(true);
    let folder = std::path::Path::new("../../target/telas");
    let wait = |time| std::thread::sleep(std::time::Duration::from_millis(time));
    let t = Language::PortugueseBrazil.texts();
    let size = Size::new(400.0, 300.0);
    let below = || {
        let go = super::widgets::action("Embaixo", Kind::Secondary, 400.0).height(300);
        Element::from(go.on_press(Message::Never))
    };
    let card = || {
        let go = super::widgets::action(t.actions.cancel, Kind::Primary, 200.0).height(150);
        iced::widget::container(go.on_press(Message::Back)).center(iced::Fill)
    };
    type Way = fn(Element<'static, Message>) -> Element<'static, Message>;
    let ways: [(&str, Way); 3] =
        [("dobra", |it| unfold(0.0, it)), ("lado", |it| slide(it)), ("meio", |it| grow(it))];
    for (name, way) in ways {
        let over =
            |leaving| iced::widget::stack![below(), passing(leaving, way(card().into()))].into();
        let mut screen = simulate(over(true), size);
        // Já não responde: o clique é de quem está embaixo.
        screen.point_at(iced::Point::new(200.0, 150.0));
        let button = iced::mouse::Button::Left;
        let _ = screen.simulate([
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(button)),
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(button)),
        ]);
        for (moment, time) in [("meio", 20), ("fim", 200)] {
            wait(time);
            let shot = screen.snapshot(&theme::new(Tone::Dark)).unwrap();
            let _ = shot.matches_image(folder.join(format!("saindo-{name}-{moment}"))).unwrap();
        }
        let sent: Vec<_> = screen.into_messages().collect();
        assert!(matches!(sent[..], [Message::Never]), "{name}: {sent:?}");
        let mut open = simulate(over(false), size);
        wait(200);
        let _ = open.click(t.actions.cancel).unwrap();
        assert!(matches!(open.into_messages().collect::<Vec<_>>()[..], [Message::Back]));
    }
    enable(false);
}
