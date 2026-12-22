//! Preferências. Tudo vale na hora, sem botão de salvar.

use bandolargo_audio::Cue;
use bandolargo_i18n::{Language, Texts};
use bandolargo_storage::{Sounds, ThemeChoice};
use iced::widget::{column, container, row, slider, space, text, toggler};
use iced::{Center, Element, Fill};

use super::fonts;
use super::icons::Icon;
use super::lobby::{self, Lobby};
use super::theme::{self, Kind};
use super::widgets::{alert, caption, card, field, header, scroll, segmented, select, title};
use crate::app::Message;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Voice,
    Sounds,
    Look,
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
            (Tab::Look, Icon::Gear, t.look),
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
            Tab::Look => self.look(),
        };
        let page = column![]
            .push(self.not_saved.then(|| alert(|c| c.warning, "", t.not_saved, None)))
            .push(page)
            .spacing(16)
            .max_width(620);
        column![header(top), row![side, scroll(container(page).padding(24))]].into()
    }

    fn voice(self) -> Element<'a, Message> {
        let devices = lobby::devices(self.devices, self.show_level);
        column![title(self.t.settings.voice), devices].spacing(16).into()
    }

    fn sounds(self) -> Element<'a, Message> {
        let t = &self.t.settings;
        let switch = row![
            column![
                text(t.play_sounds).size(14).font(fonts::SEMIBOLD),
                caption(t.play_sounds_hint)
            ]
            .spacing(2)
            .width(Fill),
            toggler(self.sounds.enabled)
                .on_toggle(Message::SoundsEnabled)
                .size(22)
                .style(theme::switch),
        ]
        .align_y(Center);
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
