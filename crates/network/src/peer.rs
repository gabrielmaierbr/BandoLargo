//! Conexão direta e cifrada com uma pessoa.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use bandolargo_clock as clock;
use bandolargo_protocol::{Control, Member};
use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::channel::ChannelId;
use str0m::media::{Direction, Frequency, MediaData, MediaKind, MediaTime, Mid};
use str0m::net::{Protocol, Receive};
use str0m::{Event, IceConnectionState, Input, Output, Rtc};

use crate::offset::{self, Offset};
use crate::snapshot::Path;
use crate::sockets::Sockets;
use crate::{Result, VoiceSink};

const VOICE_RATE: u64 = 48_000;
/// Silêncio total por este tempo significa que a pessoa sumiu. Os ecos são bem mais frequentes.
const SILENCE_LIMIT: Duration = Duration::from_secs(3);
/// Espera pela conexão direta.
const CONNECT_LIMIT: Duration = Duration::from_secs(15);
/// Uma proposta se perde quando a outra pessoa também está voltando.
const ANSWER_LIMIT: Duration = Duration::from_secs(2);

pub struct Peer {
    pub member: Member,
    /// Pronta para voz e avisos.
    pub connected: bool,
    pub mic_muted: bool,
    pub deafened: bool,
    pub round_trip: Duration,
    pub voice_received: u32,
    pub voice_lost: u32,
    pub path: Option<Path>,
    rtc: Rtc,
    offer: Option<SdpPendingOffer>,
    /// Número da proposta que fiz.
    pub attempt: u32,
    audio: Option<Mid>,
    channel: Option<ChannelId>,
    offset: Offset,
    sink: Box<dyn VoiceSink>,
    created: Instant,
    last_heard: Instant,
    timeout: Instant,
}

/// O que a conexão contou à sala.
pub enum Notice {
    Connected,
    Said(Control),
    /// Caiu, ou não chegou a se formar.
    Gone,
}

impl Peer {
    fn new(member: Member, sink: Box<dyn VoiceSink>, sockets: &Sockets) -> Result<Self> {
        let now = Instant::now();
        let mut rtc = Rtc::builder()
            .clear_codecs()
            .enable_opus(true, false)
            .set_reordering_timeout_audio(Some(Duration::from_millis(30)))
            .build(now);
        for candidate in sockets.candidates()? {
            rtc.add_local_candidate(candidate);
        }
        Ok(Self {
            member,
            connected: false,
            mic_muted: false,
            deafened: false,
            round_trip: Duration::ZERO,
            voice_received: 0,
            voice_lost: 0,
            path: None,
            rtc,
            offer: None,
            attempt: 0,
            audio: None,
            channel: None,
            offset: Offset::default(),
            sink,
            created: now,
            last_heard: now,
            timeout: now,
        })
    }

    /// Propõe uma conexão. O texto vai para a outra pessoa.
    pub fn offer(
        member: Member,
        sink: Box<dyn VoiceSink>,
        sockets: &Sockets,
    ) -> Result<(String, Self)> {
        let mut peer = Self::new(member, sink, sockets)?;
        let mut changes = peer.rtc.sdp_api();
        let both = Direction::SendRecv;
        peer.audio = Some(changes.add_media(MediaKind::Audio, both, None, None, None));
        changes.add_channel("controle".into());
        let (offer, waiting) = changes.apply().ok_or("oferta vazia")?;
        peer.offer = Some(waiting);
        Ok((offer.to_sdp_string(), peer))
    }

    /// Aceita uma proposta e devolve a resposta.
    pub fn answer(
        member: Member,
        sink: Box<dyn VoiceSink>,
        sockets: &Sockets,
        offer: &str,
    ) -> Result<(String, Self)> {
        let mut peer = Self::new(member, sink, sockets)?;
        let answer = peer.rtc.sdp_api().accept_offer(SdpOffer::from_sdp_string(offer)?)?;
        Ok((answer.to_sdp_string(), peer))
    }

    /// Fiz uma proposta e ninguém respondeu a tempo.
    pub fn is_ignored(&self, now: Instant) -> bool {
        self.offer.is_some() && now.duration_since(self.created) > ANSWER_LIMIT
    }

    pub fn accept(&mut self, answer: &str) -> Result<()> {
        // O anfitrião pode ter demorado a decidir. O prazo da conexão conta daqui.
        self.created = Instant::now();
        let offer = self.offer.take().ok_or("resposta sem oferta")?;
        Ok(self.rtc.sdp_api().accept_answer(offer, SdpAnswer::from_sdp_string(answer)?)?)
    }

    /// Envia e entrega o que estiver pronto. Devolve quando precisa ser chamado de novo.
    pub fn poll(
        &mut self,
        sockets: &mut Sockets,
        now: Instant,
        notices: &mut Vec<Notice>,
    ) -> Instant {
        if self.advance(sockets, now, notices).is_err() || self.is_silent(now) {
            notices.push(Notice::Gone);
        }
        self.timeout
    }

    fn is_silent(&self, now: Instant) -> bool {
        if self.connected {
            now.duration_since(self.last_heard) > SILENCE_LIMIT
        } else {
            now.duration_since(self.created) > CONNECT_LIMIT
        }
    }

    fn advance(
        &mut self,
        sockets: &mut Sockets,
        now: Instant,
        notices: &mut Vec<Notice>,
    ) -> Result<()> {
        if now >= self.timeout {
            self.rtc.handle_input(Input::Timeout(now))?;
        }
        loop {
            match self.rtc.poll_output()? {
                Output::Timeout(at) => {
                    self.timeout = at;
                    return Ok(());
                }
                Output::Transmit(packet) => {
                    sockets.send(packet.source, packet.destination, &packet.contents);
                }
                Output::Event(Event::Closed) => {
                    // A outra pessoa desligou de propósito, mesmo sem ter dado tchau.
                    notices.push(Notice::Said(Control::Bye));
                    return Err("conexão encerrada".into());
                }
                Output::Event(Event::IceConnectionStateChange(
                    IceConnectionState::Disconnected,
                )) => {
                    return Err("conexão encerrada".into());
                }
                Output::Event(event) => self.react(event, notices),
            }
        }
    }

    fn react(&mut self, event: Event, notices: &mut Vec<Notice>) {
        match event {
            // Quem recebeu a proposta só conhece a mídia aqui.
            Event::MediaAdded(media) if media.kind == MediaKind::Audio => {
                self.audio = Some(media.mid);
            }
            Event::ChannelOpen(id, _) if self.channel.is_none() => {
                self.channel = Some(id);
                self.connected = true;
                notices.push(Notice::Connected);
            }
            Event::ChannelData(data) => match Control::decode(&data.data) {
                Some(Control::Ping(sent)) => self.send(&Control::Pong(sent, clock::now())),
                Some(Control::Pong(sent, remote)) => {
                    let now = clock::now();
                    self.offset.add(sent, remote, now);
                    self.round_trip = Duration::from_nanos(now.saturating_sub(sent));
                }
                Some(message) => notices.push(Notice::Said(message)),
                None => {}
            },
            Event::MediaData(media) if Some(media.mid) == self.audio => self.hear(&media),
            _ => {}
        }
    }

    fn hear(&mut self, media: &MediaData) {
        let at = self.captured_at(media, clock::now());
        self.voice_lost += self.sink.play(**media.seq_range.start(), &media.data, at);
        self.voice_received += 1;
    }

    /// Quando a voz foi captada, no relógio deste computador.
    ///
    /// Até o primeiro eco não se conhece o relógio do outro lado. Nesse instante inicial,
    /// conta a partir da chegada.
    fn captured_at(&self, media: &MediaData, now: u64) -> u64 {
        if !self.offset.is_known() {
            return now;
        }
        let age = offset::age(media.time.numer(), self.offset.remote(now), VOICE_RATE);
        now.saturating_sub(clock::nanos(age))
    }

    /// Entrega um datagrama, se for desta conexão.
    pub fn receive(
        &mut self,
        (from, to): (SocketAddr, SocketAddr),
        path: Path,
        data: &[u8],
        now: Instant,
    ) -> bool {
        // O que não for da chamada é ignorado, não derruba a conexão.
        let Ok(contents) = data.try_into() else { return false };
        let packet = Receive { proto: Protocol::Udp, source: from, destination: to, contents };
        let input = Input::Receive(now, packet);
        if !self.rtc.accepts(&input) {
            return false;
        }
        self.last_heard = now;
        self.path = Some(path);
        // Um erro aqui aparece como conexão encerrada na próxima volta.
        let _ = self.rtc.handle_input(input);
        true
    }

    pub fn send(&mut self, message: &Control) {
        if let Some(mut channel) = self.channel.and_then(|id| self.rtc.channel(id)) {
            let _ = channel.write(true, &message.encode());
        }
    }

    /// Troca a saída de voz, quando só depois da proposta se sabe quem é a pessoa.
    pub fn replace_sink(&mut self, sink: Box<dyn VoiceSink>) {
        self.sink = sink;
    }

    pub fn ping(&mut self) {
        self.send(&Control::Ping(clock::now()));
    }

    pub fn speak(&mut self, at: u64, packet: &[u8]) {
        if !self.connected {
            return;
        }
        let time = MediaTime::new(offset::mark(at, VOICE_RATE), Frequency::FORTY_EIGHT_KHZ);
        let Some(writer) = self.audio.and_then(|mid| self.rtc.writer(mid)) else { return };
        let Some(pt) = writer.payload_params().next().map(str0m::format::PayloadParams::pt) else {
            return;
        };
        let _ = writer.write(pt, Instant::now(), time, packet.to_vec());
    }

    /// Despede-se, para a outra pessoa não esperar pelo silêncio.
    pub fn close(&mut self, sockets: &mut Sockets) {
        let _ = self.rtc.close();
        let _ = self.advance(sockets, Instant::now(), &mut Vec::new());
    }
}
