//! Conexão entre os dois computadores. Uma thread cuida de tudo que passa pela rede.

use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use prototipo_video::Codec;
use prototipo_video::encoder::Message as EncoderMessage;
use str0m::bwe::{Bitrate, BweKind};
use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::channel::ChannelId;
use str0m::format::Codec as WireCodec;
use str0m::media::{
    Direction, Frequency, KeyframeRequestKind, MediaData, MediaKind, MediaTime, Mid,
};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, IceConnectionState, Input, Output, Rtc};

use crate::Result;
use crate::clock::{self, Offset};
use crate::control::Control;
use crate::state::State;
use crate::voice::Speaker;
use crate::watch::Packet;

const VOICE_RATE: u64 = 48_000;
const VIDEO_RATE: u64 = 90_000;
const START_BPS: f64 = 8e6;
/// Teto do vídeo, o ponto em que a qualidade parou de melhorar nos ensaios.
const MAX_VIDEO_BPS: f64 = 16e6;
/// O resto da banda fica para voz e retransmissões.
const VIDEO_SHARE: f64 = 0.8;
const PING_EVERY: Duration = Duration::from_millis(500);
/// Silêncio total por este tempo significa que o outro lado sumiu. Os ecos são bem mais
/// frequentes.
const SILENCE_LIMIT: Duration = Duration::from_secs(5);
/// Espera pela conexão direta.
const CONNECT_LIMIT: Duration = Duration::from_secs(15);

pub enum Command {
    Datagram(SocketAddr, Vec<u8>),
    /// Voz codificada e quando foi captada.
    Voice(u64, Vec<u8>),
    /// Quadro codificado, quando foi captado e formato.
    Video(u64, Codec, Vec<u8>),
    /// O vídeo recebido quebrou: pedir um quadro completo.
    NeedKeyframe,
    /// Começo do compartilhamento, com o caminho para ajustar o codificador, ou fim.
    Sharing(Option<Sender<EncoderMessage>>),
    Stop,
}

/// Conexão criada, antes de a thread começar.
pub struct Pending {
    rtc: Rtc,
    socket: UdpSocket,
    local: SocketAddr,
    offer: Option<SdpPendingOffer>,
    audio: Option<Mid>,
    video: Option<Mid>,
}

impl Pending {
    /// `codecs` são os que este computador consegue mostrar.
    fn new(ip: IpAddr, codecs: &[Codec]) -> Result<Self> {
        let socket = UdpSocket::bind((ip, 0))?;
        let local = socket.local_addr()?;
        let mut rtc = Rtc::builder()
            .clear_codecs()
            .enable_opus(true, false)
            .enable_av1(codecs.contains(&Codec::Av1))
            .enable_h264(codecs.contains(&Codec::H264))
            .enable_bwe(Some(Bitrate::from(START_BPS)))
            .set_reordering_timeout_audio(Some(Duration::from_millis(30)))
            .build(Instant::now());
        rtc.add_local_candidate(Candidate::host(local, "udp")?);
        rtc.bwe().set_bitrate(Bitrate::ZERO, Bitrate::from(MAX_VIDEO_BPS / VIDEO_SHARE));
        Ok(Self { rtc, socket, local, offer: None, audio: None, video: None })
    }

    pub fn offer(ip: IpAddr, codecs: &[Codec]) -> Result<(String, Self)> {
        let mut pending = Self::new(ip, codecs)?;
        let mut changes = pending.rtc.sdp_api();
        let both = Direction::SendRecv;
        pending.audio = Some(changes.add_media(MediaKind::Audio, both, None, None, None));
        pending.video = Some(changes.add_media(MediaKind::Video, both, None, None, None));
        changes.add_channel("controle".into());
        let (offer, waiting) = changes.apply().ok_or("oferta vazia")?;
        pending.offer = Some(waiting);
        Ok((offer.to_sdp_string(), pending))
    }

    pub fn answer(ip: IpAddr, codecs: &[Codec], offer: &str) -> Result<(String, Self)> {
        let mut pending = Self::new(ip, codecs)?;
        let answer = pending.rtc.sdp_api().accept_offer(SdpOffer::from_sdp_string(offer)?)?;
        Ok((answer.to_sdp_string(), pending))
    }

    pub fn accept(&mut self, answer: &str) -> Result<()> {
        let offer = self.offer.take().ok_or("resposta sem oferta")?;
        Ok(self.rtc.sdp_api().accept_answer(offer, SdpAnswer::from_sdp_string(answer)?)?)
    }

    /// Liga as threads da conexão. Termina quando receber [`Command::Stop`] ou a rede cair.
    pub fn start(
        self,
        (commands, received): (Sender<Command>, Receiver<Command>),
        speaker: Speaker,
        screen: Sender<Packet>,
        state: Arc<State>,
    ) -> Result<()> {
        let socket = self.socket.try_clone()?;
        thread::spawn(move || listen(&socket, &commands));
        thread::spawn(move || {
            let mut session = Session {
                rtc: self.rtc,
                socket: self.socket,
                local: self.local,
                audio: self.audio,
                video: self.video,
                channel: None,
                offset: Offset::default(),
                speaker,
                screen,
                encoder: None,
                state: state.clone(),
                last_heard: Instant::now(),
            };
            if let Err(error) = session.run(&received) {
                state.update(|details| details.error = Some(error.to_string()));
            }
            session.share(None);
            state.ended.store(true, Ordering::Relaxed);
        });
        Ok(())
    }
}

fn listen(socket: &UdpSocket, commands: &Sender<Command>) {
    let mut buffer = vec![0; 2048];
    loop {
        match socket.recv_from(&mut buffer) {
            Ok((len, from)) => {
                if commands.send(Command::Datagram(from, buffer[..len].to_vec())).is_err() {
                    return;
                }
            }
            // O Windows avisa assim que um envio anterior não chegou a ninguém.
            Err(error) if error.kind() == ErrorKind::ConnectionReset => {}
            Err(_) => return,
        }
    }
}

struct Session {
    rtc: Rtc,
    socket: UdpSocket,
    local: SocketAddr,
    audio: Option<Mid>,
    video: Option<Mid>,
    channel: Option<ChannelId>,
    offset: Offset,
    speaker: Speaker,
    screen: Sender<Packet>,
    encoder: Option<Sender<EncoderMessage>>,
    state: Arc<State>,
    last_heard: Instant,
}

impl Session {
    fn run(&mut self, commands: &Receiver<Command>) -> Result<()> {
        let started = Instant::now();
        let mut next_ping = started;
        loop {
            let Some(timeout) = self.drain()? else { return Ok(()) };
            let now = Instant::now();
            if self.state.connected.load(Ordering::Relaxed) {
                if now.duration_since(self.last_heard) > SILENCE_LIMIT {
                    return Ok(());
                }
            } else if now.duration_since(started) > CONNECT_LIMIT {
                return Err("não houve conexão direta entre os computadores".into());
            }
            if now >= next_ping {
                next_ping = now + PING_EVERY;
                self.send_control(Control::Ping(clock::now()))?;
                continue;
            }
            let wait = timeout.min(next_ping).saturating_duration_since(now);
            match commands.recv_timeout(wait) {
                Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => {
                    self.rtc.close()?;
                    self.drain()?;
                    return Ok(());
                }
                Ok(command) => self.handle(command)?,
                Err(RecvTimeoutError::Timeout) => {
                    self.rtc.handle_input(Input::Timeout(Instant::now()))?;
                }
            }
        }
    }

    /// Envia e entrega o que estiver pronto. `None` quando a chamada acabou.
    fn drain(&mut self) -> Result<Option<Instant>> {
        loop {
            match self.rtc.poll_output()? {
                Output::Timeout(at) => return Ok(Some(at)),
                Output::Transmit(packet) => {
                    // Um envio perdido é como um pacote perdido na rede.
                    let _ = self.socket.send_to(&packet.contents, packet.destination);
                }
                Output::Event(
                    Event::Closed
                    | Event::IceConnectionStateChange(IceConnectionState::Disconnected),
                ) => return Ok(None),
                Output::Event(event) => self.react(event)?,
            }
        }
    }

    fn react(&mut self, event: Event) -> Result<()> {
        match event {
            Event::Connected => {
                self.state.connected.store(true, Ordering::Relaxed);
                self.publish_codecs();
            }
            // Quem recebeu a oferta só conhece as mídias aqui, antes ou depois de conectar.
            Event::MediaAdded(media) => {
                match media.kind {
                    MediaKind::Audio => self.audio = Some(media.mid),
                    MediaKind::Video => self.video = Some(media.mid),
                }
                self.publish_codecs();
            }
            Event::ChannelOpen(id, _) => self.channel = Some(id),
            Event::ChannelData(data) => {
                if let Some(message) = Control::decode(&data.data) {
                    self.control(message)?;
                }
            }
            Event::MediaData(media) if Some(media.mid) == self.audio => self.hear(&media)?,
            Event::MediaData(media) => self.see(&media),
            Event::KeyframeRequest(_) => self.tell_encoder(EncoderMessage::Keyframe),
            Event::EgressBitrateEstimate(BweKind::Twcc { estimate, .. }) => {
                self.state.set_bandwidth(estimate.as_f64());
                self.tell_encoder(EncoderMessage::Bitrate(video_bps(estimate.as_f64())));
            }
            _ => {}
        }
        Ok(())
    }

    /// Guarda os formatos combinados, com o AV1 na frente.
    fn publish_codecs(&mut self) {
        let Some(writer) = self.video.and_then(|mid| self.rtc.writer(mid)) else { return };
        let agreed: Vec<_> = writer.payload_params().filter_map(|p| ours(p.spec().codec)).collect();
        self.state.update(|details| {
            details.codecs = vec![Codec::Av1, Codec::H264];
            details.codecs.retain(|codec| agreed.contains(codec));
        });
    }

    /// Quando a mídia foi captada, no relógio deste computador.
    ///
    /// Até o primeiro eco não se conhece o relógio do outro lado. Nesse instante inicial,
    /// conta a partir da chegada.
    fn captured_at(&self, media: &MediaData, now: u64, rate: u64) -> u64 {
        if !self.offset.is_known() {
            return now;
        }
        now.saturating_sub(clock::nanos(clock::age(
            media.time.numer(),
            self.offset.remote(now),
            rate,
        )))
    }

    fn hear(&mut self, media: &MediaData) -> Result<()> {
        let now = clock::now();
        let first = **media.seq_range.start();
        let lost =
            self.speaker.play(first, &media.data, self.captured_at(media, now, VOICE_RATE))?;
        self.state.voice_lost.fetch_add(lost, Ordering::Relaxed);
        self.state.voice_received.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    fn see(&self, media: &MediaData) {
        let Some(codec) = ours(media.params.spec().codec) else { return };
        let now = clock::now();
        self.state.video_frames.fetch_add(1, Ordering::Relaxed);
        self.state.video_bytes.fetch_add(media.data.len() as u64, Ordering::Relaxed);
        let _ = self.screen.send(Packet {
            codec,
            data: media.data.clone(),
            is_keyframe: media.is_keyframe(),
            contiguous: media.contiguous,
            captured_at: self.captured_at(media, now, VIDEO_RATE),
        });
    }

    fn control(&mut self, message: Control) -> Result<()> {
        match message {
            Control::Ping(sent) => self.send_control(Control::Pong(sent, clock::now()))?,
            Control::Pong(sent, remote) => {
                let now = clock::now();
                self.offset.add(sent, remote, now);
                self.state.set_round_trip(now.saturating_sub(sent));
            }
            Control::Sharing(on) => self.state.remote_sharing.store(on, Ordering::Relaxed),
        }
        Ok(())
    }

    fn send_control(&mut self, message: Control) -> Result<()> {
        if let Some(mut channel) = self.channel.and_then(|id| self.rtc.channel(id)) {
            // Fila cheia: o próximo eco resolve.
            let _ = channel.write(true, &message.encode())?;
        }
        Ok(())
    }

    fn handle(&mut self, command: Command) -> Result<()> {
        let now = Instant::now();
        match command {
            Command::Datagram(from, data) => {
                // O que não for desta chamada é ignorado, não derruba a conexão.
                let Ok(contents) = data.as_slice().try_into() else { return Ok(()) };
                let input = Input::Receive(
                    now,
                    Receive {
                        proto: Protocol::Udp,
                        source: from,
                        destination: self.local,
                        contents,
                    },
                );
                if self.rtc.accepts(&input) {
                    self.last_heard = now;
                    self.rtc.handle_input(input)?;
                }
            }
            Command::Voice(at, data) => {
                let time = MediaTime::new(clock::mark(at, VOICE_RATE), Frequency::FORTY_EIGHT_KHZ);
                self.write(self.audio, None, time, data)?;
            }
            Command::Video(at, codec, data) => {
                let time = MediaTime::new(clock::mark(at, VIDEO_RATE), Frequency::NINETY_KHZ);
                self.write(self.video, Some(codec), time, data)?;
            }
            Command::NeedKeyframe => {
                self.state.video_repairs.fetch_add(1, Ordering::Relaxed);
                if let Some(mut writer) = self.video.and_then(|mid| self.rtc.writer(mid)) {
                    // Antes do primeiro quadro não há a quem pedir.
                    let _ = writer.request_keyframe(None, KeyframeRequestKind::Pli);
                }
            }
            Command::Sharing(encoder) => {
                self.share(encoder);
                self.send_control(Control::Sharing(self.encoder.is_some()))?;
            }
            Command::Stop => {}
        }
        Ok(())
    }

    fn write(
        &mut self,
        mid: Option<Mid>,
        codec: Option<Codec>,
        time: MediaTime,
        data: Vec<u8>,
    ) -> Result<()> {
        if !self.state.connected.load(Ordering::Relaxed) {
            return Ok(());
        }
        let Some(writer) = mid.and_then(|mid| self.rtc.writer(mid)) else { return Ok(()) };
        let pt = writer
            .payload_params()
            .find(|params| ours(params.spec().codec) == codec)
            .map(str0m::format::PayloadParams::pt);
        if let Some(pt) = pt {
            writer.write(pt, Instant::now(), time, data)?;
        }
        Ok(())
    }

    fn share(&mut self, encoder: Option<Sender<EncoderMessage>>) {
        self.encoder = encoder;
        self.tell_encoder(EncoderMessage::Bitrate(video_bps(self.state.bandwidth())));
    }

    fn tell_encoder(&self, message: EncoderMessage) {
        if let Some(encoder) = &self.encoder {
            let _ = encoder.send(message);
        }
    }
}

const fn ours(codec: WireCodec) -> Option<Codec> {
    match codec {
        WireCodec::H264 => Some(Codec::H264),
        WireCodec::Av1 => Some(Codec::Av1),
        _ => None,
    }
}

/// Quanto o vídeo pode usar da banda estimada.
fn video_bps(bandwidth: f64) -> u32 {
    let bandwidth = if bandwidth > 0.0 { bandwidth } else { START_BPS };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let bps = (bandwidth * VIDEO_SHARE).clamp(300_000.0, MAX_VIDEO_BPS) as u32;
    bps
}

/// Caminho de entrada da conexão.
pub fn commands() -> (Sender<Command>, Receiver<Command>) {
    channel()
}

#[cfg(test)]
mod tests {
    use super::video_bps;

    #[test]
    fn video_leaves_room_and_has_limits() {
        assert_eq!(video_bps(10e6), 8_000_000);
        assert_eq!(video_bps(900e6), 16_000_000);
        assert_eq!(video_bps(1e3), 300_000);
        assert_eq!(video_bps(0.0), 6_400_000);
    }
}
