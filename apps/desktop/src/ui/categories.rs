//! As categorias: grupos de canais na lista, cada um com quantas salas de texto e de voz se quiser.

use bandolargo_hub::{Category, Channel, Phase, Power, Sign, VoiceChannel};
use bandolargo_storage::SavedServer;
use iced::widget::{column, container, row, text};
use iced::{Center, Element, Fill, Padding};

use super::button::button;
use super::carry::{Carry, Row};
use super::extra::talks;
use super::hint::{Side, hint};
use super::home::Home;
use super::hubs::{HubView, chips, send, tool};
use super::icons::{self, Icon};
use super::menu::{Item, Target};
use super::order::Order;
use super::theme::{self, Kind};
use super::widgets::{action, card, input, shorten, small};
use super::{fonts, hubs};
use crate::app::{Editing, HubLive, HubMessage, Message};

/// Uma parte da lista: o que está fora das categorias, ou uma delas.
struct Section<'a> {
    category: Option<&'a Category>,
    texts: Vec<&'a Channel>,
    voices: Vec<&'a VoiceChannel>,
}

fn sections(live: &HubLive) -> Vec<Section<'_>> {
    let state = &live.state;
    let placed = |of: Sign| state.categories.iter().any(|it| it.rooms.contains(&of));
    let of = |category: Option<&Category>, room: Sign| match category {
        Some(category) => category.rooms.contains(&room),
        None => !placed(room),
    };
    let all = std::iter::once(None).chain(state.categories.iter().map(Some));
    all.map(|category| Section {
        category,
        texts: state.channels.iter().filter(|it| of(category, Sign::Text(it.id))).collect(),
        voices: state.voices.iter().filter(|it| of(category, Sign::Voice(it.id))).collect(),
    })
    .collect()
}

impl<'a> HubView<'a> {
    /// Todos os canais, com quem está nos de voz. `is_free`: soltos, para mudar a ordem.
    pub fn rooms(
        self,
        index: usize,
        saved: &'a SavedServer,
        live: &'a HubLive,
        is_free: bool,
    ) -> Element<'a, Message> {
        let t = &self.t.hub;
        let head = |words: &'a str, above: f32| {
            let head = text(words).size(12).font(fonts::BOLD);
            let padding = Padding::from([0, 10]).top(above);
            let head = head.style(theme::tinted(|c| c.secondary));
            Element::from(container(head).padding(padding))
        };
        let mut rows = Vec::new();
        for section in sections(live) {
            let Section { category, texts, voices } = section;
            let folded = category.is_some_and(|it| !is_free && saved.folded.contains(&it.id));
            match category {
                Some(category) => {
                    rows.push(Row::Other(self.category_head(index, category, folded)))
                }
                None if !texts.is_empty() => rows.push(Row::Other(head(t.channels, 0.0))),
                None => {}
            }
            let has_people =
                |it: &VoiceChannel| !it.people.is_empty() && !self.is_shut(index, it.id);
            // Fechada, só o que pede atenção: o que há por ler, onde estou e onde há gente.
            let texts: Vec<_> = texts
                .into_iter()
                .filter(|it| !folded || self.stands_out(saved, live, it))
                .collect();
            let voices: Vec<_> =
                voices.into_iter().filter(|it| !folded || has_people(it)).collect();
            let text_rows =
                texts.iter().map(|it| hubs::text_room(self, (index, saved, live), it, is_free));
            let has_voice_head = category.is_none() && !voices.is_empty();
            let voice_head = has_voice_head.then(|| Row::Other(self.voices_head(index, live)));
            if is_free {
                let ids: Vec<_> = texts.iter().map(|it| it.id).collect();
                rows.push(Row::Other(
                    Order::new(text_rows.collect(), move |from, before| {
                        let before = before.map(|before| ids[before]);
                        send(HubMessage::MoveChannel(ids[from], before))
                    })
                    .into(),
                ));
                rows.extend(voice_head);
                let ids: Vec<_> = voices.iter().map(|it| it.id).collect();
                let voice_rows =
                    voices.iter().map(|it| self.voice(index, it, Home::talking(live, it), true));
                rows.push(Row::Other(
                    Order::new(voice_rows.collect(), move |from, before| {
                        let before = before.map(|before| ids[before]);
                        send(HubMessage::MoveVoice(ids[from], before))
                    })
                    .into(),
                ));
            } else {
                rows.extend(text_rows.map(Row::Other));
                rows.extend(voice_head);
                rows.extend(voices.iter().map(|it| Row::Voice(self.seats(index, live, it))));
            }
        }
        // Uma lista só: dá para levar alguém de uma categoria a outra.
        let carry =
            Carry::new(rows, move |key, channel| send(HubMessage::Carry(index, key, channel)));
        carry.into()
    }

    /// O título dos canais de voz, que recolhe e abre todos de uma vez.
    fn voices_head(self, index: usize, live: &HubLive) -> Element<'a, Message> {
        let is_shut = live.state.voices.iter().all(|it| self.is_shut(index, it.id));
        let icon = if is_shut { Icon::Forward } else { Icon::ChevronDown };
        let icon = icons::icon(icon, 11.0, |c| c.secondary);
        let words = text(self.t.hub.voices).size(12).font(fonts::BOLD);
        let words = words.style(theme::tinted(|c| c.secondary)).width(Fill);
        let head = button(row![words, icon].spacing(6).align_y(Center))
            .kind(Kind::Quiet)
            .padding(Padding::from([4, 10]))
            .width(Fill)
            .on_press(send(HubMessage::Shut(index, None)));
        container(head).padding(Padding::ZERO.top(8)).into()
    }

    fn stands_out(self, saved: &SavedServer, live: &HubLive, channel: &Channel) -> bool {
        let is_quiet = saved.quiet.contains_key(&channel.id.to_string());
        let is_new = channel.last > super::home::seen(saved, channel.id) && !is_quiet;
        is_new || live.channel == Some(channel.id) || self.marks(saved, live, channel.id) > 0
    }

    fn category_head(
        self,
        index: usize,
        category: &'a Category,
        is_folded: bool,
    ) -> Element<'a, Message> {
        let icon = if is_folded { Icon::Forward } else { Icon::ChevronDown };
        let icon = icons::icon(icon, 11.0, |c| c.secondary);
        let name = text(shorten(&category.name, 24)).size(12).font(fonts::BOLD);
        let name = name.wrapping(text::Wrapping::None).style(theme::tinted(|c| c.secondary));
        let line = row![icon, name].spacing(6).align_y(Center);
        let head = button(line)
            .kind(Kind::Quiet)
            .padding(Padding::from([4, 8]))
            .width(Fill)
            .on_press(send(HubMessage::Fold(index, category.id)));
        container(head).padding(Padding::ZERO.top(8)).into()
    }

    /// Se dá para pôr este canal em uma categoria.
    fn can_place(self, live: &HubLive) -> bool {
        live.state.phase == Phase::Open
            && talks(&live.state.running)
            && live.state.can(self.me, Power::Channels)
    }

    /// No botão direito sobre um canal.
    pub fn place_option(self, index: usize, of: Sign) -> Option<Item<'a>> {
        let live = self.hubs.lives.get(index).filter(|live| self.can_place(live))?;
        let has_any = !live.state.categories.is_empty();
        has_any.then(|| Item::More(self.t.hub.category_move, Target::Category(index, of)))
    }

    /// Para que categoria levar este canal.
    pub fn category_list(self, index: usize, of: Sign) -> Option<(String, Vec<Item<'a>>)> {
        let live = self.hubs.lives.get(index).filter(|live| self.can_place(live))?;
        let all = &live.state.categories;
        let place = |to| send(HubMessage::Place(index, of, to));
        let others = all.iter().filter(|it| !it.rooms.contains(&of));
        let mut items: Vec<_> =
            others.map(|it| Item::Named(shorten(&it.name, 26), place(Some(it.id)))).collect();
        if all.iter().any(|it| it.rooms.contains(&of)) {
            items.push(Item::Action(self.t.hub.category_none, place(None)));
        }
        (!items.is_empty()).then(|| (self.t.hub.category_move.to_owned(), items))
    }

    /// Em Gerenciar: criar, dar nome, escolher os canais, mudar a ordem e apagar.
    pub fn manage_categories(self, live: &'a HubLive) -> Option<Element<'a, Message>> {
        if !self.can_place(live) {
            return None;
        }
        let t = &self.t.hub;
        let index = self.hubs.lives.iter().position(|it| std::ptr::eq(it, live))?;
        let name = &self.hubs.new_category;
        let ready = (!name.trim().is_empty()).then(|| send(HubMessage::AddCategory));
        let name = input(t.new_category, name, |name| send(HubMessage::NewCategory(name)));
        let add = action(self.t.friends.add, Kind::Secondary, theme::SMALL);
        let new = row![name.on_submit_maybe(ready.clone()), add.on_press_maybe(ready)].spacing(8);
        let all = &live.state.categories;
        let rows = all.iter().enumerate().map(|(at, category)| {
            let editing = Editing::Category(category.id);
            let is_open = self.hubs.editing == Some(editing);
            let kind = if is_open { Kind::Selected } else { Kind::Quiet };
            let edit = tool(Icon::Pencil, kind);
            let edit = edit.on_press(send(HubMessage::Edit((!is_open).then_some(editing))));
            let up = at.checked_sub(1).map(|above| {
                let up = HubMessage::MoveCategory(category.id, Some(all[above].id));
                hint(
                    tool(Icon::ChevronUp, Kind::Quiet).on_press(send(up)),
                    t.category_up,
                    Side::Above,
                )
            });
            // Nada se perde: os canais ficam, e por isso não pergunta antes.
            let drop = tool(Icon::Close, Kind::Quiet);
            let drop = drop.on_press(send(HubMessage::DropCategory(category.id)));
            let name = text(shorten(&category.name, 24)).size(14).font(fonts::SEMIBOLD);
            let line = row![name.width(Fill)]
                .push(up)
                .push(hint(edit, t.edit_category, Side::Above))
                .push(hint(drop, t.drop_category, Side::Above));
            let line = line.spacing(8).align_y(Center);
            let rooms = is_open.then(|| self.edit_category(index, live, category));
            column![line].push(rooms).spacing(10).into()
        });
        let head = text(t.categories).size(14).font(fonts::SEMIBOLD);
        Some(card(column![head].extend(rows).push(new).spacing(12)).width(Fill).into())
    }

    fn edit_category(
        self,
        index: usize,
        live: &'a HubLive,
        category: &'a Category,
    ) -> Element<'a, Message> {
        let t = &self.t.hub;
        let name = self.hubs.category_name.trim();
        let is_new = !name.is_empty() && name != category.name;
        let ready = is_new.then(|| send(HubMessage::RenameCategory(category.id)));
        let name = input(&category.name, &self.hubs.category_name, |name| {
            send(HubMessage::CategoryName(name))
        });
        let save = small(t.save, Kind::Primary, theme::SMALL).height(theme::CONTROL);
        let name = row![name.on_submit_maybe(ready.clone()), save.on_press_maybe(ready)].spacing(8);
        let choice = |of: Sign, label: String| {
            let is_in = category.rooms.contains(&of);
            (label, is_in, HubMessage::Place(index, of, (!is_in).then_some(category.id)))
        };
        let texts = live.state.channels.iter();
        let texts = texts.map(|it| choice(Sign::Text(it.id), format!("# {}", it.name)));
        let voices = live.state.voices.iter();
        let voices = voices.map(|it| choice(Sign::Voice(it.id), it.name.clone()));
        let kind = |icon, all| {
            let icon = icons::icon(icon, 14.0, |c| c.secondary);
            row![container(icon).padding(Padding::ZERO.top(9)), all].spacing(10)
        };
        let content = column![name, kind(Icon::Chat, chips(texts))]
            .push((!live.state.voices.is_empty()).then(|| kind(Icon::Sound, chips(voices))));
        container(content.spacing(12)).padding(12).width(Fill).style(theme::inset).into()
    }
}
