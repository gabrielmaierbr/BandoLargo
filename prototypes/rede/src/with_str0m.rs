use std::time::{Duration, Instant};

use str0m::bwe::{Bitrate, BweKind};
use str0m::change::{SdpAnswer, SdpOffer, SdpPendingOffer};
use str0m::channel::ChannelId;
use str0m::media::{Direction, Frequency, MediaKind, MediaTime, Mid};
use str0m::net::{Protocol, Receive};
use str0m::{Candidate, Event, Input, Output, Rtc};

use crate::peer::{Action, Codec, Peer, Result, Setup};

const PROBE_EVERY: Duration = Duration::from_secs(3);

pub struct Str0mPeer {
    rtc: Rtc,
    setup: Setup,
    pending: Option<SdpPendingOffer>,
    audio: Option<Mid>,
    video: Option<Mid>,
    channel: Option<ChannelId>,
    next: Option<Instant>,
    target: f64,
    /// Última vez em que procurou mais banda.
    probed: Instant,
    lowered: bool,
}

impl Str0mPeer {
    pub fn new(now: Instant, setup: Setup) -> Result<Self> {
        let config = Rtc::builder()
            .clear_codecs()
            .enable_opus(true, false)
            .enable_bwe(Some(Bitrate::from(setup.start_bps)));
        // O padrão espera até um segundo por uma voz perdida.
        let config = if setup.tuned {
            config.set_reordering_timeout_audio(Some(Duration::from_millis(30)))
        } else {
            config
        };
        let config = match setup.codec {
            Codec::H264 => config.enable_h264(true),
            Codec::Av1 => config.enable_av1(true),
        };
        let mut rtc = config.build(now);
        rtc.add_local_candidate(Candidate::host(setup.local, "udp")?);
        rtc.bwe().set_bitrate(
            Bitrate::ZERO,
            Bitrate::from(if setup.tuned { setup.needed_bps } else { setup.max_bps }),
        );
        Ok(Self {
            rtc,
            setup,
            pending: None,
            audio: None,
            video: None,
            channel: None,
            next: Some(now),
            target: setup.start_bps,
            probed: now,
            lowered: false,
        })
    }

    fn write(
        &mut self,
        mid: Option<Mid>,
        now: Instant,
        time: MediaTime,
        data: &[u8],
    ) -> Result<()> {
        let writer = mid.and_then(|mid| self.rtc.writer(mid)).ok_or("mídia não negociada")?;
        let pt = writer.payload_params().next().ok_or("nenhum codec em comum")?.pt();
        Ok(writer.write(pt, now, time, data)?)
    }
}

impl Peer for Str0mPeer {
    fn offer(&mut self, _now: Instant) -> Result<String> {
        let mut changes = self.rtc.sdp_api();
        self.audio =
            Some(changes.add_media(MediaKind::Audio, Direction::SendRecv, None, None, None));
        self.video =
            Some(changes.add_media(MediaKind::Video, Direction::SendRecv, None, None, None));
        self.channel = Some(changes.add_channel("arquivos".into()));
        let (offer, pending) = changes.apply().ok_or("nada a negociar")?;
        self.pending = Some(pending);
        Ok(offer.to_sdp_string())
    }

    fn accept_offer(&mut self, _now: Instant, offer: &str) -> Result<String> {
        let answer = self.rtc.sdp_api().accept_offer(SdpOffer::from_sdp_string(offer)?)?;
        Ok(answer.to_sdp_string())
    }

    fn accept_answer(&mut self, _now: Instant, answer: &str) -> Result<()> {
        let pending = self.pending.take().ok_or("resposta sem oferta")?;
        Ok(self.rtc.sdp_api().accept_answer(pending, SdpAnswer::from_sdp_string(answer)?)?)
    }

    fn receive(&mut self, now: Instant, packet: &[u8]) -> Result<()> {
        let receive = Receive {
            proto: Protocol::Udp,
            source: self.setup.remote,
            destination: self.setup.local,
            contents: packet.try_into()?,
        };
        Ok(self.rtc.handle_input(Input::Receive(now, receive))?)
    }

    fn timeout(&mut self, now: Instant) -> Result<()> {
        Ok(self.rtc.handle_input(Input::Timeout(now))?)
    }

    fn next_timeout(&mut self) -> Option<Instant> {
        self.next
    }

    fn poll(&mut self, _now: Instant) -> Result<Vec<Action>> {
        let mut actions = Vec::new();
        loop {
            match self.rtc.poll_output()? {
                Output::Timeout(at) => {
                    self.next = Some(at);
                    return Ok(actions);
                }
                Output::Transmit(packet) => actions.push(Action::Packet(packet.contents.to_vec())),
                Output::Event(Event::Connected) => actions.push(Action::Connected),
                Output::Event(Event::ChannelOpen(id, _)) => {
                    self.channel = Some(id);
                    actions.push(Action::ChannelOpen);
                }
                Output::Event(Event::ChannelData(data)) => {
                    actions.push(Action::File(data.data.clone()));
                }
                Output::Event(Event::MediaData(media)) => {
                    let data = media.data.to_vec();
                    actions.push(if media.params.spec().codec.is_audio() {
                        Action::Voice(data)
                    } else {
                        Action::Video(data)
                    });
                }
                Output::Event(Event::EgressBitrateEstimate(BweKind::Twcc { estimate, .. })) => {
                    self.target = estimate.as_f64();
                }
                Output::Event(_) => {}
            }
        }
    }

    fn send_voice(&mut self, now: Instant, time: u64, data: &[u8]) -> Result<()> {
        // Só um pedido maior que o anterior faz a biblioteca procurar mais banda.
        // O pedido menor precisa ser visto antes, em outra volta.
        let is_short = self.target < self.setup.needed_bps;
        let needed = Bitrate::from(self.setup.needed_bps);
        if self.setup.tuned && std::mem::take(&mut self.lowered) {
            self.rtc.bwe().set_bitrate(Bitrate::ZERO, needed);
        } else if self.setup.tuned && is_short && now - self.probed > PROBE_EVERY {
            (self.probed, self.lowered) = (now, true);
            self.rtc.bwe().set_bitrate(Bitrate::ZERO, needed * 0.5);
        }
        self.write(self.audio, now, MediaTime::new(time, Frequency::FORTY_EIGHT_KHZ), data)
    }

    fn send_video(&mut self, now: Instant, time: u64, data: &[u8]) -> Result<()> {
        self.write(self.video, now, MediaTime::new(time, Frequency::NINETY_KHZ), data)
    }

    fn send_file(&mut self, _now: Instant, data: &[u8]) -> Result<bool> {
        let id = self.channel.ok_or("canal não aberto")?;
        let mut channel = self.rtc.channel(id).ok_or("canal fechado")?;
        Ok(channel.write(true, data)?)
    }

    fn target_bps(&self) -> f64 {
        self.target
    }
}
