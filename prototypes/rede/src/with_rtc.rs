use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use bytes::{Bytes, BytesMut};
use rtc::data_channel::RTCDataChannelId;
use rtc::interceptor::{
    BandwidthEstimator, CongestionControlBuilder, EstimatorStats, Gcc, PacketReport, Registry,
    Slot, TwccReceiverBuilder, TwccSenderBuilder,
};
use rtc::media::io::sample_builder::SampleBuilder;
use rtc::media_stream::MediaStreamTrack;
use rtc::peer_connection::configuration::RTCConfigurationBuilder;
use rtc::peer_connection::configuration::interceptor_registry::{
    CongestionFeedback, configure_congestion_control, register_default_interceptors,
};
use rtc::peer_connection::configuration::media_engine::{
    MIME_TYPE_AV1, MIME_TYPE_H264, MIME_TYPE_OPUS, MIME_TYPE_RTX, MediaEngine,
};
use rtc::peer_connection::event::{RTCDataChannelEvent, RTCPeerConnectionEvent};
use rtc::peer_connection::message::{RTCMessage, TaggedRTCMessage};
use rtc::peer_connection::sdp::RTCSessionDescription;
use rtc::peer_connection::state::RTCPeerConnectionState;
use rtc::peer_connection::transport::{CandidateConfig, CandidateHostConfig, RTCIceCandidate};
use rtc::peer_connection::{RTCPeerConnection, RTCPeerConnectionBuilder};
use rtc::rtp::Packet;
use rtc::rtp::codec::av1::Av1Depacketizer;
use rtc::rtp::codec::h264::H264Packet;
use rtc::rtp::packetizer::{Depacketizer, Packetizer, new_packetizer};
use rtc::rtp::sequence::new_random_sequencer;
use rtc::rtp_transceiver::RTCRtpSenderId;
use rtc::rtp_transceiver::rtp_sender::{
    RTCPFeedback, RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters,
    RTCRtpEncodingParameters, RTCRtpHeaderExtensionCapability, RtpCodecKind,
};
use rtc::sansio::Protocol;
use rtc::shared::{TaggedBytesMut, TransportContext, TransportProtocol};

use crate::peer::{Action, Codec, Peer, Result, Setup};

const MTU: usize = 1200;
const VOICE_PT: u8 = 111;
const VIDEO_PT: u8 = 102;
/// Fila do canal de arquivos, igual à do str0m.
const MAX_FILE_QUEUE: usize = 128 * 1024;

/// Publica a estimativa, que a biblioteca guarda para si.
struct Reporting {
    inner: Gcc,
    target: Arc<AtomicU64>,
}

impl Reporting {
    fn publish(&self) {
        self.target.store(self.inner.target_bitrate().to_bits(), Ordering::Relaxed);
    }
}

impl BandwidthEstimator for Reporting {
    fn on_reports(&mut self, now: Instant, reports: &[PacketReport]) {
        self.inner.on_reports(now, reports);
        self.publish();
    }

    fn target_bitrate(&self) -> f64 {
        self.inner.target_bitrate()
    }

    fn handle_timeout(&mut self, now: Instant) {
        self.inner.handle_timeout(now);
        self.publish();
    }

    fn poll_timeout(&self) -> Option<Instant> {
        self.inner.poll_timeout()
    }

    fn stats(&self) -> EstimatorStats {
        self.inner.stats()
    }
}

/// Remontagem dos quadros. No `rtc` ela fica por conta do aplicativo.
enum Frames {
    H264(SampleBuilder<H264Packet>),
    Av1(SampleBuilder<Av1Depacketizer>),
}

impl Frames {
    fn new(codec: Codec) -> Self {
        match codec {
            Codec::H264 => Self::H264(builder(H264Packet::default())),
            Codec::Av1 => Self::Av1(builder(Av1Depacketizer::default())),
        }
    }

    fn push(&mut self, now: Instant, packet: Packet) {
        match self {
            Self::H264(frames) => frames.push(now, packet),
            Self::Av1(frames) => frames.push(now, packet),
        }
    }

    fn pop(&mut self, now: Instant) -> Option<Bytes> {
        match self {
            Self::H264(frames) => frames.pop(now),
            Self::Av1(frames) => frames.pop(now),
        }
        .map(|sample| sample.data)
    }
}

fn builder<T: Depacketizer>(depacketizer: T) -> SampleBuilder<T> {
    SampleBuilder::new(1024, depacketizer, 90_000).with_max_time_delay(Duration::from_millis(300))
}

struct Sending {
    sender: RTCRtpSenderId,
    packetizer: Box<dyn Packetizer>,
    last_time: Option<u64>,
}

pub struct RtcPeer {
    connection: RTCPeerConnection,
    setup: Setup,
    voice: Option<Sending>,
    video: Option<Sending>,
    frames: Frames,
    channel: Option<RTCDataChannelId>,
    target: Arc<AtomicU64>,
}

/// Mesmo controle de congestionamento, sem a fila de envio única que atrasa a voz.
///
/// Um aplicativo real precisaria da própria fila, com prioridade para a voz.
fn without_pacer(estimator: Reporting, media: &mut MediaEngine) -> Result<Registry> {
    for kind in [RtpCodecKind::Video, RtpCodecKind::Audio] {
        let feedback = RTCPFeedback { typ: "transport-cc".to_owned(), parameter: String::new() };
        media.register_feedback(feedback, kind);
        let uri = "http://www.ietf.org/id/draft-holmer-rmcat-transport-wide-cc-extensions-01";
        let extension = RTCRtpHeaderExtensionCapability { uri: uri.to_owned() };
        media.register_header_extension(extension, kind, None)?;
    }
    Ok(Registry::new()
        .with(Slot::CongestionControl, CongestionControlBuilder::new(estimator).build())
        .with(Slot::TwccSender, TwccSenderBuilder::new().build())
        .with(Slot::TwccReceiver, TwccReceiverBuilder::new().build()))
}

fn voice_codec() -> RTCRtpCodecParameters {
    parameters(MIME_TYPE_OPUS, 48_000, 2, "minptime=10;useinbandfec=1", VOICE_PT)
}

fn video_codec(codec: Codec) -> RTCRtpCodecParameters {
    let (mime, format) = match codec {
        Codec::H264 => (
            MIME_TYPE_H264,
            "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e01f",
        ),
        Codec::Av1 => (MIME_TYPE_AV1, "profile-id=0"),
    };
    parameters(mime, 90_000, 0, format, VIDEO_PT)
}

fn parameters(mime: &str, rate: u32, channels: u16, format: &str, pt: u8) -> RTCRtpCodecParameters {
    RTCRtpCodecParameters {
        rtp_codec: RTCRtpCodec {
            mime_type: mime.to_owned(),
            clock_rate: rate,
            channels,
            sdp_fmtp_line: format.to_owned(),
            rtcp_feedback: vec![],
        },
        payload_type: pt,
    }
}

impl RtcPeer {
    pub fn new(now: Instant, setup: Setup) -> Result<Self> {
        let mut media = MediaEngine::default();
        media.register_codec(voice_codec(), RtpCodecKind::Audio)?;
        media.register_codec(video_codec(setup.codec), RtpCodecKind::Video)?;
        let resend = parameters(MIME_TYPE_RTX, 90_000, 0, &format!("apt={VIDEO_PT}"), VIDEO_PT + 1);
        media.register_codec(resend, RtpCodecKind::Video)?;

        let target = Arc::new(AtomicU64::new(setup.start_bps.to_bits()));
        let estimator = Reporting {
            inner: Gcc::new(setup.start_bps, 100_000.0, setup.max_bps),
            target: target.clone(),
        };
        let registry = if setup.tuned {
            without_pacer(estimator, &mut media)?
        } else {
            configure_congestion_control(
                Registry::new(),
                estimator,
                CongestionFeedback::Twcc,
                &mut media,
            )?
        };
        let registry = register_default_interceptors(registry, &mut media)?;
        let mut connection = RTCPeerConnectionBuilder::new()
            .with_configuration(RTCConfigurationBuilder::new().build())
            .with_media_engine(media)
            .with_interceptor_registry(registry)
            .build(now)?;
        let candidate = CandidateHostConfig {
            base_config: CandidateConfig {
                network: "udp".to_owned(),
                address: setup.local.ip().to_string(),
                port: setup.local.port(),
                component: 1,
                ..Default::default()
            },
            ..Default::default()
        }
        .new_candidate_host()?;
        connection.add_local_candidate(RTCIceCandidate::from(&candidate).to_json()?)?;
        let frames = Frames::new(setup.codec);
        Ok(Self { connection, setup, voice: None, video: None, frames, channel: None, target })
    }

    fn add_track(
        &mut self,
        now: Instant,
        name: &str,
        kind: RtpCodecKind,
        codec: RTCRtpCodecParameters,
        ssrc: u32,
    ) -> Result<Sending> {
        let track = MediaStreamTrack::new(
            "bando".to_owned(),
            name.to_owned(),
            name.to_owned(),
            kind,
            vec![RTCRtpEncodingParameters {
                rtp_coding_parameters: RTCRtpCodingParameters {
                    ssrc: Some(ssrc),
                    ..Default::default()
                },
                codec: codec.rtp_codec.clone(),
                ..Default::default()
            }],
        );
        let sender = self.connection.add_track(track)?;
        let packetizer = new_packetizer(
            now,
            MTU,
            codec.payload_type,
            ssrc,
            codec.rtp_codec.payloader()?,
            Box::new(new_random_sequencer()),
            codec.rtp_codec.clock_rate,
        );
        Ok(Sending { sender, packetizer: Box::new(packetizer), last_time: None })
    }

    fn send(
        connection: &mut RTCPeerConnection,
        sending: Option<&mut Sending>,
        now: Instant,
        time: u64,
        data: &[u8],
    ) -> Result<()> {
        let sending = sending.ok_or("mídia não negociada")?;
        // O empacotador avança o relógio depois de cada quadro, então recebe a diferença antes.
        let step = time - sending.last_time.replace(time).unwrap_or(time);
        sending.packetizer.skip_samples(u32::try_from(step)?);
        let packets = sending.packetizer.packetize(now, &Bytes::copy_from_slice(data), 0)?;
        let mut sender = connection.rtp_sender(sending.sender).ok_or("envio removido")?;
        for packet in packets {
            sender.write_rtp(now, packet)?;
        }
        Ok(())
    }
}

impl Peer for RtcPeer {
    fn offer(&mut self, now: Instant) -> Result<String> {
        self.voice = Some(self.add_track(now, "voz", RtpCodecKind::Audio, voice_codec(), 1111)?);
        let codec = video_codec(self.setup.codec);
        self.video = Some(self.add_track(now, "tela", RtpCodecKind::Video, codec, 2222)?);
        self.channel = Some(self.connection.create_data_channel("arquivos", None)?.id());
        let offer = self.connection.create_offer(None)?;
        self.connection.set_local_description(now, offer)?;
        Ok(self.connection.local_description().ok_or("oferta vazia")?.sdp)
    }

    fn accept_offer(&mut self, now: Instant, offer: &str) -> Result<String> {
        self.connection
            .set_remote_description(now, RTCSessionDescription::offer(offer.to_owned())?)?;
        let answer = self.connection.create_answer(None)?;
        self.connection.set_local_description(now, answer)?;
        Ok(self.connection.local_description().ok_or("resposta vazia")?.sdp)
    }

    fn accept_answer(&mut self, now: Instant, answer: &str) -> Result<()> {
        let answer = RTCSessionDescription::answer(answer.to_owned())?;
        Ok(self.connection.set_remote_description(now, answer)?)
    }

    fn receive(&mut self, now: Instant, packet: &[u8]) -> Result<()> {
        Ok(self.connection.handle_read(TaggedBytesMut {
            now,
            transport: TransportContext {
                local_addr: self.setup.local,
                peer_addr: self.setup.remote,
                ecn: None,
                transport_protocol: TransportProtocol::UDP,
            },
            message: BytesMut::from(packet),
        })?)
    }

    fn timeout(&mut self, now: Instant) -> Result<()> {
        Ok(self.connection.handle_timeout(now)?)
    }

    fn next_timeout(&mut self) -> Option<Instant> {
        self.connection.poll_timeout()
    }

    fn poll(&mut self, now: Instant) -> Result<Vec<Action>> {
        let mut actions = Vec::new();
        while let Some(packet) = self.connection.poll_write() {
            actions.push(Action::Packet(packet.message.to_vec()));
        }
        while let Some(event) = self.connection.poll_event() {
            match event {
                RTCPeerConnectionEvent::OnConnectionStateChangeEvent(
                    RTCPeerConnectionState::Connected,
                ) => actions.push(Action::Connected),
                RTCPeerConnectionEvent::OnDataChannel(RTCDataChannelEvent::OnOpen(id)) => {
                    self.channel = Some(id);
                    actions.push(Action::ChannelOpen);
                }
                _ => {}
            }
        }
        while let Some(TaggedRTCMessage { message, .. }) = self.connection.poll_read() {
            match message {
                RTCMessage::RtpPacket(_, packet) if packet.header.payload_type == VOICE_PT => {
                    actions.push(Action::Voice(packet.payload.to_vec()));
                }
                RTCMessage::RtpPacket(_, packet) => self.frames.push(now, packet),
                RTCMessage::DataChannelMessage(_, message) => {
                    actions.push(Action::File(message.data.to_vec()));
                }
                _ => {}
            }
        }
        while let Some(frame) = self.frames.pop(now) {
            actions.push(Action::Video(frame.to_vec()));
        }
        Ok(actions)
    }

    fn send_voice(&mut self, now: Instant, time: u64, data: &[u8]) -> Result<()> {
        Self::send(&mut self.connection, self.voice.as_mut(), now, time, data)
    }

    fn send_video(&mut self, now: Instant, time: u64, data: &[u8]) -> Result<()> {
        Self::send(&mut self.connection, self.video.as_mut(), now, time, data)
    }

    fn send_file(&mut self, now: Instant, data: &[u8]) -> Result<bool> {
        let id = self.channel.ok_or("canal não aberto")?;
        let mut channel = self.connection.data_channel(id).ok_or("canal fechado")?;
        if channel.outstanding_bytes() + data.len() > MAX_FILE_QUEUE {
            return Ok(false);
        }
        channel.send(now, BytesMut::from(data))?;
        Ok(true)
    }

    fn target_bps(&self) -> f64 {
        f64::from_bits(self.target.load(Ordering::Relaxed))
    }
}
