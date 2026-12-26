//! Canais de voz de um servidor: a chamada de sempre, com a porta aberta aos membros.

use std::net::IpAddr;
use std::time::{Duration, Instant};

use iced::Task;
use nekoyobu_hub::{Address, Ask, Doing, Phase, Role, State, VoiceChannel};
use nekoyobu_network::{
    About, Invite, Keeping, Key as RoomKey, Lent, Network, PublicKey, RelayPass, Ticket,
};
use nekoyobu_session::MuteState;

use super::alerts::{Lead, Topic};
use super::hubs::Place;
use super::{App, CallPlace, Goal, Going, HubDialog, HubPage, Message, Stage, in_background};
use crate::call::Images;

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
    /// Só pelo servidor, sem ninguém ver o IP de ninguém.
    hidden: bool,
    /// O que o servidor já sabe de mim, e quando contei.
    doing: Doing,
    told: Instant,
}

/// O que não se perde ao sair de uma chamada e voltar.
pub struct Kept {
    images: Images,
    mute: MuteState,
    place: CallPlace,
    page: Option<HubPage>,
}

/// Fora do canal por um instante, porque o jeito de se ligar mudou.
pub struct Returning {
    at: Instant,
    server: PublicKey,
    channel: i64,
    kept: Kept,
}

const BACK: Duration = Duration::from_millis(1500);

/// Ligar e desligar o microfone várias vezes seguidas não vira uma mensagem a cada vez.
const TELL_EVERY: Duration = Duration::from_millis(700);

/// Também em IPv6, com a porta sempre à mostra.
fn relay_address(Address { host, port }: &Address) -> String {
    if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") }
}

/// Se neste servidor ninguém vê o IP de ninguém.
fn is_hidden(state: &State) -> bool {
    state.rules.is_some_and(|rules| rules.relay && rules.hidden)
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

    /// Entrar neste canal me tiraria de uma chamada.
    pub(super) fn leaves_call_for(&self, index: usize, channel: i64) -> bool {
        let is_known = index < self.hubs.lives.len();
        let is_there = self.voice_place() == Some((index, channel));
        is_known && !is_there && matches!(self.stage, Stage::Call(_))
    }

    /// Uma chamada de cada vez: pergunta antes de trocar a de agora por outra.
    pub(super) fn ask_switch(&mut self, name: Option<String>, to: Place) {
        let name = name.filter(|name| !name.is_empty());
        self.hubs.going = Some(Going { name, to });
        self.hubs.dialog = Some(HubDialog::Switch);
    }

    /// Entra com um clique, e sai de onde estava.
    pub(super) fn enter_voice(&mut self, index: usize, channel: i64) {
        if self.voice_place() == Some((index, channel)) {
            return self.place_call(CallPlace::Large);
        }
        if nekoyobu_network::clean_name(&self.settings.interface.nickname).is_empty() {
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
        let hidden = is_hidden(state);
        let has_relay = state.rules.map_or(state.relay, |rules| rules.relay);
        let relay = has_relay.then(|| RelayPass {
            server: relay_address(&address),
            ticket,
            lent: None,
            // Um servidor que conta as próprias regras também aceita as telas inteiras.
            is_ample: state.rules.is_some(),
        });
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
            hidden,
            doing: Doing::default(),
            told: Instant::now(),
        });
        let server = self.servers.first().cloned();
        let invite = Invite { addresses: Vec::new(), secret, server, lent: None };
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
            self.news = Topic::Server.lead(words(by, &voice.name), Lead::Call);
        }
    }

    /// Passa para outro canal do servidor em que já estou. Quem estava mudo continua mudo, e com
    /// `keep` a tela e a câmera continuam no ar. Devolve se havia o que continuar, ou `None` se nada
    /// mudou.
    pub(super) fn move_to(&mut self, index: usize, channel: i64, keep: bool) -> Option<bool> {
        self.voice_place().filter(|(at, now)| *at == index && *now != channel)?;
        let kept = self.keep_call(keep)?;
        self.enter_voice(index, channel);
        self.restore_call(kept)
    }

    /// O que continua igual ao voltar para uma chamada.
    fn keep_call(&mut self, keep: bool) -> Option<Kept> {
        let Stage::Call(call) = &mut self.stage else { return None };
        let images = if keep { call.take_images() } else { (None, None) };
        Some(Kept { images, mute: call.mute(), place: self.call_place, page: self.hubs.page })
    }

    /// Devolve se havia imagem no ar.
    fn restore_call(&mut self, kept: Kept) -> Option<bool> {
        let Kept { images, mute: before, place, page } = kept;
        let has_images = images.0.is_some() || images.1.is_some();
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
                let (only, relay) = (Some(seat.only.clone()), seat.relay.clone());
                Network { only, relay, hidden: seat.hidden, ..network }
            }
            None => network,
        }
    }

    /// O endereço de um servidor meu que pode levar uma sala, como quem está de fora o alcança. O que
    /// fica na casa de alguém não serve: só os membros chegam a ele.
    pub(super) fn lender(&self) -> Option<(usize, String)> {
        let lives = self.hubs.lives.iter().enumerate();
        let mut mine = lives.filter(|(_, live)| {
            let state = &live.state;
            let is_mine = state.role == Role::Owner && state.phase == Phase::Open;
            is_mine && state.rules.is_some_and(|rules| rules.relay)
        });
        mine.find_map(|(index, _)| {
            let address = self.place_of(index)?;
            let is_tunnel = address.host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback());
            (!is_tunnel).then(|| (index, relay_address(&address)))
        })
    }

    /// Conta ao meu servidor que esta sala passa por ele.
    pub(super) fn lend(&self, lent: &Lent) {
        if let Some((index, server)) = self.lender()
            && server == lent.server
        {
            let pass = lent.pass.iter().map(|byte| format!("{byte:02x}")).collect();
            self.hubs.lives[index].ask(Ask::Lend(pass));
        }
    }

    /// Vê se o repasse do meu servidor responde. Com a porta fechada, ninguém entraria nas minhas
    /// salas: elas continuam se ligando direto.
    pub(super) fn follow_lender(&mut self) -> Task<Message> {
        let Some((_, server)) = self.lender() else {
            self.lends = None;
            return Task::none();
        };
        if self.lends.as_ref().is_some_and(|(known, _)| *known == server) {
            return Task::none();
        }
        // Sempre a mesma senha, para as provas não tomarem o lugar das salas.
        let Some(pass) =
            self.seed.map(|seed| nekoyobu_hub::sha256(&[&seed[..], b"prova"].concat()))
        else {
            return Task::none();
        };
        let mut lent = Lent { server: server.clone(), pass: [0; 12] };
        lent.pass.copy_from_slice(&pass.as_bytes()[..12]);
        self.lend(&lent);
        self.lends = Some((server.clone(), false));
        in_background(move || nekoyobu_network::relay_answers(&lent))
            .map(move |works| Message::Lends(server.clone(), works == Some(true)))
    }

    /// A sala que vou criar, pelo meu servidor.
    pub(super) fn new_lent(&self) -> Option<Lent> {
        let (_, server) = self.lender()?;
        self.lends.as_ref().filter(|(known, works)| *known == server && *works)?;
        let seed = nekoyobu_hub::Key::random_seed().ok()?;
        let lent = Lent { server, pass: *seed.first_chunk()? };
        self.lend(&lent);
        Some(lent)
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

    /// Volta ao canal de que todos saíram, na hora combinada.
    fn come_back(&mut self) {
        let Some(returning) = &self.returning else { return };
        // Foi para outro lugar enquanto isso.
        if !matches!(self.stage, Stage::Home) {
            self.returning = None;
            return;
        }
        let server = returning.server;
        let index = self.hubs.lives.iter().position(|it| it.state.key == Some(server));
        let is_open = index.is_some_and(|it| self.hubs.lives[it].state.phase == Phase::Open);
        if Instant::now() < returning.at || !is_open {
            return;
        }
        if let (Some(index), Some(Returning { channel, kept, .. })) = (index, self.returning.take())
        {
            self.enter_voice(index, channel);
            let _ = self.restore_call(kept);
        }
    }

    /// Mantém a chamada em dia com o servidor: quem é membro, a senha, e se o canal ainda existe.
    pub(super) fn follow_voice(&mut self) {
        self.come_back();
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
            reduced: call.mute().cut(),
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
            self.news = Topic::Trouble.tell(self.t().hub.gone);
            return self.close_call(false);
        };
        let mine = self.identity.as_ref().map(|it| it.key());
        let me = state.members.iter().find(|member| Some(member.key) == mine);
        let is_hushed = me.is_some_and(|me| me.is_hushed(channel));
        if state.rules.is_some() && seat.hidden != is_hidden(state) {
            // A administração mudou isto no meio da conversa: volta ao canal do jeito novo.
            // Todos saem, e só depois voltam: quem chegasse antes bateria na chamada antiga dos outros.
            let first = seat.server.0[0];
            let mine = self.identity.as_ref().map_or(first, |it| it.key().0[0]);
            let at = Instant::now() + BACK + Duration::from_millis(3 * u64::from(mine));
            let server = seat.server;
            call.room().vanish();
            if let Some(kept) = self.keep_call(true) {
                self.close_call(false);
                self.returning = Some(Returning { at, server, channel, kept });
            }
            return;
        }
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
            self.news = Topic::Server.lead(words, Lead::Call);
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
            live.channel = Some(id);
            live.stop_search();
            self.follow_hubs();
        }
    }
}
