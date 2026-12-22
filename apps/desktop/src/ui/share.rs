//! Compartilhar tela: o que, com que som e em que qualidade.

use std::collections::BTreeSet;
use std::fmt;

use bandolargo_i18n::Texts;
use bandolargo_storage::{Encoder, SharedSound, Video, VideoFormat};
use bandolargo_video::{Device, Quality, Region, Source, SourceId, list, preview};
use iced::widget::image::{self, Handle};
use iced::widget::{checkbox, column, container, grid, radio, responsive, row, stack, text};
use iced::{Center, ContentFit, Element, Fill};

use super::button::button;
use super::frame::bar;
use super::icons::{self, Icon};
use super::motion::enter;
use super::reach::toggle;
use super::theme::{self, Kind};
use super::widgets::{
    action, alert, caption, card, field, footer, good, quiet, scroll, segmented, select, shorten,
    small, title,
};
use super::{fonts, lobby, region};
use crate::app::Message;
use crate::sharing::{Choice, Sound};

/// Miniatura de janela, e de monitor, que também serve para marcar a região.
const WINDOW_PICTURE: (u32, u32) = (480, 270);
const MONITOR_PICTURE: (u32, u32) = (1280, 720);
/// Altura da imagem em cada cartão.
const PICTURE: f32 = 132.0;
/// Largura mínima para três cartões por linha e duas colunas de opções.
const WIDE: f32 = 760.0;
/// Letras do nome que cabem em um cartão.
const LONGEST_NAME: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kinds {
    Windows,
    Monitors,
    Region,
}

/// Que som vai junto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundChoice {
    Nothing,
    Window,
    Computer,
    Programs,
}

#[derive(Debug, Clone)]
pub struct Choosable {
    pub source: Source,
    pub picture: Option<Handle>,
}

/// O que a procura em segundo plano encontrou.
#[derive(Debug, Clone)]
pub struct Found {
    pub sources: Vec<Choosable>,
    /// Este Windows separa o som por programa.
    pub sound: bool,
}

#[derive(Debug, Clone)]
pub enum ShareMessage {
    Open,
    Close,
    Kinds(Kinds),
    Refresh,
    Found(Found),
    Pick(SourceId),
    Region(Region),
    Sound(SoundChoice),
    Program(u32, bool),
    Height(u32),
    Rate(u32),
    Encoder(Encoder),
    Format(VideoFormat),
    Upload(u32),
    Start,
    Stop,
    ToggleSound,
}

/// Lista o que dá para compartilhar, com miniaturas. Leva até alguns segundos.
pub fn find() -> Found {
    let picture = |source: &Source| {
        let limit = if matches!(source.id, SourceId::Monitor(_)) {
            MONITOR_PICTURE
        } else {
            WINDOW_PICTURE
        };
        let preview = preview(source, limit)?;
        Some(Handle::from_rgba(preview.size.0, preview.size.1, preview.pixels))
    };
    let sources = list().into_iter().map(|source| Choosable { picture: picture(&source), source });
    Found { sources: sources.collect(), sound: bandolargo_audio::ScreenSound::is_supported() }
}

/// Quem codifica, como escolhido em Preferências.
pub fn device(video: &Video) -> Device {
    match &video.encoder {
        Encoder::Automatic => Device::Automatic,
        Encoder::Processor => Device::Processor,
        Encoder::Card(name) => Device::Card(name.clone()),
    }
}

/// Escolhas ainda não confirmadas.
#[derive(Debug, Clone)]
pub struct Page {
    kinds: Kinds,
    found: Option<Found>,
    window: Option<SourceId>,
    monitor: Option<SourceId>,
    region: Option<Region>,
    sound: SoundChoice,
    programs: BTreeSet<u32>,
}

impl Page {
    /// `current` é o que já está sendo compartilhado.
    pub fn new(preferred: SharedSound, current: Option<&Choice>) -> Self {
        let sound = match preferred {
            SharedSound::Nothing => SoundChoice::Nothing,
            SharedSound::Window => SoundChoice::Window,
            SharedSound::Computer => SoundChoice::Computer,
        };
        let mut page = Self {
            kinds: Kinds::Windows,
            found: None,
            window: None,
            monitor: None,
            region: None,
            sound,
            programs: BTreeSet::new(),
        };
        if let Some(choice) = current {
            page.region = choice.region;
            (page.kinds, page.window, page.monitor) = match (choice.source.id, choice.region) {
                (id @ SourceId::Window(_), _) => (Kinds::Windows, Some(id), None),
                (id, None) => (Kinds::Monitors, None, Some(id)),
                (id, Some(_)) => (Kinds::Region, None, Some(id)),
            };
            page.sound = match &choice.sound {
                Sound::Nothing => SoundChoice::Nothing,
                Sound::Computer => SoundChoice::Computer,
                Sound::Programs(ids)
                    if Some(ids.as_slice()) == choice.source.process.as_slice().into() =>
                {
                    SoundChoice::Window
                }
                Sound::Programs(ids) => {
                    page.programs.extend(ids);
                    SoundChoice::Programs
                }
            };
        }
        page
    }

    /// O que muda só nesta página. O resto é preferência gravada.
    pub fn update(&mut self, message: ShareMessage) {
        match message {
            ShareMessage::Kinds(kinds) => self.kinds = kinds,
            ShareMessage::Found(found) => {
                let is_there = |id: SourceId| found.sources.iter().any(|it| it.source.id == id);
                self.window = self.window.filter(|id| is_there(*id));
                let mut all = found.sources.iter().map(|it| it.source.id);
                let first = all.find(|id| matches!(id, SourceId::Monitor(_)));
                self.monitor = self.monitor.filter(|id| is_there(*id)).or(first);
                self.found = Some(found);
            }
            ShareMessage::Pick(id @ SourceId::Window(_)) => self.window = Some(id),
            ShareMessage::Pick(id) => {
                if self.monitor != Some(id) {
                    self.region = None;
                }
                self.monitor = Some(id);
            }
            ShareMessage::Region(region) => self.region = Some(region),
            ShareMessage::Sound(sound) => self.sound = sound,
            ShareMessage::Program(id, true) => {
                self.programs.insert(id);
            }
            ShareMessage::Program(id, false) => {
                self.programs.remove(&id);
            }
            _ => {}
        }
    }

    fn chosen(&self) -> Option<&Choosable> {
        let id = if self.kinds == Kinds::Windows { self.window } else { self.monitor }?;
        self.found.as_ref()?.sources.iter().find(|it| it.source.id == id)
    }

    /// Só o que é possível aqui. Nunca troca por algo mais amplo do que a pessoa pediu.
    pub fn sound(&self) -> SoundChoice {
        let supported = self.found.as_ref().is_none_or(|found| found.sound);
        match self.sound {
            _ if !supported => SoundChoice::Nothing,
            SoundChoice::Window if self.kinds != Kinds::Windows => SoundChoice::Nothing,
            sound => sound,
        }
    }

    /// `None` enquanto falta escolher algo.
    pub fn choice(&self, video: &Video) -> Option<Choice> {
        let chosen = self.chosen()?;
        let region = match self.kinds {
            Kinds::Region => Some(self.region?),
            Kinds::Windows | Kinds::Monitors => None,
        };
        let sound = match self.sound() {
            SoundChoice::Nothing => Sound::Nothing,
            SoundChoice::Computer => Sound::Computer,
            SoundChoice::Window => Sound::Programs(vec![chosen.source.process?]),
            SoundChoice::Programs if self.programs.is_empty() => Sound::Nothing,
            SoundChoice::Programs => Sound::Programs(self.programs.iter().copied().collect()),
        };
        Some(Choice {
            source: chosen.source.clone(),
            region,
            quality: Quality {
                height: Some(video.height).filter(|height| *height > 0),
                fps: video.fps,
            },
            format: video.format,
            device: device(video),
            sound,
            upload: video.upload * 1_000_000,
            picture: chosen.picture.clone(),
        })
    }
}

/// Opção de lista com o nome já traduzido.
#[derive(Debug, Clone, PartialEq)]
struct Named<T>(T, String);

impl<T> fmt::Display for Named<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.1)
    }
}

fn named<'a, T: Clone + PartialEq + 'a>(
    label: &'a str,
    options: impl IntoIterator<Item = (T, String)>,
    selected: &T,
    on_select: impl Fn(T) -> ShareMessage + 'a,
) -> Element<'a, Message> {
    let options: Vec<_> = options.into_iter().map(|(value, name)| Named(value, name)).collect();
    let selected = options.iter().find(|option| option.0 == *selected).cloned();
    let list =
        select(options, selected, move |option: Named<T>| Message::Share(on_select(option.0)));
    field(label, list).width(Fill).into()
}

pub fn height_name(t: &Texts, height: u32) -> String {
    match height {
        0 => t.share.native.to_owned(),
        2160 => "4K (2160p)".to_owned(),
        height => format!("{height}p"),
    }
}

/// Resolução e taxa de quadros, iguais aqui e em Preferências.
pub fn quality<'a>(t: &'a Texts, video: &Video) -> Element<'a, Message> {
    let heights = Video::HEIGHTS.map(|height| (height, height_name(t, height)));
    let rates = Video::RATES.map(|rate| (rate, format!("{rate} FPS")));
    row![
        named(t.share.resolution, heights, &video.height, ShareMessage::Height),
        named(t.share.rate, rates, &video.fps, ShareMessage::Rate),
    ]
    .spacing(12)
    .into()
}

pub fn encoder<'a>(t: &'a Texts, video: &Video, cards: &[String]) -> Element<'a, Message> {
    let mut options = vec![(Encoder::Automatic, t.share.encoder_auto.to_owned())];
    options.extend(cards.iter().map(|card| (Encoder::Card(card.clone()), card.clone())));
    options.push((Encoder::Processor, t.share.encoder_cpu.to_owned()));
    // Uma placa que saiu do computador volta ao automático.
    let known = options.iter().any(|(value, _)| *value == video.encoder);
    let selected = if known { video.encoder.clone() } else { Encoder::Automatic };
    named(t.share.encoder, options, &selected, ShareMessage::Encoder)
}

pub fn format<'a>(t: &'a Texts, video: &Video) -> Element<'a, Message> {
    let options = [
        (VideoFormat::Automatic, t.share.automatic.to_owned()),
        (VideoFormat::Av1, "AV1".to_owned()),
        (VideoFormat::H264, "H.264".to_owned()),
    ];
    named(t.share.format, options, &video.format, ShareMessage::Format)
}

#[derive(Clone, Copy)]
pub struct Share<'a> {
    pub t: &'a Texts,
    pub page: &'a Page,
    pub video: &'a Video,
    pub cards: &'a [String],
    /// Já está compartilhando.
    pub live: bool,
    /// Outras pessoas na sala.
    pub others: usize,
}

impl<'a> Share<'a> {
    pub fn view(self) -> Element<'a, Message> {
        let t = &self.t.share;
        let top = row![
            lobby::back(self.t.settings.back).on_press(Message::Share(ShareMessage::Close)),
            column![title(t.title), caption(t.subtitle)].spacing(2)
        ]
        .spacing(12)
        .align_y(Center);
        let body = responsive(move |size| {
            let wide = size.width > WIDE;
            let options: Element<'_, Message> = if wide {
                row![self.sound(), self.quality()].spacing(16).into()
            } else {
                column![self.sound(), self.quality()].spacing(16).into()
            };
            let content =
                column![self.tabs(), self.sources(wide), options].spacing(16).max_width(960);
            scroll(container(content).padding([16, 24]).center_x(Fill))
        });
        column![bar(top), enter(3 + self.page.kinds as u64, body), self.dock()].into()
    }

    fn tabs(self) -> Element<'a, Message> {
        let t = &self.t.share;
        segmented(
            [(Kinds::Windows, t.window), (Kinds::Monitors, t.monitor), (Kinds::Region, t.region)],
            &self.page.kinds,
            |kinds| Message::Share(ShareMessage::Kinds(kinds)),
        )
    }

    fn sources(self, wide: bool) -> Element<'a, Message> {
        let t = &self.t.share;
        let Some(found) = &self.page.found else {
            return container(quiet(t.loading)).center_x(Fill).height(PICTURE).into();
        };
        let wants_windows = self.page.kinds == Kinds::Windows;
        let sources: Vec<_> = found
            .sources
            .iter()
            .filter(|it| matches!(it.source.id, SourceId::Window(_)) == wants_windows)
            .collect();
        if self.page.kinds == Kinds::Region && sources.len() == 1 {
            return self.region();
        }
        let is_empty = sources.is_empty();
        let cards = sources.into_iter().enumerate().map(|(index, it)| self.source(index, it));
        let refresh = small(t.refresh, Kind::Secondary, theme::MEDIUM)
            .on_press(Message::Share(ShareMessage::Refresh));
        column![]
            .push(is_empty.then(|| quiet(t.no_windows)))
            .push(
                grid(cards)
                    .columns(if wide { 3 } else { 2 })
                    .spacing(12)
                    .height(iced::widget::grid::Sizing::EvenlyDistribute(iced::Shrink)),
            )
            .push((self.page.kinds == Kinds::Region).then(|| self.region()))
            .push(wants_windows.then_some(refresh))
            .spacing(12)
            .into()
    }

    fn source(self, index: usize, it: &'a Choosable) -> Element<'a, Message> {
        let t = &self.t.share;
        let Source { id, name, size: (width, height), hertz, is_primary, .. } = &it.source;
        let is_monitor = matches!(id, SourceId::Monitor(_));
        let name = match (is_monitor, is_primary) {
            (false, _) => shorten(name, LONGEST_NAME),
            (true, true) => (t.main_monitor)(&(index + 1).to_string()),
            (true, false) => (t.monitor_name)(&(index + 1).to_string()),
        };
        let mut detail = format!("{width} × {height}");
        if is_monitor && *hertz > 0 {
            detail = format!("{detail} · {} Hz", hertz.next_multiple_of(5).min(hertz + 1));
        }
        let picture: Element<'_, Message> = match &it.picture {
            Some(handle) => {
                image::Image::new(handle.clone()).content_fit(ContentFit::Contain).into()
            }
            None => icons::icon(Icon::Screen, 32.0, |c| c.muted).into(),
        };
        let picture = container(picture)
            .center_x(Fill)
            .center_y(PICTURE)
            .padding(4)
            .style(theme::plain(|c| c.inset));
        let words = column![
            text(name).size(13).font(fonts::BOLD).wrapping(text::Wrapping::None),
            caption(detail)
        ]
        .spacing(2);
        let words = container(words).padding([8, 10]).width(Fill).clip(true);
        let selected = self.page.chosen().is_some_and(|chosen| chosen.source.id == *id);
        button(column![picture, words])
            .padding(5)
            .width(Fill)
            .kind(if selected { Kind::Selected } else { Kind::Secondary })
            .on_press(Message::Share(ShareMessage::Pick(*id)))
            .into()
    }

    /// A imagem do monitor escolhido, para arrastar em cima.
    fn region(self) -> Element<'a, Message> {
        let Some(chosen) = self.page.chosen() else { return iced::widget::space().into() };
        let (width, height) = chosen.source.size;
        #[allow(clippy::cast_precision_loss)]
        let shape = height.max(1) as f32 / width.max(1) as f32;
        let hint = caption(self.t.share.draw);
        let area = responsive(move |size| {
            let picture = chosen.picture.clone().map(|handle| {
                image::Image::new(handle).width(Fill).height(Fill).content_fit(ContentFit::Fill)
            });
            let picker = region::picker(self.page.region, |region| {
                Message::Share(ShareMessage::Region(region))
            });
            let width = size.width.min(size.height / shape);
            let area = stack![].push(picture).push(picker).width(width).height(width * shape);
            container(area).center(Fill).into()
        })
        .height(400);
        column![hint, container(area).style(theme::inset).padding(2)].spacing(8).into()
    }

    fn sound(self) -> Element<'a, Message> {
        let t = &self.t.share;
        let supported = self.page.found.as_ref().is_none_or(|found| found.sound);
        let selected = self.page.sound();
        let choice = |value: SoundChoice, label: &'a str| -> Element<'a, Message> {
            let possible = match value {
                SoundChoice::Nothing => true,
                SoundChoice::Window => supported && self.page.kinds == Kinds::Windows,
                SoundChoice::Computer | SoundChoice::Programs => supported,
            };
            if possible {
                let on_pick = |value| Message::Share(ShareMessage::Sound(value));
                let choice = radio(label, value, Some(selected), on_pick)
                    .size(18)
                    .text_size(14)
                    .style(theme::choice);
                toggle(choice, on_pick(value))
            } else {
                // Impossível aqui: aparece apagado, no mesmo lugar.
                row![
                    icons::icon(Icon::Forbidden, 18.0, |c| c.muted),
                    text(label).size(14).style(theme::tinted(|c| c.muted))
                ]
                .spacing(8)
                .align_y(Center)
                .into()
            }
        };
        let content = column![
            column![text(t.sound).size(14).font(fonts::BOLD), caption(t.sound_hint)].spacing(2),
            choice(SoundChoice::Nothing, t.sound_none),
            choice(SoundChoice::Window, t.sound_window),
            choice(SoundChoice::Computer, t.sound_all),
            choice(SoundChoice::Programs, t.sound_pick),
        ]
        .push((selected == SoundChoice::Programs).then(|| self.programs()))
        .push((!supported).then(|| caption(t.sound_unsupported)))
        .spacing(12);
        card(content).width(Fill).into()
    }

    /// Programas com janela aberta, uma vez cada.
    fn programs(self) -> Element<'a, Message> {
        let mut seen = BTreeSet::new();
        let sources = self.page.found.iter().flat_map(|found| &found.sources);
        let programs = sources.filter_map(|it| Some((it.source.process?, &it.source.name)));
        let boxes = programs.filter(|(id, _)| seen.insert(*id)).map(|(id, name)| {
            let on = self.page.programs.contains(&id);
            let message = move |on| Message::Share(ShareMessage::Program(id, on));
            let check = checkbox(on)
                .label(shorten(name, 48))
                .on_toggle(message)
                .size(18)
                .text_size(13)
                .text_wrapping(text::Wrapping::None)
                .style(theme::check);
            toggle(container(check).width(Fill).clip(true), message(!on))
        });
        let boxes: Vec<Element<'_, Message>> = boxes.collect();
        container(column(boxes).spacing(8)).padding(12).width(Fill).style(theme::inset).into()
    }

    fn quality(self) -> Element<'a, Message> {
        let heading = text(self.t.share.quality).size(14).font(fonts::BOLD);
        let content =
            column![heading, quality(self.t, self.video), encoder(self.t, self.video, self.cards),]
                .spacing(12);
        card(content).width(Fill).into()
    }

    /// Cabe na conexão? Mostrar antes, e não depois de travar.
    fn capacity(self) -> Element<'a, Message> {
        let t = &self.t.share;
        // Sem nada escolhido, conta com a resolução pedida.
        let fits = self.page.choice(self.video).map(|choice| choice.capacity());
        let limit = self.video.upload.to_string();
        let Some(fits) = fits else { return iced::widget::space().into() };
        let words = match fits {
            0 => (t.fits_none)(&limit),
            1 => (t.fits_one)(&limit),
            fits => (t.fits)(&limit, &fits.min(99).to_string()),
        };
        let is_enough = usize::try_from(fits).unwrap_or(0) >= self.others.max(1);
        let words = if is_enough { words } else { format!("{words} {}", t.too_many) };
        if is_enough { good(words) } else { alert(|c| c.warning, "", words, None) }
    }

    fn dock(self) -> Element<'a, Message> {
        let t = &self.t.share;
        let send = Message::Share;
        let others =
            row![
                action(self.t.actions.cancel, Kind::Secondary, theme::MEDIUM)
                    .on_press(send(ShareMessage::Close))
            ]
            .push(self.live.then(|| {
                action(t.stop, Kind::Danger, theme::LARGE).on_press(send(ShareMessage::Stop))
            }))
            .spacing(8);
        let label = if self.live { t.update } else { t.start };
        let ready = self.page.choice(self.video).is_some();
        let main = action(label, Kind::Primary, theme::LARGE)
            .on_press_maybe(ready.then_some(send(ShareMessage::Start)));
        let content = column![self.capacity(), footer(others, main)].spacing(10).max_width(960);
        container(container(content).center_x(Fill))
            .padding([12, 24])
            .style(theme::plain(|c| c.subtle))
            .into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(id: SourceId, process: Option<u32>) -> Choosable {
        let source = Source {
            id,
            name: "Jogo".into(),
            size: (1920, 1080),
            hertz: 60,
            process,
            is_primary: false,
        };
        Choosable { source, picture: None }
    }

    fn page(sound: SharedSound, supported: bool) -> Page {
        let mut page = Page::new(sound, None);
        page.update(ShareMessage::Found(Found {
            sources: vec![
                source(SourceId::Monitor(1), None),
                source(SourceId::Window(2), Some(20)),
                source(SourceId::Window(3), Some(30)),
            ],
            sound: supported,
        }));
        page
    }

    #[test]
    fn sound_is_never_wider_than_asked() {
        let video = Video::default();
        let mut page = page(SharedSound::Window, true);
        assert!(page.choice(&video).is_none(), "nenhuma janela escolhida ainda");
        page.update(ShareMessage::Pick(SourceId::Window(3)));
        assert_eq!(page.choice(&video).unwrap().sound, Sound::Programs(vec![30]));
        // Sair da janela para o monitor não passa a mandar o som do computador.
        page.update(ShareMessage::Kinds(Kinds::Monitors));
        assert_eq!(page.choice(&video).unwrap().sound, Sound::Nothing);
        page.update(ShareMessage::Sound(SoundChoice::Programs));
        assert_eq!(page.choice(&video).unwrap().sound, Sound::Nothing);
        page.update(ShareMessage::Program(20, true));
        assert_eq!(page.choice(&video).unwrap().sound, Sound::Programs(vec![20]));
        let old = self::page(SharedSound::Computer, false);
        assert_eq!(old.sound(), SoundChoice::Nothing);
    }

    #[test]
    fn region_needs_drawing_and_reopening_keeps_the_choice() {
        let video = Video { height: 0, ..Video::default() };
        let mut page = page(SharedSound::Computer, true);
        page.update(ShareMessage::Kinds(Kinds::Region));
        assert!(page.choice(&video).is_none());
        let region = Region { x: 0.0, y: 0.0, width: 0.5, height: 0.5 };
        page.update(ShareMessage::Region(region));
        let choice = page.choice(&video).unwrap();
        assert_eq!((choice.region, choice.quality.height), (Some(region), None));
        let again = Page::new(SharedSound::Nothing, Some(&choice));
        assert_eq!((again.kinds, again.sound), (Kinds::Region, SoundChoice::Computer));
        assert_eq!((again.region, again.monitor), (Some(region), Some(SourceId::Monitor(1))));
        page.update(ShareMessage::Kinds(Kinds::Windows));
        page.update(ShareMessage::Pick(SourceId::Window(2)));
        page.update(ShareMessage::Sound(SoundChoice::Window));
        let again = Page::new(SharedSound::Nothing, page.choice(&video).as_ref());
        assert_eq!((again.kinds, again.sound), (Kinds::Windows, SoundChoice::Window));
    }
}
