//! Preferências. Tudo vale na hora, sem botão de salvar.

use bandolargo_audio::Cue;
use bandolargo_i18n::{Language, Texts};
use bandolargo_storage::{Network, Sounds, ThemeChoice, Video};
use iced::widget::{column, container, row, slider, space, text};
use iced::{Center, Element, Fill, FillPortion};

use super::frame::bar;
use super::icons::Icon;
use super::lobby::{self, Lobby};
use super::motion::enter;
use super::share::{self, ShareMessage};
use super::theme::{self, Kind};
use super::widgets::{
    action, alert, caption, card, field, input, option, scroll, segmented, select, title,
};
use crate::app::Message;
use crate::update::{Status, version};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Voice,
    Sounds,
    Stream,
    Look,
    Connection,
    About,
}

#[derive(Debug, Clone, Copy)]
pub struct Preferences<'a> {
    pub t: &'a Texts,
    pub tab: Tab,
    pub language: Language,
    pub theme: ThemeChoice,
    pub sounds: &'a Sounds,
    pub not_saved: bool,
    pub devices: Lobby<'a>,
    pub network: &'a Network,
    pub video: &'a Video,
    /// Nomes das placas de vídeo.
    pub cards: &'a [String],
    pub auto_update: bool,
    pub update: &'a Status,
    /// Com uma sala aberta não se troca o programa.
    pub in_call: bool,
    /// Resultado do último teste.
    pub test: Option<&'a str>,
    pub meeting_test: Option<&'a str>,
    /// O medidor só existe com o microfone aberto.
    pub show_level: bool,
}

impl<'a> Preferences<'a> {
    pub fn view(self) -> Element<'a, Message> {
        let t = &self.t.settings;
        let top = row![lobby::back(t.back).on_press(Message::CloseSettings), title(t.title)]
            .spacing(12)
            .align_y(Center);
        let tabs = [
            (Tab::Voice, Icon::Mic, t.voice),
            (Tab::Sounds, Icon::Sound, t.sounds),
            (Tab::Stream, Icon::Screen, self.t.share.settings),
            (Tab::Look, Icon::Gear, t.look),
            (Tab::Connection, Icon::Pulse, t.connection),
            (Tab::About, Icon::Heart, self.t.update.tab),
        ];
        let tabs = tabs.into_iter().map(|(tab, icon, label)| {
            super::widgets::tab(icon, label, tab == self.tab).on_press(Message::Tab(tab)).into()
        });
        let side = container(column(tabs).spacing(4))
            .padding(12)
            .height(Fill)
            .style(theme::plain(|c| c.subtle));
        let page = match self.tab {
            Tab::Voice => self.voice(),
            Tab::Sounds => self.sounds(),
            Tab::Stream => self.stream(),
            Tab::Look => self.look(),
            Tab::Connection => self.connection(),
            Tab::About => self.about(),
        };
        let page = column![]
            .push(self.not_saved.then(|| alert(|c| c.warning, "", t.not_saved, None)))
            .push(page)
            .spacing(16)
            .max_width(620);
        column![
            bar(top),
            row![side, enter(10 + self.tab as u64, scroll(container(page).padding(24)))]
        ]
        .into()
    }

    fn voice(self) -> Element<'a, Message> {
        let devices = lobby::devices(self.devices, self.show_level, true);
        column![title(self.t.settings.voice), devices].spacing(16).into()
    }

    fn sounds(self) -> Element<'a, Message> {
        let t = &self.t.settings;
        let switch =
            option(t.play_sounds, t.play_sounds_hint, self.sounds.enabled, Message::SoundsEnabled);
        let volume = column![
            row![
                caption(t.volume),
                space::horizontal(),
                caption(format!("{}%", self.sounds.volume))
            ],
            slider(0..=100, self.sounds.volume, Message::SoundsVolume)
                .on_release(Message::Persist)
                .style(theme::slide),
        ]
        .spacing(8);
        let c = &self.t.cues;
        let cues = [
            (Cue::MicOff, c.mic_off),
            (Cue::MicOn, c.mic_on),
            (Cue::DeafenOn, c.deafen_on),
            (Cue::DeafenOff, c.deafen_off),
            (Cue::CallJoinSelf, c.join_self),
            (Cue::CallLeaveSelf, c.leave_self),
            (Cue::CallJoinPeer, c.join_peer),
            (Cue::CallLeavePeer, c.leave_peer),
            (Cue::CallEnded, c.ended),
            (Cue::ScreenStartPeer, c.share_peer),
            (Cue::ScreenStopPeer, c.unshare_peer),
            (Cue::ScreenStopSelf, c.unshare_self),
            (Cue::ScreenAudioOffSelf, c.sound_off),
            (Cue::ScreenAudioOnSelf, c.sound_on),
            (Cue::CameraOnSelf, c.camera_on_self),
            (Cue::CameraOffSelf, c.camera_off_self),
            (Cue::CameraOnPeer, c.camera_on),
            (Cue::CameraOffPeer, c.camera_off),
            (Cue::FileOffer, c.file_offer),
            (Cue::FileComplete, c.file_done),
            (Cue::MessageGroup, c.message_all),
            (Cue::MessagePrivate, c.message_private),
        ];
        let cues = cues.into_iter().map(|(cue, name)| {
            let listen = super::widgets::small(t.listen, Kind::Secondary, theme::SMALL)
                .on_press(Message::TryCue(cue));
            row![text(name).size(14).width(Fill), listen].align_y(Center).into()
        });
        column![title(t.sounds), card(column![switch, volume].spacing(16)), column(cues).spacing(8)]
            .spacing(16)
            .into()
    }

    fn stream(self) -> Element<'a, Message> {
        let t = &self.t.share;
        let send = |limit| Message::Share(ShareMessage::Upload(limit));
        let upload = column![
            row![
                caption(t.upload),
                space::horizontal(),
                caption(format!("{} Mbps", self.video.upload))
            ],
            slider(Video::UPLOAD, self.video.upload, send)
                .step(5_u32)
                .on_release(Message::Persist)
                .style(theme::slide),
            caption(t.upload_hint),
        ]
        .spacing(8);
        let format = column![share::format(self.t, self.video), caption(t.format_hint)];
        column![
            column![title(t.settings), caption(t.settings_hint)].spacing(2),
            share::quality(self.t, self.video),
            format.spacing(6),
            share::encoder(self.t, self.video, self.cards),
            card(upload),
        ]
        .spacing(16)
        .into()
    }

    fn connection(self) -> Element<'a, Message> {
        let t = &self.t.settings;
        let net = self.network;
        let internet = option(t.internet, t.internet_hint, net.internet, Message::Internet);
        let meeting = row![
            input("bando.exemplo.workers.dev", &net.meeting, Message::Meeting),
            action(t.meeting_test, Kind::Secondary, theme::MEDIUM)
                .on_press_maybe((!net.meeting.trim().is_empty()).then_some(Message::TestMeeting)),
        ]
        .spacing(8);
        let stun = row![
            input("stun.exemplo.org:3478", &net.stun, Message::Stun),
            action(t.test, Kind::Secondary, theme::MEDIUM)
                .on_press_maybe((!net.stun.trim().is_empty()).then_some(Message::TestStun)),
        ]
        .spacing(8);
        let turn = row![
            field(t.turn, input("turn.exemplo.org:3478", &net.turn_server, Message::TurnServer))
                .width(FillPortion(2)),
            field(t.turn_user, input("", &net.turn_user, Message::TurnUser)).width(Fill),
            field(
                t.turn_password,
                input("", &net.turn_password, Message::TurnPassword).secure(true)
            )
            .width(Fill),
        ]
        .spacing(8);
        column![
            title(t.connection),
            field(t.meeting, meeting).push(self.meeting_test.map(|result| text(result).size(14))),
            card(internet),
            field(t.stun, stun)
                .push(caption(t.stun_hint))
                .push(self.test.map(|result| text(result).size(14))),
            column![turn, caption(t.turn_hint)].spacing(6),
        ]
        .spacing(16)
        .into()
    }

    fn about(self) -> Element<'a, Message> {
        let t = &self.t.update;
        let status = match self.update {
            Status::Unknown => None,
            Status::Unavailable => Some(t.unavailable.to_owned()),
            Status::Checking => Some(t.checking.to_owned()),
            Status::Latest => Some(t.latest.to_owned()),
            Status::Failed => Some(t.failed.to_owned()),
            Status::Ready(version) => Some((t.ready)(version)),
            Status::NotInstalled => Some(t.not_installed.to_owned()),
        };
        // O mesmo botão, no mesmo lugar e do mesmo tamanho.
        let button = match self.update {
            Status::Ready(_) => action(t.install, Kind::Primary, theme::LARGE)
                .on_press_maybe((!self.in_call).then_some(Message::InstallUpdate)),
            status => action(t.check, Kind::Secondary, theme::LARGE)
                .on_press_maybe((*status != Status::Checking).then_some(Message::LookForUpdate)),
        };
        let version = row![
            text((t.version)(version())).size(14).font(super::fonts::BOLD).width(Fill),
            button
        ]
        .align_y(Center);
        let updates = column![version]
            .push(status.map(|status| text(status).size(14)))
            .push(option(t.auto, t.auto_hint, self.auto_update, Message::AutoUpdate))
            .spacing(16);
        column![title(t.tab), card(updates), caption(t.privacy), caption(t.license)]
            .spacing(16)
            .into()
    }

    fn look(self) -> Element<'a, Message> {
        let t = &self.t.settings;
        let languages = select(Language::ALL.to_vec(), Some(self.language), Message::Language);
        let themes = segmented(
            [
                (ThemeChoice::Dark, t.dark),
                (ThemeChoice::Light, t.light),
                (ThemeChoice::System, t.system),
            ],
            &self.theme,
            Message::Theme,
        );
        column![title(t.look), field(t.language, languages), field(t.theme, themes)]
            .spacing(16)
            .into()
    }
}
