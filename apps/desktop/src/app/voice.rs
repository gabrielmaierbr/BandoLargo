//! Canais de voz de um servidor: a chamada de sempre, com a porta aberta aos membros.

use std::time::{Duration, Instant};

use bandolargo_hub::{Address, Ask, Doing, Phase, State, VoiceChannel};
use bandolargo_network::{
    About, Invite, Keeping, Key as RoomKey, Network, PublicKey, RelayPass, Ticket,
};

use super::{App, CallPlace, Goal, HubPage, Stage};

/// O canal em que estou.
#[derive(Debug)]
pub struct Seat {
    server: PublicKey,
    channel: i64,
    ticket: Ticket,
    /// Quem pode estar nele e a senha de agora, como contei à chamada.
    only: Vec<PublicKey>,
    secret: String,
    relay: Option<RelayPass>,
    /// O que o servidor já sabe de mim, e quando contei.
    doing: Doing,
    told: Instant,
}

/// Ligar e desligar o microfone várias vezes seguidas não vira uma mensagem a cada vez.
const TELL_EVERY: Duration = Duration::from_millis(700);

/// Também em IPv6, com a porta sempre à mostra.
fn relay_address(Address { host, port }: &Address) -> String {
    if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") }
}

/// Um servidor de antes dos cargos não diz: qualquer membro.
fn allowed(state: &State, voice: &VoiceChannel) -> Vec<PublicKey> {
    if voice.allowed.is_empty() {
        return state.members.iter().map(|member| member.key).collect();
    }
    voice.allowed.clone()
}

impl App {
    /// O servidor da lista e o canal de voz em que estou.
    pub(super) fn voice_place(&self) -> Option<(usize, i64)> {
        let seat = self.voice.as_ref()?;
        let index = self.hubs.lives.iter().position(|it| it.state.key == Some(seat.server))?;
        Some((index, seat.channel))
    }

    /// Entra com um clique, e sai de onde estava.
    pub(super) fn enter_voice(&mut self, index: usize, channel: i64) {
        if self.voice_place() == Some((index, channel)) {
            return self.place_call(CallPlace::Large);
        }
        if bandolargo_network::clean_name(&self.settings.interface.nickname).is_empty() {
            return;
        }
        let Some(live) = self.hubs.lives.get(index) else { return };
        let state = &live.state;
        let voice = state.voices.iter().find(|voice| voice.id == channel);
        let address = self.place_of(index);
        let (Some(voice), Some(server), Some(address), Ok(ticket)) =
            (voice.cloned(), state.key, address, Ticket::random())
        else {
            return;
        };
        let only = allowed(state, &voice);
        let relay = state.relay.then(|| RelayPass { server: relay_address(&address), ticket });
        let VoiceChannel { name, secret, pass, .. } = voice;
        if matches!(self.stage, Stage::Call(_)) {
            self.close_call(false);
        }
        // Antes de ligar: o servidor precisa conhecer o bilhete.
        self.hubs.lives[index].ask(Ask::Voice {
            channel: Some(channel),
            ticket: ticket.to_string(),
            doing: Doing::default(),
        });
        self.voice = Some(Seat {
            server,
            channel,
            ticket,
            only,
            secret: secret.clone(),
            relay,
            doing: Doing::default(),
            told: Instant::now(),
        });
        let invite =
            Invite { addresses: Vec::new(), secret, server: self.servers.first().cloned() };
        let about = About { owner: None, keeping: Keeping::Nobody, ..name.as_str().into() };
        self.prepare(Goal::Reopen(RoomKey { invite, pass }, about));
        self.enter();
        if matches!(self.stage, Stage::Call(_)) {
            self.hubs.page = None;
        } else {
            self.stage = Stage::Home;
            self.leave_voice();
        }
    }

    /// Alguém do servidor me levou a outro canal. Só vale para quem já está em um dele.
    pub(super) fn carried(&mut self, index: usize, channel: i64, by: &str, keep: bool) {
        let has_images = self.move_to(index, channel, keep);
        let is_there = self.voice_place() == Some((index, channel));
        let (Some(has_images), true) = (has_images, is_there) else { return };
        let voices = &self.hubs.lives[index].state.voices;
        if let Some(voice) = voices.iter().find(|voice| voice.id == channel) {
            let t = &self.t().hub;
            let words = if has_images { t.carried_live } else { t.carried };
            self.news = Some((words(by, &voice.name), Instant::now()));
        }
    }

    /// Passa para outro canal do servidor em que já estou. Quem estava mudo continua mudo, e com
    /// `keep` a tela e a câmera continuam no ar. Devolve se havia o que continuar, ou `None` se nada
    /// mudou.
    pub(super) fn move_to(&mut self, index: usize, channel: i64, keep: bool) -> Option<bool> {
        self.voice_place().filter(|(at, now)| *at == index && *now != channel)?;
        let Stage::Call(call) = &mut self.stage else { return None };
        let images = if keep { call.take_images() } else { (None, None) };
        let has_images = images.0.is_some() || images.1.is_some();
        let (before, place, page) = (call.mute(), self.call_place, self.hubs.page);
        self.enter_voice(index, channel);
        let Stage::Call(call) = &mut self.stage else { return None };
        if before.chose_silence() != call.mute().chose_silence() {
            call.toggle_mic();
        }
        if before.is_deafened() != call.mute().is_deafened() {
            call.toggle_deafen();
        }
        call.reduce(before.cut());
        call.put_images(images);
        (self.call_place, self.hubs.page) = (place, page);
        Some(has_images)
    }

    /// Como a chamada se liga. Em um canal, só com os membros, e com o repasse de reserva.
    pub(super) fn call_network(&self) -> Network {
        let network = self.network();
        match &self.voice {
            Some(seat) => {
                Network { only: Some(seat.only.clone()), relay: seat.relay.clone(), ..network }
            }
            None => network,
        }
    }

    /// Conta que saí, e volta à página do servidor.
    pub(super) fn leave_voice(&mut self) {
        let place = self.voice_place();
        let Some(seat) = self.voice.take() else { return };
        let Some((index, _)) = place else { return };
        self.hubs.lives[index].ask(Ask::Voice {
            channel: None,
            ticket: seat.ticket.to_string(),
            doing: Doing::default(),
        });
        self.hubs.page.get_or_insert(HubPage::Talk(index));
    }

    /// Mantém a chamada em dia com o servidor: quem é membro, a senha, e se o canal ainda existe.
    pub(super) fn follow_voice(&mut self) {
        let place = self.voice_place();
        let Some(seat) = &mut self.voice else { return };
        let Stage::Call(call) = &self.stage else { return self.leave_voice() };
        // Sem o servidor na lista, não há mais canal.
        let Some((index, channel)) = place else {
            self.voice = None;
            return self.close_call(false);
        };
        let doing = Doing {
            screen: call.sharing().is_some(),
            camera: call.camera().is_some_and(|camera| camera.on_air),
            muted: call.mute().is_mic_muted(),
            deaf: call.mute().is_deafened(),
        };
        if seat.doing != doing && seat.told.elapsed() > TELL_EVERY {
            (seat.doing, seat.told) = (doing, Instant::now());
            let ticket = seat.ticket.to_string();
            self.hubs.lives[index].ask(Ask::Voice { channel: Some(channel), ticket, doing });
        }
        let state = &self.hubs.lives[index].state;
        if state.phase.is_over() {
            return self.close_call(false);
        }
        // Fora do ar, a conversa continua: ela não passa pelo servidor.
        if state.phase != Phase::Open || state.voices.is_empty() {
            return;
        }
        let Some(voice) = state.voices.iter().find(|voice| voice.id == channel) else {
            self.news = Some((self.t().hub.gone.to_owned(), Instant::now()));
            return self.close_call(false);
        };
        let mine = self.identity.as_ref().map(|it| it.key());
        let me = state.members.iter().find(|member| Some(member.key) == mine);
        let is_hushed = me.is_some_and(|me| me.is_hushed(channel));
        let only = allowed(state, voice);
        let shown = call.snapshot.invite.as_ref().filter(|_| call.snapshot.is_host);
        let is_old = shown.is_some_and(|invite| invite.secret != voice.secret);
        if is_old || seat.only != only || seat.secret != voice.secret {
            (seat.only, seat.secret) = (only.clone(), voice.secret.clone());
            call.room().set_only(only, voice.secret.clone());
        }
        if let Stage::Call(call) = &mut self.stage
            && call.set_hushed(is_hushed)
        {
            let t = &self.t().room;
            let words = if is_hushed { t.hushed_hint } else { t.unhushed };
            self.news = Some((words.to_owned(), Instant::now()));
        }
    }

    /// Quem a administração calou no canal de voz em que estou. Os programas de todos os ignoram:
    /// não basta o de quem foi calado obedecer.
    pub(super) fn hushed(&self) -> Vec<PublicKey> {
        let Some((index, channel)) = self.voice_place() else { return Vec::new() };
        let members = self.hubs.lives[index].state.members.iter();
        members.filter(|member| member.is_hushed(channel)).map(|member| member.key).collect()
    }

    /// Ao lado da chamada, a conversa é a do canal de voz em que estou.
    pub(super) fn open_voice_chat(&mut self) {
        let talk = self.home().voice_talk().map(|(index, talk, _)| (index, talk.id));
        if let Some((index, id)) = talk {
            let live = &mut self.hubs.lives[index];
            (live.channel, live.state.found) = (Some(id), None);
            self.follow_hubs();
        }
    }
}
