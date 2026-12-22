//! Telas desenhadas sem janela: cliques, textos cabendo e fotos para conferir.

use bandolargo_i18n::{Language, Texts};
use bandolargo_network::{Arrival, Blocked, Invite, Path, PeerId, Person, Phase, Reach, Snapshot};
use bandolargo_session::MuteState;
use bandolargo_storage::{Network, Sounds, ThemeChoice};
use iced::{Element, Settings, Size};
use iced_test::Simulator;

use super::call::CallView;
use super::home::Home;
use super::lobby::Lobby;
use super::preferences::{Preferences, Tab};
use super::{fonts, theme};
use crate::app::{DeviceChoice, Message, Question};

/// Conteúdo da menor janela, sem a barra de título.
const SMALLEST: Size = Size::new(824.0, 401.0);
const USUAL: Size = Size::new(1264.0, 761.0);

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
        invite: "192.168.0.10:47800#K7QWMRT4XH2PZN8C",
        bad_invite: false,
        notice: None,
        welcome: false,
    }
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
        inputs: devices,
        outputs: devices,
        input: None,
        output: None,
        level: 0.6,
        has_microphone: true,
        muted: true,
        internet: true,
    }
}

fn room(people: usize) -> Snapshot {
    let names = ["Leo", "Bia", "Ana Clara", "Mateus", "Zé", "Rafa", "Duda", "Nina", "Caio"];
    let person = |(index, name): (usize, &&str)| Person {
        id: PeerId(u32::try_from(index).unwrap()),
        name: (*name).to_owned(),
        is_host: false,
        connected: index != 1,
        returning: index == 1,
        path: Some(if index == 2 { Path::Internet } else { Path::Local }),
        mic_muted: index >= 2,
        deafened: index == 3,
        round_trip: std::time::Duration::from_millis(14),
        voice_received: 100,
        voice_lost: 0,
    };
    Snapshot {
        phase: Phase::InRoom,
        room: "Sala de Gabriel".to_owned(),
        is_host: true,
        invite: Some(Invite {
            addresses: vec!["192.168.0.10:47800".parse().unwrap()],
            secret: "K7QWMRT4XH2PZN8C".to_owned(),
        }),
        reach: Reach::LocalOnly,
        approval: true,
        arrivals: Vec::new(),
        people: names.iter().enumerate().take(people).map(person).collect(),
    }
}

fn call<'a>(t: &'static Texts, snapshot: &'a Snapshot, speaking: &'a [PeerId]) -> CallView<'a> {
    CallView {
        t,
        dark: true,
        nickname: "Gabriel",
        snapshot,
        mute: MuteState::default(),
        speaking,
        am_speaking: true,
        has_microphone: true,
        has_output: true,
        copied: false,
        question: None,
        leave_menu: false,
        people_open: false,
        news: None,
    }
}

fn preferences<'a>(
    t: &'static Texts,
    tab: Tab,
    network: &'a Network,
    sounds: &'a Sounds,
    devices: &'a [DeviceChoice],
) -> Preferences<'a> {
    Preferences {
        t,
        tab,
        language: Language::Spanish,
        theme: ThemeChoice::Dark,
        sounds,
        not_saved: false,
        devices: lobby(t, devices),
        network,
        test: None,
        show_level: true,
    }
}

#[test]
fn main_buttons_are_reachable_in_every_language_and_size() {
    let devices = choices();
    let (alone, full) = (room(0), room(9));
    for language in Language::ALL {
        let t = language.texts();
        for size in [SMALLEST, USUAL] {
            let sent = click(home(t).view(), size, t.home.create);
            assert!(matches!(sent[..], [Message::PrepareRoom]), "{sent:?}");
            click(home(t).view(), size, t.home.join);
            for snapshot in [&alone, &full] {
                let view = || call(t, snapshot, &[]).view();
                let sent = click(view(), size, t.room.leave);
                assert!(matches!(sent[..], [Message::Leave]), "{sent:?}");
                for label in [t.room.mic, t.room.all, t.room.settings, t.room.invite] {
                    assert_eq!(click(view(), size, label).len(), 1, "{label}");
                }
            }
            let menu = CallView { leave_menu: true, ..call(t, &full, &[]) };
            let sent = click(menu.view(), size, t.room.end);
            assert!(matches!(sent[..], [Message::Ask(Question::EndRoom), ..]), "{sent:?}");
            let asking = CallView { question: Some(Question::EndRoom), ..call(t, &full, &[]) };
            assert!(matches!(click(asking.view(), size, t.room.end)[..], [Message::Confirm]));
            assert!(matches!(
                click(asking.view(), size, t.actions.cancel)[..],
                [Message::Never, ..]
            ));
            let mut knocking = room(3);
            knocking.arrivals = vec![Arrival { id: PeerId(9), name: "Duda".into() }];
            let view = || call(t, &knocking, &[]).view();
            let sent = click(view(), size, t.room.accept);
            assert!(matches!(sent[..], [Message::Decide(PeerId(9), true)]), "{sent:?}");
            let sent = click(view(), size, t.room.refuse);
            assert!(matches!(sent[..], [Message::Decide(PeerId(9), false)]), "{sent:?}");
            let one = room(1);
            let open = || CallView { people_open: true, ..call(t, &one, &[]) }.view();
            let sent = click(open(), size, t.room.remove);
            assert!(matches!(sent[..], [Message::Ask(Question::Remove(_))]), "{sent:?}");
            let sent = click(open(), size, t.room.make_host);
            assert!(matches!(sent[..], [Message::MakeHost(_)]), "{sent:?}");
            for tab in [Tab::Voice, Tab::Sounds, Tab::Look, Tab::Connection] {
                let sounds = Sounds::default();
                let net = Network::default();
                let view = preferences(t, tab, &net, &sounds, &devices).view();
                assert!(matches!(click(view, size, t.settings.back)[..], [Message::CloseSettings]));
            }
        }
        for size in [SMALLEST, USUAL] {
            let sent = click(lobby(t, &devices).view(), size, t.lobby.enter);
            assert!(matches!(sent[..], [Message::Enter]), "{sent:?}");
        }
    }
}

#[test]
fn nothing_starts_without_a_nickname_or_while_locked() {
    let t = Language::PortugueseBrazil.texts();
    let nameless = Home { nickname: "  ", ..home(t) };
    assert!(click(nameless.view(), USUAL, t.home.create).is_empty());
    assert!(click(nameless.view(), USUAL, t.home.join).is_empty());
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
        let large = [r.remove, h.create, t.lobby.enter, r.end, r.copy, r.copied, r.renew];
        let small = [h.paste, h.join, r.leave];
        let mut labels = Vec::new();
        labels.extend(large.map(|label| (label, theme::LARGE, 14.0, BOLD, 0.0)));
        labels.extend(small.map(|label| (label, theme::SMALL, 14.0, BOLD, 0.0)));
        labels.push((a.cancel, theme::MEDIUM, 14.0, BOLD, 0.0));
        labels.push((r.choose_other, theme::MEDIUM, 12.0, BOLD, 0.0));
        labels.push((s.test, theme::MEDIUM, 14.0, BOLD, 0.0));
        labels.push((r.renew, theme::LARGE, 12.0, BOLD, 0.0));
        labels.push((r.remove, 96.0, 12.0, BOLD, 0.0));
        labels.push((r.make_host, 132.0, 12.0, BOLD, 0.0));
        labels.extend(
            [a.dismiss, s.listen, r.accept, r.refuse]
                .map(|label| (label, theme::SMALL, 12.0, BOLD, 0.0)),
        );
        // Com ícone: tamanho do texto mais 4, e o espaço entre os dois.
        labels.push((h.settings, theme::MEDIUM, 12.0, SEMIBOLD, 22.0));
        labels.extend(
            [r.invite, r.copied, r.people_button, s.back]
                .map(|label| (label, theme::SMALL, 12.0, SEMIBOLD, 22.0)),
        );
        let media = [r.mic, r.mic_muted, r.mic_locked, r.mic_missing, r.all, r.all_muted];
        labels.extend(media.map(|label| (label, theme::MEDIA_NARROW, 13.0, SEMIBOLD, 25.0)));
        labels.push((r.settings, theme::MEDIA_NARROW, 13.0, SEMIBOLD, 25.0));
        labels.extend(
            [s.voice, s.sounds, s.look, s.connection]
                .map(|label| (label, 206.0, 13.0, SEMIBOLD, 25.0)),
        );
        for (label, space, size, file, icon) in labels {
            let space = space - f32::from(theme::BUTTON_PADDING) * 2.0 - icon;
            let needed = width(label, size, file);
            assert!(needed <= space, "{language}: “{label}” precisa de {needed:.0}, há {space}");
        }
    }
}

/// `cargo test -p bandolargo photos -- --ignored` grava as telas em `target/telas`.
#[test]
#[ignore = "grava imagens para conferir a olho"]
fn photos() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/telas");
    let _ = std::fs::remove_dir_all(&folder);
    let devices = choices();
    let sounds = Sounds::default();
    let (alone, some, full) = (room(0), room(4), room(9));
    let speaking = [PeerId(0)];
    let net = Network::default();
    let (pt, en, es) =
        (Language::PortugueseBrazil.texts(), Language::English.texts(), Language::Spanish.texts());
    let photo = |name: &str, dark: bool, size: Size, element: Element<'_, Message>| {
        let shot = simulate(element, size).snapshot(&theme::new(dark)).unwrap();
        assert!(shot.matches_image(folder.join(name)).unwrap());
    };
    photo("inicio", true, USUAL, Home { welcome: true, ..home(pt) }.view());
    let notice = Some(es.end.unreachable);
    photo(
        "inicio-min-es",
        false,
        SMALLEST,
        Home { dark: false, notice, bad_invite: true, ..home(es) }.view(),
    );
    photo("lobby", true, USUAL, lobby(pt, &devices).view());
    let silent = Lobby { has_microphone: false, ..lobby(en, &devices) };
    photo("lobby-min-en", false, SMALLEST, silent.view());
    photo("vazia", true, USUAL, call(pt, &alone, &[]).view());
    let light = CallView { dark: false, copied: true, ..call(es, &alone, &[]) };
    photo("vazia-min-es", false, SMALLEST, light.view());
    photo("chamada", true, USUAL, call(pt, &some, &speaking).view());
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
    photo("pref-voz", true, USUAL, preferences(pt, Tab::Voice, &net, &sounds, &devices).view());
    photo("pref-sons", false, USUAL, preferences(es, Tab::Sounds, &net, &sounds, &devices).view());
    let look =
        Preferences { not_saved: true, ..preferences(en, Tab::Look, &net, &sounds, &devices) };
    photo("pref-visual", true, SMALLEST, look.view());
    let answer = (pt.settings.test_ok)("200.1.2.3");
    let tested = Preferences {
        test: Some(&answer),
        ..preferences(pt, Tab::Connection, &net, &sounds, &devices)
    };
    photo("pref-conexao", true, USUAL, tested.view());
    photo(
        "pref-conexao-min",
        false,
        SMALLEST,
        preferences(es, Tab::Connection, &net, &sounds, &devices).view(),
    );

    let mut busy = room(4);
    busy.arrivals = vec![Arrival { id: PeerId(9), name: "Duda".into() }];
    let news = (pt.room.new_host)("Leo");
    let panel = CallView {
        people_open: true,
        leave_menu: true,
        news: Some(&news),
        ..call(pt, &busy, &speaking)
    };
    photo("painel", true, USUAL, panel.view());
    busy.phase = Phase::Reconnecting;
    busy.is_host = false;
    let small = CallView { dark: false, people_open: true, ..call(es, &busy, &speaking) };
    photo("painel-min-es", false, SMALLEST, small.view());
    let mut wide = room(0);
    wide.reach = Reach::Open("200.1.2.3:47800".parse().unwrap());
    let outside = ["[2804:14c:65d1:4a2b:8c1f:22ff:fe3a:9b01]:47800", "200.1.2.3:47800"];
    let addresses = &mut wide.invite.as_mut().unwrap().addresses;
    addresses.extend(outside.map(|text| text.parse::<std::net::SocketAddr>().unwrap()));
    photo("vazia-internet", true, USUAL, call(pt, &wide, &[]).view());
    wide.reach = Reach::Blocked(Blocked::SharedAddress);
    photo("vazia-bloqueada-min", true, SMALLEST, call(pt, &wide, &[]).view());
}
