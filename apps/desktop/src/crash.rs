//! Quando o programa cai: anota o que houve e abre uma janela para a pessoa copiar e mandar.
//!
//! O registro fica só neste computador. Sai sem o nome da pasta da pessoa, sem endereços de internet
//! e sem convites: ela pode colá-lo em um grupo.

use std::collections::VecDeque;
use std::fmt::{self, Debug, Write};
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};
use std::time::{Duration, Instant};

use iced::widget::{column, container, mouse_area, row, space, text};
use iced::{Center, Element, Fill, Size, Task, clipboard, window};
use nekoyobu_i18n::{Language, Texts};
use nekoyobu_storage::place;

use crate::ui::button::{button, mark};
use crate::ui::icons::{self, Icon};
use crate::ui::theme::{self, Kind, Tone};
use crate::ui::widgets::{action, scroll};
use crate::ui::{fonts, frame};
use crate::update;

/// Aberto só para mostrar uma falha.
pub const WORD: &str = "--falha";
const FILE: &str = "falha.txt";
const MINOR_WORD: &str = "--menor";
/// O que a pessoa fez por último. Só o nome de cada comando, nunca o que ela escreveu.
const MOST_STEPS: usize = 24;
/// Falhas de uma parte só, que não fecharam o programa.
const MOST_MINOR: usize = 5;

static STEPS: Mutex<VecDeque<(Duration, String)>> = Mutex::new(VecDeque::new());
static MINOR: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Uma parte falhou, e a pessoa ainda não sabe.
static NEWS: AtomicBool = AtomicBool::new(false);
static LANGUAGE: Mutex<Option<&'static str>> = Mutex::new(None);
static SINCE: LazyLock<Instant> = LazyLock::new(Instant::now);

/// Para de escrever assim que o nome acaba.
struct Name(String, u8);

impl Write for Name {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for letter in text.chars() {
            match letter {
                'a'..='z' | 'A'..='Z' => self.0.push(letter),
                '(' if self.1 == 0 => {
                    self.1 = 1;
                    self.0.push(' ');
                }
                _ => return Err(fmt::Error),
            }
        }
        Ok(())
    }
}

/// `Stage(Focus(…))` vira `Stage Focus`. O conteúdo nunca chega a ser escrito.
fn name_of(message: &impl Debug) -> String {
    let mut name = Name(String::new(), 0);
    let _ = write!(name, "{message:?}");
    name.0.trim_end().to_owned()
}

/// Lembra este comando, para o registro contar o que levou à falha.
pub fn step(message: &impl Debug) {
    let name = name_of(message);
    if matches!(
        name.as_str(),
        "Tick" | "Picture" | "Moved" | "Stage Moved" | "Frame Resized" | "Ctrl"
    ) {
        return;
    }
    // Uma falha enquanto se anota outra não pode travar quem conta.
    let Ok(mut steps) = STEPS.try_lock() else { return };
    steps.push_back((SINCE.elapsed(), name));
    if steps.len() > MOST_STEPS {
        steps.pop_front();
    }
}

/// O idioma da janela de falha.
pub fn speak(language: Language) {
    *LANGUAGE.lock().unwrap_or_else(PoisonError::into_inner) = Some(language.code());
}

/// Conta uma vez que uma parte falhou.
pub fn has_news() -> bool {
    NEWS.load(Ordering::Relaxed)
}

pub fn seen() {
    NEWS.store(false, Ordering::Relaxed);
}

fn path() -> PathBuf {
    place::root().filter(|it| it.is_dir()).unwrap_or_else(std::env::temp_dir).join(FILE)
}

/// Tira o que diz quem é a pessoa ou onde ela está.
fn without_private(words: &str) -> String {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
    let home = home.map(|it| it.to_string_lossy().into_owned()).filter(|it| it.len() > 3);
    let mut words = words.to_owned();
    if let Some(home) = home {
        for home in [home.replace('\\', "\\\\"), home.replace('\\', "/"), home] {
            words = words.replace(&home, "~");
        }
    }
    let is_edge = |it: char| it.is_whitespace() || "\"'`(),;=<>".contains(it);
    let mut clean = String::with_capacity(words.len());
    for part in words.split_inclusive(is_edge) {
        let word = part.trim_end_matches(is_edge);
        let bare = word.trim_matches(['[', ']', '.', ':']);
        let is_address = word.parse::<SocketAddr>().is_ok() || bare.parse::<IpAddr>().is_ok();
        // “::” sozinho é de um nome do Rust.
        if is_address && bare.contains(|it: char| it.is_ascii_hexdigit()) {
            clean.push_str("[IP]");
        } else if brand::bare_invite(word).is_some() {
            clean.push_str("[convite]");
        } else {
            clean.push_str(word);
        }
        clean.push_str(&part[word.len()..]);
    }
    clean
}

fn clock(at: Duration) -> String {
    crate::ui::shell::clock(at)
}

/// Tudo o que ajuda a achar o problema.
fn describe(what: &str, thread: &str) -> String {
    let mut all = format!("Nekoyobu {} · {}\n", update::version(), system());
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    if let Some(at) = now.ok().and_then(|at| nekoyobu_window::local_moment(at.as_secs())) {
        let _ = write!(
            all,
            "{:02}/{:02}/{} {:02}:{:02}",
            at.day, at.month, at.year, at.hour, at.minute
        );
    }
    let _ = writeln!(all, " · aberto por {}\n", clock(SINCE.elapsed()));
    let _ = writeln!(all, "{what}\nParte: {thread}\n\nCaminho:\n{}", nekoyobu_window::frames());
    if let Ok(steps) = STEPS.try_lock() {
        let _ = writeln!(all, "Antes:");
        for (at, name) in &*steps {
            let _ = writeln!(all, "  {} {name}", clock(*at));
        }
    }
    if let Ok(minor) = MINOR.try_lock()
        && !minor.is_empty()
    {
        let _ = writeln!(all, "\nFalhas menores antes desta:");
        for words in &*minor {
            let _ = writeln!(all, "  {words}");
        }
    }
    without_private(&all)
}

fn system() -> String {
    let name = match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "Mac",
        _ => "Linux",
    };
    format!("{name} {}", std::env::consts::ARCH)
}

/// Abre a janela em outro processo, que não depende deste. `is_minor` quando só uma parte falhou.
pub fn show(is_minor: bool) {
    // Dentro do AppImage, o programa some com quem o abriu.
    let program = std::env::var_os("APPIMAGE").map(PathBuf::from);
    let Some(program) = program.or_else(|| std::env::current_exe().ok()) else { return };
    let language = LANGUAGE.try_lock().ok().and_then(|it| *it).unwrap_or_default();
    let _ = Command::new(program)
        .arg(WORD)
        .arg(path())
        .arg(language)
        .args(is_minor.then_some(MINOR_WORD))
        .spawn();
}

fn fell(what: &str, thread: &str) {
    let _ = std::fs::write(path(), describe(what, thread));
    show(false);
}

/// Passa a anotar as falhas. Chamar no começo, na thread principal.
pub fn arm() {
    let main = std::thread::current().id();
    LazyLock::force(&SINCE);
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        usual(info);
        let payload = info.payload();
        let words = payload.downcast_ref::<&str>().map(|it| (*it).to_owned());
        let words = words.or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_default();
        let place = info.location().map(ToString::to_string).unwrap_or_default();
        let current = std::thread::current();
        let what = format!("{words}\nLugar: {place}");
        let thread = current.name().unwrap_or("outra");
        // Quando não dá para desfazer o caminho, o programa inteiro fecha em seguida.
        if current.id() == main || words.contains("cannot unwind") {
            fell(&what, thread);
            // A janela já perdeu quem a desenha. Sair é melhor que ficar parada.
            std::process::exit(101);
        }
        // O resto continua: a pessoa fica sabendo por um aviso.
        let _ = std::fs::write(path(), describe(&what, thread));
        if let Ok(mut minor) = MINOR.try_lock()
            && minor.len() < MOST_MINOR
        {
            minor.push(format!("{} {}", clock(SINCE.elapsed()), what.replace('\n', " · ")));
        }
        NEWS.store(true, Ordering::Relaxed);
    }));
    nekoyobu_window::watch(|what| fell(what, "sistema"));
    // Para provar que a janela aparece.
    if let Ok(kind) = std::env::var("NEKO_FALHA") {
        if kind == "principal" {
            fail(&kind);
        }
        std::thread::spawn(move || fail(&kind));
    }
}

/// Uma falha de mentira, para os testes.
fn fail(kind: &str) {
    std::thread::sleep(Duration::from_secs(3));
    if kind == "memoria" {
        nekoyobu_window::fail();
    }
    panic!("falha de teste em C:\\Users com 200.1.2.3:4000");
}

/// A janela que mostra a falha.
struct Viewer {
    t: &'static Texts,
    log: String,
    is_copied: bool,
    /// O programa continua aberto.
    is_minor: bool,
}

#[derive(Debug, Clone)]
enum Press {
    Copy,
    Again,
    Close,
    Drag,
}

impl Viewer {
    fn update(&mut self, press: Press) -> Task<Press> {
        match press {
            Press::Copy => {
                self.is_copied = true;
                clipboard::write(self.log.clone())
            }
            Press::Again => {
                let program = std::env::var_os("APPIMAGE").map(PathBuf::from);
                if let Some(program) = program.or_else(|| std::env::current_exe().ok()) {
                    let _ = Command::new(program).env_remove("ICED_BACKEND").spawn();
                }
                iced::exit()
            }
            Press::Close => iced::exit(),
            Press::Drag => window::latest().and_then(window::drag),
        }
    }

    fn view(&self) -> Element<'_, Press> {
        let t = &self.t.crash;
        let close = button(iced::widget::center(mark(Icon::Close, 11.0)))
            .kind(Kind::Quiet)
            .padding(0)
            .width(theme::CONTROL_SMALL)
            .height(theme::CONTROL_SMALL)
            .on_press(Press::Close);
        let head = row![
            icons::icon(Icon::Warning, 22.0, |c| c.danger),
            text(if self.is_minor { t.minor } else { t.title })
                .size(17)
                .font(fonts::BOLD)
                .width(Fill),
        ]
        .push(frame::IS_OURS.then_some(close))
        .spacing(12)
        .align_y(Center);
        let log = text(&self.log).size(12).wrapping(text::Wrapping::WordOrGlyph).width(Fill);
        let log = container(scroll(container(log).padding(12))).width(Fill).height(Fill);
        let (label, kind) =
            if self.is_copied { (t.copied, Kind::Secondary) } else { (t.copy, Kind::Primary) };
        let buttons = row![space::horizontal(),]
            .push(
                (!self.is_minor)
                    .then(|| action(t.again, Kind::Secondary, theme::LARGE).on_press(Press::Again)),
            )
            .push(action(label, kind, theme::LARGE).on_press(Press::Copy));
        let content = column![
            mouse_area(head).on_press(Press::Drag),
            log.clip(true).style(theme::inset),
            buttons.spacing(8)
        ];
        let content = container(content.spacing(14)).padding(18).width(Fill).height(Fill);
        content.style(theme::plain(|c| c.surface)).into()
    }
}

/// Mostra o registro, e nada mais. Quem desenha é o processador: a placa pode ser o problema.
pub fn serve(words: &[String]) -> iced::Result {
    let log = words.first().and_then(|path| std::fs::read_to_string(path).ok()).unwrap_or_default();
    let is_minor = words.iter().any(|word| word == MINOR_WORD);
    let language =
        words.get(1).and_then(|it| Language::from_locale(it)).unwrap_or_else(Language::detect);
    let t = language.texts();
    let viewer = move || Viewer { t, log: log.clone(), is_copied: false, is_minor };
    let mut application = iced::application(viewer, Viewer::update, Viewer::view)
        .title("Nekoyobu")
        .theme(|_: &Viewer| theme::new(Tone::Dark))
        .window(crate::bootstrap::crash_settings(Size::new(640.0, 460.0)))
        .default_font(fonts::REGULAR);
    for file in fonts::FILES {
        application = application.font(file);
    }
    application.run()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Message;

    #[test]
    fn steps_never_tell_what_was_written() {
        assert_eq!(name_of(&Message::Nickname("Segredo".into())), "Nickname");
        assert_eq!(name_of(&Message::Reopen(3)), "Reopen");
        assert_eq!(name_of(&Message::Tick), "Tick");
        let said = Message::Chat(crate::chat::ChatMessage::Draft("oi".into()));
        assert_eq!(name_of(&said), "Chat Draft");
    }

    #[test]
    fn the_report_has_nothing_private() {
        let words = "erro em 200.1.2.3:4000 e [2804:14c::7]:47800, \"10.0.0.2\" do convite NEKO-K7QWMRT4 \
                     em std::fmt::write, versão 0.16.0, app.rs:12:5";
        let clean = without_private(words);
        for private in ["200.1", "2804", "10.0.0.2", "K7QW"] {
            assert!(!clean.contains(private), "{clean}");
        }
        assert!(clean.contains("std::fmt::write, versão 0.16.0, app.rs:12:5"), "{clean}");
        if let Ok(home) = std::env::var("USERPROFILE") {
            assert_eq!(without_private(&format!("{home}\\a.txt")), "~\\a.txt");
        }
    }

    #[test]
    fn the_report_says_where_it_was() {
        step(&Message::PrepareRoom);
        let words = describe("quebrou\nLugar: a.rs:1:1", "main");
        assert!(words.contains("quebrou") && words.contains("PrepareRoom"), "{words}");
        assert!(words.contains("Caminho:\n  ") || !cfg!(windows), "{words}");
    }
}
