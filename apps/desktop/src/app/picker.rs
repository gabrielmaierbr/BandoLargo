//! Escolher emojis e stickers, e fazer um sticker novo.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use iced::widget::image::Handle;
use iced::{Element, Point, Task};
use nekoyobu_hub::Ask;
use nekoyobu_storage::Store;

use super::alerts::Topic;
use super::{App, HubMessage, ImageFor, Message, PhotoMessage, in_background};
use crate::chat::ChatMessage;
use crate::friends::Other;
use crate::portraits::Cut;
use crate::stickers::{self, Look, Sticker};
use crate::ui::menu::Wish;

/// Quantos emojis usados ficam à mão.
const RECENT: usize = 24;
/// Lado da amostra de um sticker que se faz.
const SAMPLE: u32 = 180;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Page {
    #[default]
    Emojis,
    Stickers,
}

/// A janela aberta.
#[derive(Debug, Clone)]
pub struct Picker {
    pub wish: Wish,
    pub at: Option<Point>,
    pub page: Page,
    pub typed: String,
    /// `None` mostra os usados.
    pub group: Option<usize>,
}

#[derive(Debug, Clone)]
pub enum PickerMessage {
    Page(Page),
    Type(String),
    Group(Option<usize>),
    Emoji(String),
    /// Manda este da coleção.
    Sticker(usize),
    /// Escolhe uma imagem para fazer um.
    Make,
    Drop(usize),
    Loaded(Vec<Sticker>),
    Close,
}

/// Um sticker sendo feito: como fica, e a amostra dele.
#[derive(Debug, Clone, Default)]
pub struct Making {
    pub look: Look,
    pub sample: Option<Handle>,
    is_drawing: bool,
    /// Mudou enquanto a amostra era desenhada.
    is_stale: bool,
}

/// Quanto a coleção espera na memória depois de fechada.
const KEPT: Duration = Duration::from_secs(30);

impl App {
    pub(super) fn open_picker(&mut self, wish: Wish, at: Option<Point>) -> Task<Message> {
        self.menu = None;
        // Quem estava nos stickers volta a eles.
        let page = if wish.writes() { self.last_page } else { Page::Emojis };
        self.picker = Some(Picker { wish, at, page, typed: String::new(), group: None });
        self.load_stickers()
    }

    /// Abre a coleção, se ela está à vista e ainda não está na memória.
    pub(super) fn load_stickers(&self) -> Task<Message> {
        let wants = self.picker.as_ref().is_some_and(|picker| picker.page == Page::Stickers);
        let data = self.store.as_ref().and_then(Store::folder);
        let data = data.filter(|_| wants && self.stickers.is_none());
        let Some(data) = data else { return Task::none() };
        in_background(move || stickers::all(&data))
            .map(|all| Message::Picker(PickerMessage::Loaded(all.unwrap_or_default())))
    }

    /// Fechada há um tempo, a coleção sai da memória. São muitas imagens, e abrir de novo é rápido.
    pub(super) fn rest_stickers(&mut self) {
        if self.picker.is_some() || self.stickers.is_none() {
            self.stickers_closed = None;
        } else if self.stickers_closed.get_or_insert_with(Instant::now).elapsed() > KEPT {
            self.stickers = None;
        }
    }

    pub(super) fn pick(&mut self, message: PickerMessage) -> Task<Message> {
        match message {
            PickerMessage::Close => self.picker = None,
            PickerMessage::Loaded(all) => self.stickers = Some(all),
            PickerMessage::Page(page) => {
                self.last_page = page;
                if let Some(picker) = &mut self.picker {
                    picker.page = page;
                }
                return self.load_stickers();
            }
            PickerMessage::Type(typed) => {
                if let Some(picker) = &mut self.picker {
                    picker.typed = typed;
                }
            }
            PickerMessage::Group(group) => {
                if let Some(picker) = &mut self.picker {
                    (picker.group, picker.typed) = (group, String::new());
                }
            }
            PickerMessage::Emoji(emoji) => {
                let Some(wish) = self.picker.as_ref().map(|picker| picker.wish) else {
                    return Task::none();
                };
                self.remember_emoji(&emoji);
                if let Wish::React(id) = wish {
                    self.picker = None;
                    self.react(id, &emoji);
                    return Task::none();
                }
                let other = other_of(wish);
                let chat = other.map_or(Some(&self.talk), |other| self.talk_of(other));
                let draft = chat.map(|talk| format!("{}{emoji}", talk.chat.draft));
                let Some(draft) = draft else { return Task::none() };
                return self.update(to(wish, ChatMessage::Draft(draft)));
            }
            PickerMessage::Sticker(at) => {
                let path = self.stickers.as_ref().and_then(|all| all.get(at));
                let picker = self.picker.take();
                if let Some((path, picker)) = path.map(|it| it.path.clone()).zip(picker) {
                    return self.update(to(picker.wish, ChatMessage::Sticker(path)));
                }
            }
            PickerMessage::Make => {
                self.picker = None;
                self.image_for = ImageFor::Sticker;
                self.making = Making::default();
                return self.photo(PhotoMessage::Choose);
            }
            PickerMessage::Drop(at) => {
                if let Some(all) = self.stickers.as_mut().filter(|all| at < all.len()) {
                    let _ = std::fs::remove_file(all.remove(at).path);
                }
            }
        }
        Task::none()
    }

    fn remember_emoji(&mut self, emoji: &str) {
        let recent = &mut self.settings.interface.emojis;
        recent.retain(|it| it != emoji);
        recent.insert(0, emoji.to_owned());
        recent.truncate(RECENT);
        self.persist();
    }

    /// Põe a minha reação nesta mensagem do servidor à vista, ou a tira.
    pub(super) fn react(&mut self, id: i64, emoji: &str) {
        let me = self.identity.as_ref().map(|identity| identity.key());
        let live = self.shown().and_then(|index| self.hubs.lives.get(index));
        let Some((live, me)) = live.zip(me) else { return };
        let mine = live.said(id).is_some_and(|said| {
            said.reactions.iter().any(|it| it.emoji == emoji && it.who.contains(&me))
        });
        live.ask(Ask::React { id, emoji: emoji.to_owned(), on: !mine });
    }

    /// Guarda na coleção uma imagem que já está neste computador.
    pub(super) fn keep_sticker(&self, from: PathBuf) -> Task<Message> {
        let Some(data) = self.store.as_ref().and_then(Store::folder) else { return Task::none() };
        in_background(move || stickers::keep_file(&data, &from).ok())
            .map(|path| Message::Photo(PhotoMessage::Stuck(path.flatten())))
    }

    /// Desenha a amostra de novo. Uma de cada vez: arrastar pede muitas.
    pub(super) fn sample_sticker(&mut self) -> Task<Message> {
        let Some((draft, cut)) = self.cropping.clone() else { return Task::none() };
        if self.image_for != ImageFor::Sticker {
            return Task::none();
        }
        if self.making.is_drawing {
            self.making.is_stale = true;
            return Task::none();
        }
        (self.making.is_drawing, self.making.is_stale) = (true, false);
        let look = self.making.look;
        in_background(move || {
            let made = stickers::make(&draft, cut, look, SAMPLE);
            Handle::from_rgba(made.width(), made.height(), made.into_raw())
        })
        .map(|sample| Message::Photo(PhotoMessage::Sample(sample)))
    }

    pub(super) fn sampled(&mut self, sample: Option<Handle>) -> Task<Message> {
        self.making.is_drawing = false;
        self.making.sample = sample.or(self.making.sample.take());
        if self.making.is_stale { self.sample_sticker() } else { Task::none() }
    }

    /// Faz o sticker escolhido e o guarda.
    pub(super) fn make_sticker(
        &self,
        draft: std::sync::Arc<crate::portraits::Draft>,
        cut: Cut,
    ) -> Task<Message> {
        let Some(data) = self.store.as_ref().and_then(Store::folder) else { return Task::none() };
        let look = self.making.look;
        in_background(move || {
            let made = stickers::make(&draft, cut, look, stickers::SIDE);
            stickers::keep(&data, &stickers::png(&made)?, "png").ok()
        })
        .map(|path| Message::Photo(PhotoMessage::Stuck(path.flatten())))
    }

    pub(super) fn picker_view(&self) -> Option<Element<'_, Message>> {
        let leaving = || self.leaving.picker.as_ref();
        let is_leaving = self.picker.is_none();
        let picker = self.picker.as_ref().or_else(leaving)?;
        let recent = &self.settings.interface.emojis;
        let stickers = self.stickers.as_deref();
        let view = iced::widget::responsive(move |window| {
            crate::ui::picker::view(self.t(), picker, recent, stickers, window)
        });
        Some(crate::ui::motion::passing(is_leaving, view))
    }

    /// O sticker está na coleção, ou não deu.
    pub(super) fn stuck(&mut self, path: Option<&Path>) -> Task<Message> {
        let t = &self.t().picker;
        let words = if path.is_some() { t.kept } else { t.failed };
        self.news = Topic::done(path.is_some()).tell(words);
        self.stickers = None;
        self.load_stickers()
    }
}

const fn other_of(wish: Wish) -> Option<Other> {
    match wish {
        Wish::Friend(key) => Some(Other::Friend(key)),
        Wish::Hub(key) => Some(Other::Hub(key)),
        Wish::Room | Wish::React(_) => None,
    }
}

/// A mensagem do chat de onde a janela foi aberta.
pub(super) fn to(wish: Wish, message: ChatMessage) -> Message {
    match wish {
        Wish::Friend(key) => Message::Friend(key, message),
        Wish::Hub(key) => Message::Hub(HubMessage::Chat(key, message)),
        Wish::Room | Wish::React(_) => Message::Chat(message),
    }
}

#[cfg(test)]
mod tests {
    use super::super::Stage;
    use super::super::tests::{app, until};
    use super::*;
    use crate::ui::menu::{Menu, Target};

    /// Um sticker vai sozinho: o que está escrito continua no campo, e quem recebe o salva.
    #[test]
    fn a_sticker_goes_alone_and_is_kept() {
        let place = std::env::temp_dir().join(format!("turma-figura-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&place);
        let (mut ana, mut leo) = (app("Ana"), app("Leo"));
        for (app, name) in [(&mut ana, "ana"), (&mut leo, "leo")] {
            app.store = Some(Store::at(&place.join(name)));
        }
        let _ = ana.update(Message::PrepareRoom);
        let _ = ana.update(Message::Enter);
        let invite = |app: &App| match &app.stage {
            Stage::Call(call) => call.snapshot.invite.as_ref().map(ToString::to_string),
            _ => None,
        };
        until([&mut ana, &mut leo], "convite", |ana, _| invite(ana).is_some());
        let _ = leo.update(Message::Pasted(invite(&ana)));
        let _ = leo.update(Message::PrepareJoin);
        let _ = leo.update(Message::Enter);
        let met = |app: &App| match &app.stage {
            Stage::Call(call) => call.snapshot.people.iter().any(|it| it.connected),
            _ => false,
        };
        until([&mut ana, &mut leo], "conexão", |ana, leo| met(ana) && met(leo));
        leo.newcomers.clear();
        let data = ana.store.as_ref().and_then(Store::folder).unwrap();
        let file = crate::stickers::png(&image::RgbaImage::new(60, 60)).unwrap();
        stickers::keep(&data, &file, "png").unwrap();
        ana.stickers = Some(stickers::all(&data));
        let ana_data = data;
        let _ = ana.update(Message::Chat(ChatMessage::Draft("olha".into())));
        let target = Target::Emoji(Wish::Room);
        let _ = ana.update(Message::Menu(Some(Menu { target, at: None })));
        // Um emoji entra no que se escreve, e a janela continua aberta para outro.
        let _ = ana.update(Message::Picker(PickerMessage::Emoji("🔥".into())));
        assert_eq!(ana.talk.chat.draft, "olha🔥");
        assert_eq!(ana.settings.interface.emojis, ["🔥"]);
        let _ = ana.update(Message::Picker(PickerMessage::Page(Page::Stickers)));
        let _ = ana.update(Message::Picker(PickerMessage::Sticker(0)));
        assert!(ana.picker.is_none() && ana.talk.chat.files.is_empty());
        assert_eq!(ana.talk.chat.draft, "olha🔥");
        let card = |app: &App| Some(app.talk.chat.lines.last()?.files.first()?.clone());
        let name = card(&ana).unwrap().name;
        assert!(stickers::is_sticker(&name) && ana.talk.chat.lines[0].text.is_empty());
        until([&mut ana, &mut leo], "chegar", |_, leo| {
            let Stage::Call(call) = &leo.stage else { return false };
            card(leo).is_some_and(|it| it.name == name && it.here(&call.snapshot).is_some())
        });
        let Stage::Call(call) = &leo.stage else { unreachable!() };
        let here = card(&leo).unwrap().here(&call.snapshot).unwrap().to_owned();
        let data = leo.store.as_ref().and_then(Store::folder).unwrap();
        stickers::keep_file(&data, &here).unwrap();
        assert_eq!(stickers::all(&data).len(), 1);
        // Na próxima vez, ela abre onde ficou.
        let _ = ana.update(Message::Menu(Some(Menu { target, at: None })));
        assert_eq!(ana.picker.as_ref().unwrap().page, Page::Stickers);
        // Aberta, a coleção não sai da memória. Fechada há um tempo, sim.
        ana.rest_stickers();
        assert!(ana.stickers.is_some() && ana.stickers_closed.is_none());
        let open = ana.picker.take();
        ana.rest_stickers();
        assert!(ana.stickers.is_some());
        ana.stickers_closed = Instant::now().checked_sub(KEPT * 2);
        ana.rest_stickers();
        assert!(ana.stickers.is_none());
        (ana.picker, ana.stickers) = (open, Some(stickers::all(&ana_data)));
        let _ = ana.update(Message::Picker(PickerMessage::Drop(0)));
        assert!(ana.stickers.as_ref().unwrap().is_empty());
        let _ = ana.update(Message::Leave);
        let _ = leo.update(Message::Leave);
        let _ = std::fs::remove_dir_all(place);
    }
}
