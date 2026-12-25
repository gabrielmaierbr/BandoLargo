//! Como apareço para os outros: online, ausente, ocupado ou invisível, e o jogo aberto.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use bandolargo_network::{MAX_PHRASE, Mood, Playing, Standing, clean_phrase};
use iced::Task;

use super::{App, Message, Stage, in_background, now};
use crate::ui::menu::{Item, Menu, Target};

/// Sem ninguém mexer no computador por este tempo, apareço como ausente.
const IDLE: Duration = Duration::from_secs(10 * 60);
/// E sem ninguém mexer na janela do programa por este, mesmo usando outro.
const FORGOTTEN: Duration = Duration::from_secs(15 * 60);
/// De quanto em quanto tempo olhar isso.
const LOOK: Duration = Duration::from_secs(10);
/// Quem ainda está escrevendo a frase não a conta letra por letra.
const WRITING: Duration = Duration::from_millis(1200);

#[derive(Debug, Default)]
pub struct Moods {
    /// Ninguém mexe no computador há tempo.
    is_idle: bool,
    looked: Option<Instant>,
    /// O jogo que os amigos veem, pelo número do processo. O nome fica como estava no começo: muitos
    /// jogos mudam o título da janela a toda hora.
    playing: Option<(Option<u32>, Playing)>,
    /// O que já contei aos amigos.
    told: Standing,
    /// A frase que os outros veem, e quando mexi nela pela última vez.
    phrase: String,
    written: Option<Instant>,
}

/// Segundos do programa aberto na última vez em que alguém mexeu na janela dele.
static TOUCHED: AtomicU64 = AtomicU64::new(0);
static BEGAN: LazyLock<Instant> = LazyLock::new(Instant::now);

/// Se isto foi alguém mexendo na janela, anota. Chega a cada passo do mouse: não pede nada à tela.
pub fn touch(event: &iced::Event) {
    use iced::{Event, keyboard, mouse, window};
    let is_touch = matches!(
        event,
        Event::Mouse(
            mouse::Event::CursorMoved { .. }
                | mouse::Event::ButtonPressed(_)
                | mouse::Event::WheelScrolled { .. }
        ) | Event::Keyboard(keyboard::Event::KeyPressed { .. })
            | Event::Window(window::Event::Focused)
    );
    if is_touch {
        TOUCHED.store(BEGAN.elapsed().as_secs(), Ordering::Relaxed);
    }
}

/// Há quanto tempo o programa está aberto.
pub fn open_for() -> Duration {
    BEGAN.elapsed()
}

/// Há quanto tempo ninguém mexe na janela.
fn forgotten() -> Duration {
    let now = BEGAN.elapsed().as_secs();
    Duration::from_secs(now.saturating_sub(TOUCHED.load(Ordering::Relaxed)))
}

/// Ninguém no computador, ou ninguém no programa.
fn is_away(system: Option<Duration>, window: Duration) -> bool {
    system.is_some_and(|idle| idle >= IDLE) || window >= FORGOTTEN
}

impl App {
    /// O que escolhi.
    pub(super) fn chosen_mood(&self) -> Mood {
        Mood::from_code(&self.settings.interface.mood)
    }

    /// Como apareço agora.
    pub(super) fn mood(&self) -> Mood {
        match self.chosen_mood() {
            Mood::Online if self.moods.is_idle => Mood::Away,
            mood => mood,
        }
    }

    /// Nada toca nem interrompe.
    pub(super) fn is_busy(&self) -> bool {
        self.chosen_mood() == Mood::Busy
    }

    pub(super) fn set_mood(&mut self, mood: Mood) {
        mood.code().clone_into(&mut self.settings.interface.mood);
        self.settings.interface.mood_until = None;
        self.persist();
        self.follow_presence();
        // Um servidor antigo não sabe esconder ninguém: melhor dizer do que parecer que deu certo.
        if mood == Mood::Invisible && self.home().hub().shows_everyone() {
            self.news = Some((self.t().moods.old_server.to_owned(), Instant::now()));
        }
    }

    /// A frase do meu perfil, como os outros a veem.
    pub(super) fn phrase(&self) -> &str {
        &self.moods.phrase
    }

    pub(super) fn write_phrase(&mut self, text: String) {
        self.settings.interface.phrase = text.chars().take(MAX_PHRASE).collect();
        self.moods.written = Some(Instant::now());
    }

    /// Conta a frase a todos, depois que a pessoa para de escrever.
    fn follow_phrase(&mut self) {
        if self.moods.written.is_some_and(|at| at.elapsed() < WRITING) {
            return;
        }
        let phrase = clean_phrase(&self.settings.interface.phrase);
        if self.moods.written.take().is_some() {
            self.settings.interface.phrase.clone_from(&phrase);
            self.persist();
        }
        self.hubs.lives.iter().for_each(|live| live.set_phrase(&phrase));
        if self.moods.phrase != phrase {
            if let Some(desk) = &self.circle.desk {
                desk.set_phrase(&phrase);
            }
            let friends = self.circle.lives.values().filter_map(|live| live.link.as_ref());
            friends.for_each(|(_, room)| room.set_phrase(&phrase));
            self.with_room(|room| room.set_phrase(&phrase));
            self.moods.phrase = phrase;
        }
    }

    /// Volta a aparecer online depois deste tempo. `None`: fica até eu mudar.
    pub(super) fn keep_mood(&mut self, seconds: Option<u64>) {
        self.settings.interface.mood_until = seconds.map(|it| now().saturating_add(it));
        self.persist();
    }

    /// Olha se há alguém no computador, e conta a todos o que mudou.
    pub(super) fn follow_mood(&mut self) -> Task<Message> {
        if self.settings.interface.mood_until.is_some_and(|until| until <= now()) {
            self.end_mood();
        }
        self.follow_presence();
        self.follow_phrase();
        if self.moods.looked.is_some_and(|at| at.elapsed() < LOOK) {
            return Task::none();
        }
        self.moods.looked = Some(Instant::now());
        in_background(bandolargo_window::idle).map(|idle| Message::Idle(idle.flatten()))
    }

    pub(super) fn heard_idle(&mut self, idle: Option<Duration>) {
        self.follow_rest(idle);
        // Quem joga com um controle ou conversa não mexe no teclado, e está aqui.
        let is_here = matches!(self.stage, Stage::Call(_)) || self.suggested_game().is_some();
        self.moods.is_idle = !is_here && is_away(idle, forgotten());
        self.follow_presence();
    }

    fn follow_presence(&mut self) {
        let game = self.suggested_game().map(|game| {
            let since = Instant::now().checked_sub(game.running).unwrap_or_else(Instant::now);
            let name = bandolargo_network::clean_name(&game.source.name);
            (game.source.process, Playing { name, since })
        });
        if game.as_ref().map(|(process, _)| process)
            != self.moods.playing.as_ref().map(|(process, _)| process)
        {
            self.moods.playing = game;
        }
        let mood = self.mood();
        self.hubs.lives.iter().for_each(|live| live.set_mood(mood));
        let shows = self.settings.interface.show_game && mood.is_visible();
        let playing = self.moods.playing.as_ref().filter(|_| shows).map(|(_, it)| it.clone());
        let standing = Standing { mood, playing };
        if self.moods.told != standing {
            if let Some(desk) = &self.circle.desk {
                desk.set_presence(standing.clone());
            }
            let rooms = self.circle.lives.values().filter_map(|live| live.link.as_ref());
            rooms.for_each(|(_, room)| room.set_presence(standing.clone()));
            self.moods.told = standing;
        }
    }

    /// O jogo aberto, e desde quando.
    pub(super) fn my_playing(&self) -> Option<&Playing> {
        self.moods.playing.as_ref().map(|(_, playing)| playing)
    }

    /// O que contar a quem se ligar a mim daqui em diante.
    pub(super) const fn standing(&self) -> &Standing {
        &self.moods.told
    }

    /// As opções do meu cartão.
    pub(super) fn my_options(&self) -> (String, Vec<Item<'_>>) {
        let (t, now) = (self.t(), self.chosen_mood());
        let me = self.identity.as_ref().map(|identity| Item::Profile(identity.key()));
        let moods = Mood::ALL
            .map(|mood| Item::Mood(mood_name(t, mood), mood, mood == now, Message::Mood(mood)));
        let mut items: Vec<_> = me.into_iter().chain(moods).collect();
        if now != Mood::Online {
            items.push(Item::More(t.moods.how_long, Target::MoodTime));
        }
        items.push(Item::Action(t.settings.configure, Message::OpenProfile));
        (self.settings.interface.nickname.clone(), items)
    }

    /// Por quanto tempo ficar assim.
    pub(super) fn mood_times(&self) -> (String, Vec<Item<'_>>) {
        let t = self.t();
        let mut items: Vec<_> = crate::ui::ring::times(t)[..4]
            .iter()
            .map(|(label, time)| Item::Action(label, Message::KeepMood(Some(*time))))
            .collect();
        items.push(Item::Action(t.moods.until_changed, Message::KeepMood(None)));
        (mood_name(t, self.chosen_mood()).to_owned(), items)
    }
}

pub fn mood_name(t: &bandolargo_i18n::Texts, mood: Mood) -> &'static str {
    match mood {
        Mood::Online => t.moods.online,
        Mood::Away => t.moods.away,
        Mood::Busy => t.moods.busy,
        Mood::Invisible => t.moods.invisible,
    }
}

/// Abre as opções do meu cartão.
pub const fn my_menu() -> Message {
    Message::Menu(Some(Menu { target: Target::Me, at: None }))
}

#[cfg(test)]
mod tests {
    use bandolargo_audio::Cue;

    use super::super::tests::app;
    use super::*;

    #[test]
    fn a_mood_lasts_as_long_as_asked() {
        let mut ana = app("Ana");
        assert_eq!(ana.mood(), Mood::Online);
        // Quem usa o computador mas esqueceu o programa também está ausente. Quem está nele, não.
        let (some, long) = (Some(Duration::from_secs(30)), FORGOTTEN);
        assert!(is_away(some, long) && is_away(None, long) && is_away(Some(IDLE), Duration::ZERO));
        assert!(!is_away(some, long - Duration::from_secs(1)) && !is_away(None, Duration::ZERO));
        // Parada, aparece ausente, e volta ao mexer.
        ana.heard_idle(Some(IDLE));
        assert_eq!((ana.mood(), ana.chosen_mood()), (Mood::Away, Mood::Online));
        ana.heard_idle(Some(Duration::ZERO));
        assert_eq!(ana.mood(), Mood::Online);
        let _ = ana.update(Message::Mood(Mood::Busy));
        ana.heard_idle(Some(IDLE));
        assert!(ana.mood() == Mood::Busy && ana.is_busy(), "o que escolhi vale mais");
        let _ = ana.update(Message::KeepMood(Some(3600)));
        let _ = ana.follow_mood();
        assert_eq!(ana.mood(), Mood::Busy);
        ana.settings.interface.mood_until = Some(now() - 1);
        ana.moods.is_idle = false;
        let _ = ana.follow_mood();
        assert_eq!(ana.mood(), Mood::Online);
        assert!(ana.settings.interface.mood_until.is_none());
        // Só o que interrompe se cala. Os sons da própria chamada continuam.
        for cue in [Cue::MessagePrivate, Cue::FriendRequest, Cue::JoinRequest, Cue::MessageGroup] {
            assert!(super::super::interrupts(cue));
        }
        assert!(!super::super::interrupts(Cue::MicOff));
    }
}
