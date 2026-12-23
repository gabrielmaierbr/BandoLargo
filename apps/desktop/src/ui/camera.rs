//! Ligar a câmera: escolher, conferir a prévia e só então mostrar aos outros.

use std::fmt;
use std::sync::Arc;

use bandolargo_i18n::Texts;
use bandolargo_storage::Video;
use bandolargo_video::{CameraInfo, CameraTrouble, Quality, Screen};
use iced::widget::{column, container, mouse_area, opaque, row, space, stack, text};
use iced::{Center, Color, Element, Fill, FillPortion};

use super::icons::{self, Icon};
use super::theme::{self, Kind};
use super::widgets::{action, caption, card, field, footer, segmented, select, small};
use super::{fonts, screen};
use crate::app::Message;

const PREVIEW: f32 = 248.0;

/// Câmera no seletor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice(pub CameraInfo);

impl fmt::Display for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0.name)
    }
}

#[derive(Debug, Clone)]
pub enum CameraMessage {
    /// Desliga, ou abre a escolha.
    Toggle,
    Search,
    Found(Vec<CameraInfo>),
    Pick(Choice),
    Height(u32),
    Rate(u32),
    Start,
    Cancel,
}

/// Escolha em andamento. `None` enquanto procura.
#[derive(Debug, Clone, Default)]
pub struct CameraPage {
    pub cameras: Option<Vec<CameraInfo>>,
}

impl CameraPage {
    /// A última usada, se ainda estiver ligada ao computador, ou a primeira.
    pub fn chosen<'a>(&'a self, video: &Video) -> Option<&'a CameraInfo> {
        let all = self.cameras.as_ref()?;
        all.iter().find(|camera| Some(&camera.id) == video.camera.as_ref()).or(all.first())
    }
}

pub const fn quality(video: &Video) -> Quality {
    Quality { height: Some(video.camera_height), fps: video.camera_fps }
}

pub fn explain(t: &Texts, trouble: &CameraTrouble) -> String {
    let t = &t.camera;
    match trouble {
        CameraTrouble::Blocked if cfg!(windows) => t.blocked.to_owned(),
        CameraTrouble::Blocked => t.not_allowed.to_owned(),
        CameraTrouble::Busy => t.busy.to_owned(),
        CameraTrouble::Gone => t.gone.to_owned(),
        CameraTrouble::Failed(reason) => (t.failed)(reason),
    }
}

#[derive(Clone)]
pub struct CameraView<'a> {
    pub t: &'a Texts,
    pub page: &'a CameraPage,
    pub video: &'a Video,
    pub preview: Option<Arc<Screen>>,
    pub trouble: Option<CameraTrouble>,
}

impl<'a> CameraView<'a> {
    /// Por cima da chamada, que continua atrás.
    pub fn view(self) -> Element<'a, Message> {
        let t = &self.t.camera;
        let send = Message::Camera;
        let heading = row![
            icons::icon(Icon::Camera, 22.0, |c| c.text),
            text(t.title).size(18).font(fonts::BOLD)
        ];
        let is_ready = self.trouble.is_none()
            && self.preview.as_ref().is_some_and(|preview| preview.latest().is_some());
        let buttons = footer(
            action(self.t.actions.cancel, Kind::Secondary, theme::MEDIUM)
                .on_press(send(CameraMessage::Cancel)),
            action(t.start, Kind::Primary, theme::LARGE)
                .on_press_maybe(is_ready.then_some(send(CameraMessage::Start))),
        );
        let middle = row![
            container(self.clone().picture()).width(FillPortion(3)).height(PREVIEW),
            container(self.options()).width(FillPortion(2)),
        ];
        let content = column![heading.spacing(10).align_y(Center), middle.spacing(16), buttons];
        let dialog = opaque(card(content.spacing(16)).max_width(760));
        opaque(
            mouse_area(container(dialog).center(Fill).padding(16).style(theme::veil))
                .on_press(send(CameraMessage::Cancel)),
        )
    }

    fn picture(self) -> Element<'a, Message> {
        let t = &self.t.camera;
        let state = match (&self.page.cameras, &self.trouble, &self.preview) {
            (None, ..) => Some(t.searching.to_owned()),
            (Some(cameras), ..) if cameras.is_empty() => Some(t.none.to_owned()),
            (_, Some(trouble), _) => Some(explain(self.t, trouble)),
            (_, None, Some(preview)) if preview.latest().is_some() => None,
            _ => Some(t.opening.to_owned()),
        };
        let words = state.as_ref().map(|state| {
            container(text(state.clone()).size(14).color(Color::WHITE).center())
                .padding(24)
                .center(Fill)
        });
        let picture = self.preview.filter(|_| state.is_none());
        let picture = picture.map(|preview| screen::View::new(preview).mirrored().view());
        container(stack![].push(picture).push(words).width(Fill).height(Fill))
            .clip(true)
            .style(theme::plain(|_| Color::BLACK))
            .into()
    }

    fn options(self) -> Element<'a, Message> {
        let t = &self.t.camera;
        let send = Message::Camera;
        let search = || small(t.search, Kind::Secondary, 0.0).width(Fill);
        let cameras = self.page.cameras.clone().unwrap_or_default();
        let device: Element<'_, Message> = if cameras.is_empty() {
            search()
                .on_press_maybe(self.page.cameras.is_some().then_some(send(CameraMessage::Search)))
                .into()
        } else {
            let chosen = self.page.chosen(self.video).cloned().map(Choice);
            let all = cameras.into_iter().map(Choice).collect();
            select(all, chosen, move |choice| send(CameraMessage::Pick(choice)))
        };

        column![
            field(t.device, device),
            field(
                self.t.share.resolution,
                segmented(Video::CAMERA_HEIGHTS, &self.video.camera_height, move |height| {
                    send(CameraMessage::Height(height))
                }),
            ),
            field(
                self.t.share.rate,
                segmented(Video::CAMERA_RATES, &self.video.camera_fps, move |fps| {
                    send(CameraMessage::Rate(fps))
                }),
            ),
            space::vertical(),
        ]
        .push(if self.trouble.is_some() {
            Element::from(search().on_press(send(CameraMessage::Search)))
        } else {
            caption(t.private).into()
        })
        .spacing(12)
        .height(PREVIEW)
        .into()
    }
}
