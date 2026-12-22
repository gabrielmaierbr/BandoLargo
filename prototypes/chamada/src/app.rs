use std::io::Write;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use bandolargo_i18n::Language;
use iced::widget::{
    button, center, column, container, pick_list, progress_bar, row, shader, space, stack, text,
    text_input,
};
use iced::{Center, Element, Fill, Subscription, Task, clipboard, window};
use prototipo_captura::fonts;
use prototipo_captura::frame::{Rates, Totals};
use prototipo_captura::screen::Screen;
use prototipo_captura::theme;

use prototipo_voz::cues::{Cue, CuePlayer};

use crate::call::{Attempt, Call, Config};
use crate::foreground;
use crate::game::{self, GameTest};
use crate::invite::Invite;
use crate::measure::{Measurement, Progress};
use crate::options::Options;
use crate::presents::{Presents, Refusal};
use crate::signaling::Host;

const REFRESH: Duration = Duration::from_millis(500);

pub struct App {
    language: Language,
    config: Config,
    stage: Stage,
    typed: String,
    notice: Option<Notice>,
    numbers: Numbers,
    options: Options,
    /// Sem saída de som, o programa funciona calado.
    cues: Option<CuePlayer>,
}

enum Stage {
    Home,
    Hosting(Attempt, Invite, bool),
    Joining(Attempt),
    InCall(Box<Call>),
    /// Ajustes já medidos.
    Measuring(Measurement, usize),
    Gaming(GameTest, game::Progress),
}

/// O que explicar na tela inicial.
enum Notice {
    InvalidInvite,
    Ended,
    Failed(String),
    /// Texto das medidas.
    Measured(String),
    GameFailed(String),
    GameDenied,
}

/// Medidas mostradas embaixo e no resumo.
struct Numbers {
    rates: Rates,
    totals: Totals,
    refreshed: Instant,
    connected: Option<Instant>,
    voice: Vec<u64>,
    voice_ms: f64,
    is_host: bool,
    remote_sharing: bool,
}

impl Numbers {
    fn new() -> Self {
        Self {
            rates: Rates::default(),
            totals: Totals::default(),
            refreshed: Instant::now(),
            connected: None,
            voice: Vec::new(),
            voice_ms: 0.0,
            is_host: false,
            remote_sharing: false,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Message {
    LanguageSelected(Language),
    Host,
    Measure,
    MeasureGame,
    Typed(String),
    Join,
    CopyInvite,
    Cancel,
    ToggleMute,
    ToggleShare,
    Leave,
    Tick(Instant),
}

impl App {
    pub fn new(options: Options) -> Self {
        let config = Config {
            volume: f32::from(options.volume.unwrap_or(100)) / 100.0,
            only_h264: options.only_h264,
            other_card: options.other_card,
        };
        let mut app = Self {
            language: options.language.unwrap_or_else(Language::detect),
            config,
            stage: Stage::Home,
            typed: options.join.clone().unwrap_or_default(),
            notice: None,
            numbers: Numbers::new(),
            options,
            cues: CuePlayer::open(config.volume)
                .inspect_err(|error| eprintln!("sons do programa indisponíveis: {error}"))
                .ok(),
        };
        if app.options.game {
            // Já deveria ter a permissão. Sem ela, explica em vez de perguntar de novo.
            if app.measure_game().is_err() {
                app.game_denied();
            }
        } else if app.options.measure {
            app.stage = Stage::Measuring(Measurement::start(config.other_card), 0);
        } else if app.options.host.is_some() {
            app.host();
        } else if app.options.join.is_some() {
            app.join();
        }
        app
    }

    pub fn title(&self) -> String {
        self.language.texts().call.window_title.to_owned()
    }

    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::LanguageSelected(language) => self.language = language,
            Message::Host => self.host(),
            Message::Measure => {
                self.stage = Stage::Measuring(Measurement::start(self.config.other_card), 0);
                return keep_on_top(true);
            }
            Message::MeasureGame => {
                if self.measure_game().is_err() {
                    let language = self.language.code();
                    let arguments = format!("--medir-jogo sim --idioma {language}");
                    if foreground::restart_as_administrator(&arguments) {
                        return iced::exit();
                    }
                    self.game_denied();
                }
            }
            Message::Typed(text) => self.typed = text,
            Message::Join => self.join(),
            Message::CopyInvite => {
                if let Stage::Hosting(_, invite, copied) = &mut self.stage {
                    *copied = true;
                    return clipboard::write(invite.to_string());
                }
            }
            Message::Cancel => self.stage = Stage::Home,
            Message::ToggleMute => {
                if let Stage::InCall(call) = &self.stage {
                    let muted = call.toggle_mute();
                    self.play(if muted { Cue::MicOff } else { Cue::MicOn });
                }
            }
            Message::ToggleShare => {
                if let Stage::InCall(call) = &mut self.stage
                    && !call.toggle_share()
                {
                    self.play(Cue::ScreenStopSelf);
                }
            }
            Message::Leave => {
                self.report();
                self.play(Cue::CallLeaveSelf);
                self.finish(Notice::Ended);
            }
            Message::Tick(now) => return self.tick(now),
        }
        Task::none()
    }

    /// Falha só por falta de permissão. Outros problemas aparecem na tela.
    fn measure_game(&mut self) -> Result<(), ()> {
        match Presents::start() {
            Ok(presents) => {
                let test = GameTest::start(
                    presents,
                    self.options.only_h264,
                    self.config.other_card,
                    self.options.run_for,
                );
                self.stage = Stage::Gaming(test, game::Progress::Waiting);
            }
            Err(Refusal::NeedsAdministrator) => return Err(()),
            Err(Refusal::Failed(reason)) => self.finish(Notice::Measured(reason)),
        }
        Ok(())
    }

    fn game_denied(&mut self) {
        self.finish(Notice::GameDenied);
    }

    fn play(&mut self, cue: Cue) {
        if let Some(cues) = &mut self.cues {
            cues.play(cue);
        }
    }

    fn host(&mut self) {
        self.notice = None;
        match Host::open() {
            Ok(host) => {
                let invite = host.invite.clone();
                if let Some(path) = &self.options.host
                    && let Err(error) = std::fs::write(path, invite.to_string())
                {
                    eprintln!("convite não gravado: {error}");
                }
                self.stage = Stage::Hosting(Attempt::host(host, self.config), invite, false);
                self.play(Cue::CallJoinSelf);
            }
            Err(error) => self.finish(Notice::Failed(error.to_string())),
        }
    }

    fn join(&mut self) {
        match self.typed.parse() {
            Ok(invite) => {
                self.notice = None;
                self.stage = Stage::Joining(Attempt::join(invite, self.config));
            }
            Err(()) => self.notice = Some(Notice::InvalidInvite),
        }
    }

    fn finish(&mut self, notice: Notice) {
        self.stage = Stage::Home;
        self.notice = Some(notice);
        self.typed.clear();
    }

    fn tick(&mut self, now: Instant) -> Task<Message> {
        let mut heard = None;
        match &mut self.stage {
            Stage::Home if self.options.run_for.is_some() => {
                // No teste automático, voltar ao início significa que a chamada falhou.
                match &self.notice {
                    Some(Notice::Failed(reason)) => println!("FALHOU: {reason}"),
                    _ => println!("chamada encerrada pelo outro lado"),
                }
                return iced::exit();
            }
            Stage::Home => {}
            Stage::Hosting(attempt, ..) | Stage::Joining(attempt) => match attempt.poll() {
                Some(Ok(Some(call))) => {
                    self.numbers = Numbers::new();
                    self.numbers.is_host = matches!(self.stage, Stage::Hosting(..));
                    self.stage = Stage::InCall(Box::new(call));
                }
                Some(Ok(None)) => self.stage = Stage::Home,
                Some(Err(error)) => self.finish(Notice::Failed(error.to_string())),
                None => {}
            },
            Stage::Measuring(measurement, done) => match measurement.poll() {
                Some(Progress::Done(count)) => *done = count,
                Some(Progress::Finished(text)) => {
                    save(&text);
                    if self.options.measure {
                        return iced::exit();
                    }
                    self.finish(Notice::Measured(text));
                    return keep_on_top(false);
                }
                None => {}
            },
            Stage::Gaming(test, progress) => {
                let Some(next) = test.poll() else { return Task::none() };
                heard = match (&progress, &next) {
                    (game::Progress::Waiting, game::Progress::Running(..)) => {
                        Some(Cue::ScreenStartPeer)
                    }
                    (_, game::Progress::Paused) => Some(Cue::MicOff),
                    (_, game::Progress::Finished(_)) => Some(Cue::FileComplete),
                    (_, game::Progress::Failed(_)) => Some(Cue::CallEnded),
                    _ => None,
                };
                match next {
                    game::Progress::Finished(text) => {
                        save(&text);
                        self.finish(Notice::Measured(text));
                    }
                    game::Progress::Failed(reason) => {
                        save(&format!("teste com jogo falhou: {reason}"));
                        self.finish(Notice::GameFailed(reason));
                    }
                    next => *progress = next,
                }
                if self.options.run_for.is_some() && matches!(self.stage, Stage::Home) {
                    return iced::exit();
                }
            }
            Stage::InCall(call) => {
                if call.has_ended() {
                    let notice = call.state.details().error.map_or(Notice::Ended, Notice::Failed);
                    self.report();
                    self.play(Cue::CallLeavePeer);
                    self.finish(notice);
                    return Task::none();
                }
                if self.numbers.connected.is_none() && call.is_ready() {
                    self.numbers.connected = Some(now);
                    if self.options.share {
                        call.toggle_share();
                    }
                    // Quem criou já estava na sala. Quem chega ouve só a própria entrada.
                    heard = Some(if self.numbers.is_host {
                        Cue::CallJoinPeer
                    } else {
                        Cue::CallJoinSelf
                    });
                }
                let sharing = call.state.remote_sharing.load(Ordering::Relaxed);
                if sharing != std::mem::replace(&mut self.numbers.remote_sharing, sharing) {
                    heard = Some(if sharing { Cue::ScreenStartPeer } else { Cue::ScreenStopPeer });
                }
                self.numbers.refresh(call, now);
                let elapsed = self.numbers.connected.map(|at| now.saturating_duration_since(at));
                if let (Some(limit), Some(elapsed)) = (self.options.run_for, elapsed)
                    && elapsed >= limit
                {
                    self.report();
                    self.stage = Stage::Home;
                    return iced::exit();
                }
            }
        }
        if let Some(cue) = heard {
            self.play(cue);
        }
        Task::none()
    }

    /// Mostra o resumo e o acrescenta a um arquivo ao lado do programa.
    ///
    /// Só tem medidas: nada do que foi dito ou mostrado, nem o convite.
    fn report(&self) {
        if let Some(summary) = self.summary() {
            save(&summary);
        }
    }

    #[allow(clippy::cast_precision_loss)]
    fn summary(&self) -> Option<String> {
        let (Stage::InCall(call), Some(connected)) = (&self.stage, self.numbers.connected) else {
            return None;
        };
        let seconds = connected.elapsed().as_secs_f64();
        let details = call.state.details();
        let mut voice = self.numbers.voice.clone();
        voice.sort_unstable();
        let at = |percent: usize| {
            let index = (voice.len() * percent).div_ceil(100).saturating_sub(1);
            voice.get(index).map_or(0.0, |nanos| *nanos as f64 / 1e6)
        };
        let totals = call.screen.totals();
        let rates = Rates::between(Totals::default(), totals, connected.elapsed());
        let read = |value: &std::sync::atomic::AtomicU32| value.load(Ordering::Relaxed);
        Some(format!(
            "chamada de {seconds:.0} s\n\
             voz: recebida {} perdida {}, atraso P50 {:.1} P95 {:.1} máx {:.1} ms\n\
             tela: {} quadros recebidos, {} mostrados ({:.1} FPS), atraso médio {:.1} ms, \
             {:.1} Mbps, {} reparos\n\
             rede: ida e volta {:.2} ms, banda {:.1} Mbps, combinados {:?}, recebendo {:?}, \
             enviando {:?}, erro {:?}\n\
             própria tela: {} Hz, {} quadros enviados, {} perdidos, codificação média {:.1} ms, \
             dos quais {:.1} esperando, {:.1} presos no codificador\n\
             codificador usado: {}",
            read(&call.state.voice_received),
            read(&call.state.voice_lost),
            at(50),
            at(95),
            at(100),
            read(&call.state.video_frames),
            totals.displayed,
            rates.displayed_fps,
            rates.total_ms,
            call.state.video_bytes.load(Ordering::Relaxed) as f64 * 8.0 / 1e6 / seconds,
            read(&call.state.video_repairs),
            call.state.round_trip().as_secs_f64() * 1000.0,
            call.state.bandwidth() / 1e6,
            details.codecs,
            details.received,
            details.encoder,
            details.screen_error,
            call.state.monitor_hertz(),
            read(&call.state.frames_sent),
            read(&call.state.frames_skipped),
            call.state.encoding_time().as_secs_f64() * 1000.0,
            call.state.waiting_time().as_secs_f64() * 1000.0,
            call.state.held_frames(),
            details.used.as_deref().unwrap_or("nenhum"),
        ))
    }

    pub fn subscription(&self) -> Subscription<Message> {
        match self.stage {
            Stage::Home if self.options.run_for.is_none() => Subscription::none(),
            // Redesenhar sem parar tiraria desempenho do jogo.
            Stage::Gaming(..) => iced::time::every(REFRESH).map(Message::Tick),
            _ => window::frames().map(Message::Tick),
        }
    }

    pub fn view(&self) -> Element<'_, Message> {
        let content = match &self.stage {
            Stage::Home => self.home(),
            Stage::Hosting(_, invite, copied) => self.hosting(invite, *copied),
            Stage::Joining(_) => self.joining(),
            Stage::Measuring(measurement, done) => self.measuring(*done, measurement.total),
            Stage::Gaming(_, progress) => self.gaming(progress),
            Stage::InCall(call) => self.in_call(call),
        };
        container(content).padding(16).into()
    }

    fn languages(&self) -> Element<'_, Message> {
        row![
            space::horizontal(),
            text(self.language.texts().common.language).size(14),
            pick_list(Language::ALL, Some(self.language), Message::LanguageSelected),
        ]
        .spacing(16)
        .align_y(Center)
        .into()
    }

    fn home(&self) -> Element<'_, Message> {
        let t = &self.language.texts().call;
        let notice = self.notice.as_ref().map(|notice| {
            text(match notice {
                Notice::InvalidInvite => t.invalid_invite.to_owned(),
                Notice::Ended => t.ended.to_owned(),
                Notice::Failed(reason) => (t.call_failed)(reason),
                Notice::Measured(text) => format!("{}\n\n{text}", t.measured),
                Notice::GameFailed(reason) => reason.clone(),
                Notice::GameDenied => t.game_denied.to_owned(),
            })
        });
        let join = row![
            text_input(t.invite_hint, &self.typed)
                .on_input(Message::Typed)
                .on_submit(Message::Join)
                .padding(8),
            action(t.join, theme::SMALL, Message::Join).style(theme::secondary),
        ]
        .spacing(8);
        let measure = action(t.measure, 360.0, Message::Measure).style(theme::quiet);
        let card = |content| container(content).style(theme::panel).padding(24).width(Fill);
        let form = column![
            text(t.intro).size(18).font(fonts::SEMIBOLD),
            card(column![action(t.host, theme::MEDIUM, Message::Host)]),
            card(column![join]),
            measure,
            action(t.game, 360.0, Message::MeasureGame).style(theme::quiet),
        ]
        .push(notice)
        .spacing(16)
        .max_width(560);
        column![self.languages(), center(form)].into()
    }

    fn hosting<'a>(&'a self, invite: &Invite, copied: bool) -> Element<'a, Message> {
        let t = &self.language.texts().call;
        let form = column![
            text(t.invite_label).size(12).font(fonts::MEDIUM).color(theme::SECONDARY_TEXT),
            text(invite.to_string()).size(18).font(fonts::SEMIBOLD),
            row![
                action(if copied { t.copied } else { t.copy }, theme::LARGE, Message::CopyInvite),
                action(t.cancel, theme::SMALL, Message::Cancel).style(theme::secondary),
            ]
            .spacing(8),
            text(t.waiting),
            text(t.firewall).size(14),
        ]
        .spacing(16)
        .max_width(560);
        column![self.languages(), center(form)].into()
    }

    fn joining(&self) -> Element<'_, Message> {
        let t = &self.language.texts().call;
        let form = column![
            text(t.connecting),
            action(t.cancel, theme::SMALL, Message::Cancel).style(theme::secondary)
        ]
        .spacing(16);
        column![self.languages(), center(form)].into()
    }

    fn measuring(&self, done: usize, total: usize) -> Element<'_, Message> {
        let t = &self.language.texts().call;
        // A barra anda sem parar para a tela sempre ter quadros novos.
        let phase = self.numbers.refreshed.elapsed().as_secs_f32() / 2.0;
        let form = column![
            text(t.measuring),
            text(format!("{done} / {total}")).size(18).font(fonts::BOLD),
            progress_bar(0.0..=1.0, phase.fract()),
        ]
        .spacing(16)
        .max_width(560);
        column![self.languages(), center(form)].into()
    }

    fn gaming(&self, progress: &game::Progress) -> Element<'_, Message> {
        let t = &self.language.texts().call;
        let (message, count) = match progress {
            game::Progress::Running(index, total) => {
                (t.game_running, Some(format!("{index} / {total}")))
            }
            game::Progress::Paused => (t.game_paused, None),
            _ => (t.game_waiting, None),
        };
        let form = column![text(message)]
            .push(count.map(|count| text(count).size(18).font(fonts::BOLD)))
            .push(action(t.cancel, theme::SMALL, Message::Cancel).style(theme::secondary))
            .spacing(16)
            .max_width(560);
        column![self.languages(), center(form)].into()
    }

    fn in_call<'a>(&'a self, call: &'a Call) -> Element<'a, Message> {
        let t = &self.language.texts().call;
        let muted = call.state.muted.load(Ordering::Relaxed);
        let sharing = call.is_sharing();
        let status = [muted.then_some(t.muted), sharing.then_some(t.sharing)];
        let status = status.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let mute = if muted {
            media(t.unmute, Message::ToggleMute).style(theme::muted)
        } else {
            media(t.mute, Message::ToggleMute).style(theme::secondary)
        };
        let share = if sharing { t.stop_sharing } else { t.share };
        let controls = row![
            mute,
            media(share, Message::ToggleShare),
            text(status).size(14).color(theme::SECONDARY_TEXT),
            space::horizontal(),
            media(t.leave, Message::Leave).style(theme::danger).width(theme::SMALL),
        ]
        .spacing(8)
        .align_y(Center);
        let controls = container(controls).style(theme::panel).padding([8, 12]);
        column![self.stage_view(call), self.numbers.view(self.language, call), controls]
            .spacing(16)
            .into()
    }

    fn stage_view<'a>(&'a self, call: &'a Call) -> Element<'a, Message> {
        let t = &self.language.texts().call;
        // Fica sempre na janela: é por ele que a decodificação descobre a placa usada.
        let screen = shader(Screen { shared: call.screen.clone() }).width(Fill).height(Fill);
        let details = call.state.details();
        let message = if let Some(reason) = &details.screen_error {
            Some((t.screen_failed)(reason))
        } else if !call.state.connected.load(Ordering::Relaxed) {
            Some(t.connecting.to_owned())
        } else if !call.state.remote_sharing.load(Ordering::Relaxed) {
            Some(t.no_screen.to_owned())
        } else if call.screen.latest().is_none() {
            Some(t.waiting_screen.to_owned())
        } else {
            None
        };
        let cover = message.map(|message| center(text(message)).style(theme::panel));
        stack![screen].push(cover).width(Fill).height(Fill).into()
    }
}

impl Numbers {
    #[allow(clippy::cast_precision_loss)]
    fn refresh(&mut self, call: &mut Call, now: Instant) {
        let delays = call.voice_delays();
        if let Some(last) = delays.last() {
            self.voice_ms = *last as f64 / 1e6;
        }
        if self.connected.is_some() {
            self.voice.extend(delays);
        }
        let elapsed = now.saturating_duration_since(self.refreshed);
        if elapsed >= REFRESH {
            let totals = call.screen.totals();
            self.rates = Rates::between(self.totals, totals, elapsed);
            self.totals = totals;
            self.refreshed = now;
        }
    }

    fn view<'a>(&'a self, language: Language, call: &'a Call) -> Element<'a, Message> {
        let texts = language.texts();
        let t = &texts.call;
        let number = |value, unit| format!("{} {unit}", language.decimal(value, 1));
        let details = call.state.details();
        let size = call
            .screen
            .latest()
            .map_or_else(|| "–".to_owned(), |f| format!("{} × {}", f.width, f.height));
        let codec = details.received.map_or_else(|| "–".to_owned(), |c| format!("{c:?}"));
        let count = |value: &std::sync::atomic::AtomicU32| value.load(Ordering::Relaxed);
        row![
            statistic(texts.capture.resolution, size),
            statistic(t.codec, codec),
            statistic(texts.capture.displayed, number(self.rates.displayed_fps, "FPS")),
            statistic(t.screen_delay, number(self.rates.total_ms, "ms")),
            statistic(t.voice_delay, number(self.voice_ms, "ms")),
            statistic(t.round_trip, number(call.state.round_trip().as_secs_f64() * 1e3, "ms")),
            statistic(t.bandwidth, number(call.state.bandwidth() / 1e6, "Mbps")),
            statistic(t.voice_lost, count(&call.state.voice_lost).to_string()),
            statistic(t.repairs, count(&call.state.video_repairs).to_string()),
        ]
        .spacing(8)
        .into()
    }
}

/// Coberta por outra janela, a barra da medição para de mudar a tela e estraga os números.
fn keep_on_top(on: bool) -> Task<Message> {
    let level = if on { window::Level::AlwaysOnTop } else { window::Level::Normal };
    window::latest().and_then(move |id| window::set_level(id, level))
}

/// Mostra o texto e o acrescenta ao arquivo de medidas, ao lado do programa.
fn save(text: &str) {
    println!("{text}");
    let saved = std::env::current_exe().and_then(|program| {
        let path = program.with_file_name("resumo-chamadas.txt");
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
        writeln!(file, "{text}\n")
    });
    if let Err(error) = saved {
        eprintln!("resumo não gravado: {error}");
    }
}

fn action(label: &str, width: f32, message: Message) -> button::Button<'_, Message> {
    button(text(label).size(14).font(fonts::BOLD).center().width(Fill).height(Fill))
        .style(theme::primary)
        .padding([0, theme::BUTTON_PADDING])
        .height(theme::CONTROL)
        .width(width)
        .on_press(message)
}

/// Botão da barra da chamada, com tamanho fixo.
fn media(label: &str, message: Message) -> button::Button<'_, Message> {
    let (height, width) = theme::MEDIA;
    button(text(label).size(13).font(fonts::SEMIBOLD).center().width(Fill).height(Fill))
        .style(theme::primary)
        .padding([0, theme::BUTTON_PADDING])
        .height(height)
        .width(width)
        .on_press(message)
}

/// Largura igual para todos, para os números não empurrarem os vizinhos.
fn statistic(label: &str, value: String) -> Element<'_, Message> {
    column![
        text(label).size(12).font(fonts::MEDIUM).color(theme::SECONDARY_TEXT),
        text(value).size(14).font(fonts::BOLD)
    ]
    .spacing(4)
    .width(Fill)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Largura do texto desenhado com um dos arquivos da Figtree.
    fn width(text: &str, size: f32, file: usize) -> f32 {
        let face = ttf_parser::Face::parse(fonts::FILES[file], 0).unwrap();
        let units: u32 = text
            .chars()
            .map(|letter| {
                let glyph = face.glyph_index(letter).unwrap_or_else(|| panic!("sem {letter:?}"));
                u32::from(face.glyph_hor_advance(glyph).unwrap())
            })
            .sum();
        #[allow(clippy::cast_precision_loss)]
        let units = units as f32;
        units * size / f32::from(face.units_per_em())
    }

    #[test]
    fn every_label_fits_its_fixed_button() {
        const SEMIBOLD: usize = 2;
        const BOLD: usize = 3;
        for language in Language::ALL {
            let t = &language.texts().call;
            let actions = [
                (t.join, theme::SMALL),
                (t.cancel, theme::SMALL),
                (t.host, theme::MEDIUM),
                (t.copy, theme::LARGE),
                (t.copied, theme::LARGE),
                (t.measure, 360.0),
                (t.game, 360.0),
            ];
            let media = [t.mute, t.unmute, t.share, t.stop_sharing].map(|t| (t, theme::MEDIA.1));
            let labels = actions
                .iter()
                .map(|(label, space)| (*label, *space, width(label, 14.0, BOLD)))
                .chain(
                    media
                        .iter()
                        .map(|(label, space)| (*label, *space, width(label, 13.0, SEMIBOLD))),
                )
                .chain([(t.leave, theme::SMALL, width(t.leave, 13.0, SEMIBOLD))]);
            for (label, space, needed) in labels {
                let space = space - f32::from(theme::BUTTON_PADDING) * 2.0;
                assert!(
                    needed <= space,
                    "{language}: “{label}” precisa de {needed:.0}, há {space}"
                );
            }
        }
    }
}
