//! A porta de um canal: o PIN, e os que só algumas pessoas veem.

use iced::widget::{Id, column, container, row, text};
use iced::{Center, Element, Fill};
use nekoyobu_hub::{Named, Phase, Role, Sign, is_pin};
use nekoyobu_network::PublicKey;

use super::call::hinted;
use super::extra::{check, up_to};
use super::fonts;
use super::hubs::{HubView, send, tool};
use super::icons::{self, Icon};
use super::theme::{self, Kind};
use super::widgets::{action, caption, card, footer, input, shorten, small, title};
use crate::app::{DoorMessage, HubLive, HubMessage, Message};

pub const PIN: &str = "pin-do-canal";

const fn door(message: DoorMessage) -> Message {
    send(HubMessage::Door(message))
}

fn names(all: &[Named]) -> String {
    let some: Vec<_> = all.iter().take(4).map(|it| shorten(&it.name, 20)).collect();
    let more = all.len().saturating_sub(some.len());
    let more = (more > 0).then(|| format!(" +{more}"));
    some.join(", ") + more.as_deref().unwrap_or_default()
}

impl<'a> HubView<'a> {
    /// O nome de um canal, como aparece na lista.
    fn door_name(live: &HubLive, of: Sign) -> String {
        match of {
            Sign::Server => live.state.server.clone(),
            Sign::Text(id) => {
                let channel = live.state.channels.iter().find(|it| it.id == id);
                channel.map_or_else(String::new, |it| format!("# {}", shorten(&it.name, 30)))
            }
            Sign::Voice(id) => {
                let voice = live.state.voices.iter().find(|it| it.id == id);
                voice.map_or_else(String::new, |it| shorten(&it.name, 30))
            }
        }
    }

    fn pin_form(
        self,
        (index, live): (usize, &'a HubLive),
        of: Sign,
        cancel: Option<Element<'a, Message>>,
    ) -> Element<'a, Message> {
        let (t, typed) = (&self.t.hub, &self.hubs.pin);
        let ready = (is_pin(typed) && live.state.phase == Phase::Open)
            .then(|| door(DoorMessage::Unlock(index, of)));
        let field = input(self.t.profiles.pin, typed, |pin| door(DoorMessage::Pin(pin)))
            .id(Id::new(PIN))
            .secure(true)
            .on_submit_maybe(ready.clone());
        let enter = action(t.enter, Kind::Primary, theme::MEDIUM).on_press_maybe(ready);
        let ask = text((t.pin_ask)(&Self::door_name(live, of))).size(18).font(fonts::BOLD);
        let buttons: Element<'a, Message> = match cancel {
            Some(cancel) => footer(cancel, enter),
            None => container(enter).align_right(Fill).into(),
        };
        column![ask, field, buttons].spacing(18).into()
    }

    /// No lugar da conversa de um canal trancado.
    pub fn pin_page(self, live: &'a HubLive, id: i64) -> Option<Element<'a, Message>> {
        let index = self.hubs.lives.iter().position(|it| std::ptr::eq(it, live))?;
        let form = card(self.pin_form((index, live), Sign::Text(id), None)).max_width(400);
        Some(container(form).padding(24).center(Fill).into())
    }

    /// Ao entrar em um canal de voz trancado.
    pub fn pin_dialog(self, index: usize, of: Sign) -> Element<'a, Message> {
        let Some(live) = self.hubs.lives.get(index) else { return iced::widget::space().into() };
        self.pin_form((index, live), of, Some(self.cancel().into()))
    }

    /// Junto de quem vê um canal: o PIN, e deixá-lo só para algumas pessoas.
    pub fn doors(
        self,
        live: &'a HubLive,
        of: Sign,
        (circle, locked): (Option<&'a Vec<PublicKey>>, Option<bool>),
    ) -> Option<Element<'a, Message>> {
        if !live.state.keeps {
            return None;
        }
        let (t, p) = (&self.t.hub, &self.t.profiles);
        let is_staff = live.state.role >= Role::Admin;
        let undo = || door(DoorMessage::Open(of));
        let choose = || door(DoorMessage::Choose(of));
        let wish = live.state.circles.proposals.iter().find(|it| it.of == of);
        let some: Option<Element<'a, Message>> = if let Some(wish) = wish {
            let words = caption((t.some_wait)(&names(&wish.waiting)));
            let words = words.style(theme::tinted(|c| c.warning)).width(Fill);
            let stop = small(self.t.actions.cancel, Kind::Secondary, theme::MEDIUM);
            Some(row![words, stop.on_press(undo())].spacing(8).align_y(Center).into())
        } else if let Some(circle) = circle {
            let words = caption((t.some_see)(&self.names_of(live, circle))).width(Fill);
            let change = small(t.some_change, Kind::Secondary, theme::MEDIUM).on_press(choose());
            let open = small(t.some_open, Kind::Secondary, theme::MEDIUM).on_press(undo());
            let line = row![words].push(is_staff.then_some(open)).push(is_staff.then_some(change));
            Some(line.spacing(8).align_y(Center).into())
        } else {
            is_staff.then(|| {
                small(t.some_only, Kind::Secondary, theme::LARGE).on_press(choose()).into()
            })
        };
        let has_pin = locked.is_some();
        let label = if has_pin { p.pin_change } else { p.pin_put };
        let ready = is_pin(&self.hubs.pin).then(|| door(DoorMessage::Lock(of)));
        let field = input(p.pin_new, &self.hubs.pin, |pin| door(DoorMessage::Pin(pin)));
        let field = field.secure(true).on_submit_maybe(ready.clone());
        let put = action(label, Kind::Secondary, theme::LARGE).on_press_maybe(ready);
        let drop = has_pin.then(|| {
            let drop = action(p.pin_drop, Kind::Quiet, theme::MEDIUM);
            drop.on_press(door(DoorMessage::Unlocked(of)))
        });
        let pin = row![field].push(drop).push(put).spacing(8).align_y(Center);
        Some(column![].push(some).push(pin).spacing(8).into())
    }

    /// As opções de quem vê o canal, com as da porta embaixo. Se ele é só de alguns, os cargos não
    /// dizem nada.
    pub fn with_doors(
        self,
        live: &'a HubLive,
        of: Sign,
        door: (Option<&'a Vec<PublicKey>>, Option<bool>),
        choices: Option<Element<'a, Message>>,
    ) -> Option<Element<'a, Message>> {
        let choices = choices?;
        let choices = door.0.is_none().then_some(choices);
        Some(column![].push(choices).push(self.doors(live, of, door)).spacing(10).into())
    }

    fn names_of(self, live: &HubLive, keys: &[PublicKey]) -> String {
        let members = live.state.members.iter().filter(|it| keys.contains(&it.key));
        let all: Vec<_> = members.map(|it| Named { key: it.key, name: it.name.clone() }).collect();
        names(&all)
    }

    /// Quem vai ver o canal.
    pub fn circle_dialog(self, of: Sign) -> Element<'a, Message> {
        let t = &self.t.hub;
        let Some(live) = self.shown() else { return iced::widget::space().into() };
        let some = &self.hubs.some;
        let mut all: Vec<_> = live.state.members.iter().collect();
        all.sort_by_cached_key(|member| crate::emoji::flat(&member.name));
        let rows = all.into_iter().map(|member| {
            let key = member.key;
            check(&member.name, some.contains(&key), move |on| door(DoorMessage::Pick(key, on)))
        });
        let is_long = live.state.members.len() > 5;
        let list = up_to(170.0, column(rows).spacing(12).padding(12), is_long);
        let list = container(list).width(Fill).style(theme::inset);
        let is_alone = live.state.members.iter().filter(|it| it.role >= Role::Admin).count() < 2;
        let label = if is_alone { t.save } else { t.some_ask };
        let ready = (!some.is_empty()).then(|| door(DoorMessage::Ask(of)));
        let go = action(label, Kind::Primary, theme::LARGE).on_press_maybe(ready);
        let head = title(t.some_only);
        let place = text(Self::door_name(live, of)).size(14).font(fonts::SEMIBOLD);
        let note = caption(t.some_note).style(theme::tinted(|c| c.warning));
        column![head, place, list, note, footer(self.cancel(), go)].spacing(16).into()
    }

    /// Os pedidos que esperam a minha resposta.
    pub fn wishes(self, live: &'a HubLive) -> Option<Element<'a, Message>> {
        let t = &self.t.hub;
        let is_mine = |it: &Named| Some(it.key) == self.me;
        let all = &live.state.circles.proposals;
        let mut rows = all.iter().filter(|it| it.waiting.iter().any(is_mine)).peekable();
        rows.peek()?;
        let rows = rows.map(|wish| {
            let words =
                (t.some_wants)(&shorten(&wish.by.name, 24), &names(&wish.people), &wish.place);
            let loses = !wish.people.iter().any(is_mine);
            let loses = loses.then(|| caption(t.some_lose).style(theme::tinted(|c| c.warning)));
            let answer = |yes| door(DoorMessage::Answer(wish.id, yes));
            let no = small(self.t.friends.refuse, Kind::Secondary, 0.0).width(Fill);
            let yes = small(t.some_agree, Kind::Primary, 0.0).width(Fill);
            let buttons = row![no.on_press(answer(false)), yes.on_press(answer(true))].spacing(8);
            let words = text(words).size(13).wrapping(text::Wrapping::WordOrGlyph);
            let content = column![words].push(loses).push(buttons).spacing(8);
            container(content).padding(10).width(Fill).style(theme::panel).into()
        });
        let head = text(t.some_head).size(12).font(fonts::BOLD);
        Some(column![head].extend(rows).spacing(8).into())
    }

    /// Os canais que só outros veem. Dá para apagar, e não para ler.
    pub fn apart(self, live: &'a HubLive) -> Option<Element<'a, Message>> {
        let t = &self.t.hub;
        if live.state.circles.apart.is_empty() {
            return None;
        }
        let rows = live.state.circles.apart.iter().map(|it| {
            let (asks, never, sure, dropping) = match it.of {
                Sign::Voice(id) => (
                    HubMessage::AskDropVoice(Some(id)),
                    HubMessage::AskDropVoice(None),
                    HubMessage::DropVoice(id),
                    self.hubs.dropping_voice == Some(id),
                ),
                Sign::Text(id) => (
                    HubMessage::AskDrop(Some(id)),
                    HubMessage::AskDrop(None),
                    HubMessage::Drop(id),
                    self.hubs.dropping == Some(id),
                ),
                Sign::Server => return iced::widget::space().into(),
            };
            let name = text(shorten(&it.place, 26)).size(14).font(fonts::SEMIBOLD);
            let words = column![name, caption((t.some_see)(&names(&it.people)))].spacing(1);
            let line = row![icons::icon(Icon::Lock, 14.0, |c| c.secondary), words.width(Fill)];
            let line = line.spacing(8).align_y(Center);
            if dropping {
                let no = small(self.t.actions.cancel, Kind::Secondary, theme::SMALL);
                let yes = small(t.drop_sure, Kind::Danger, theme::MEDIUM);
                return line.push(no.on_press(send(never))).push(yes.on_press(send(sure))).into();
            }
            let drop = tool(Icon::Close, Kind::Quiet).on_press(send(asks));
            line.push(hinted(drop, t.drop_channel)).into()
        });
        let head = text(t.some_apart).size(14).font(fonts::SEMIBOLD);
        Some(card(column![head].extend(rows).spacing(12)).width(Fill).into())
    }
}
