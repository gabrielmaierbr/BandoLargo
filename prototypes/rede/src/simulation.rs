//! Uma chamada inteira em relógio virtual: A manda voz, vídeo e arquivo para B.

use std::time::{Duration, Instant};

use crate::link::{Conditions, Link};
use crate::media;
use crate::peer::{Action, Codec, Peer, Result};

const VOICE_EVERY: Duration = Duration::from_millis(10);
const FPS: u32 = 60;
/// Parte da estimativa que o vídeo usa. O resto fica para voz e retransmissões.
const VIDEO_SHARE: f64 = 0.8;
const MESSAGE: usize = 16 * 1024;
/// Prazo para conectar.
const CONNECT_LIMIT: Duration = Duration::from_secs(20);

pub struct Scenario {
    pub name: &'static str,
    /// Condições a partir de cada segundo da chamada.
    pub steps: Vec<(u64, Conditions)>,
    pub seconds: u64,
    pub video_max_mbps: f64,
    pub with_file: bool,
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub connected_after: Duration,
    pub voice: Vec<Duration>,
    pub voice_sent: usize,
    pub video: Vec<Duration>,
    pub video_sent: usize,
    /// Maior intervalo sem quadro novo.
    pub longest_freeze: Duration,
    /// Estimativa em Mbps no fim de cada segundo.
    pub target: Vec<f64>,
    pub file_bytes: usize,
    pub wire_bytes: usize,
    /// Tempo real gasto dentro das duas bibliotecas, sem a conferência do teste.
    pub processing: Duration,
    /// Vezes que o programa precisou acordar.
    pub wakeups: usize,
}

struct Call<'a> {
    a: &'a mut dyn Peer,
    b: &'a mut dyn Peer,
    to_a: Link,
    to_b: Link,
    connected: [bool; 2],
    channel_open: bool,
}

/// O que B recebeu em um passo.
type Received = Vec<Action>;

impl Call<'_> {
    /// Entrega pacotes e vencimentos até `now` e recolhe a mídia que chegou em B.
    fn step(&mut self, now: Instant) -> Result<Received> {
        let mut received = Vec::new();
        while let Some(packet) = self.to_a.arrived(now) {
            self.a.receive(now, &packet)?;
            self.collect(now, &mut received)?;
        }
        while let Some(packet) = self.to_b.arrived(now) {
            self.b.receive(now, &packet)?;
            self.collect(now, &mut received)?;
        }
        if self.a.next_timeout().is_some_and(|at| at <= now) {
            self.a.timeout(now)?;
        }
        if self.b.next_timeout().is_some_and(|at| at <= now) {
            self.b.timeout(now)?;
        }
        self.collect(now, &mut received)?;
        Ok(received)
    }

    fn collect(&mut self, now: Instant, received: &mut Received) -> Result<()> {
        for action in self.a.poll(now)? {
            match action {
                Action::Packet(packet) => self.to_b.send(now, packet),
                Action::Connected => self.connected[0] = true,
                Action::ChannelOpen => self.channel_open = true,
                _ => {}
            }
        }
        for action in self.b.poll(now)? {
            match action {
                Action::Packet(packet) => self.to_a.send(now, packet),
                Action::Connected => self.connected[1] = true,
                Action::ChannelOpen => {}
                media => received.push(media),
            }
        }
        Ok(())
    }

    /// Próximo instante em que algo acontece. Sempre avança, mesmo se um vencimento repetir.
    fn next(&mut self, now: Instant) -> Instant {
        let soon = now + Duration::from_micros(100);
        [
            self.to_a.next_arrival(),
            self.to_b.next_arrival(),
            self.a.next_timeout(),
            self.b.next_timeout(),
        ]
        .into_iter()
        .flatten()
        .min()
        .map_or(now + Duration::from_millis(5), |at| at.max(soon))
        .min(now + Duration::from_millis(5))
    }
}

pub fn run(
    scenario: &Scenario,
    codec: Codec,
    seed: u64,
    start: Instant,
    a: &mut dyn Peer,
    b: &mut dyn Peer,
) -> Result<Outcome> {
    let conditions = scenario.steps[0].1;
    let mut call = Call {
        a,
        b,
        to_a: Link::new(conditions, seed),
        to_b: Link::new(conditions, seed + 7919),
        connected: [false; 2],
        channel_open: false,
    };
    let mut now = start;
    let offer = call.a.offer(now)?;
    let answer = call.b.accept_offer(now, &offer)?;
    call.a.accept_answer(now, &answer)?;
    while call.connected != [true; 2] || (scenario.with_file && !call.channel_open) {
        call.step(now)?;
        now = call.next(now);
        if now.duration_since(start) > CONNECT_LIMIT {
            return Err(format!("não conectou: {:?}", call.connected).into());
        }
    }

    let mut out = Outcome { connected_after: now.duration_since(start), ..Outcome::default() };
    let begin = now;
    let end = begin + Duration::from_secs(scenario.seconds);
    let mut sizes: Vec<usize> = Vec::new();
    let mut seen_video = 0;
    let mut last_frame = begin;
    let message = vec![7; MESSAGE];
    let mut steps = scenario.steps.iter().skip(1).peekable();
    // Um segundo a mais para chegar o que já saiu.
    while now < end + Duration::from_secs(1) {
        while let Some((_, new)) = steps.next_if(|(at, _)| now >= begin + Duration::from_secs(*at))
        {
            call.to_b.conditions = *new;
            call.to_a.conditions = *new;
        }
        let voice_at = begin + VOICE_EVERY * u32::try_from(out.voice_sent)?;
        if voice_at < end && voice_at <= now {
            let index = u32::try_from(out.voice_sent)?;
            let voice = media::voice(index);
            let clock = Instant::now();
            call.a.send_voice(now, u64::from(index) * 480, &voice)?;
            out.processing += clock.elapsed();
            out.voice_sent += 1;
        }
        let video_at = begin + Duration::from_secs(sizes.len() as u64) / FPS;
        if video_at < end && video_at <= now {
            let index = u32::try_from(sizes.len())?;
            let bps = (call.a.target_bps() * VIDEO_SHARE).min(scenario.video_max_mbps * 1e6);
            let len = frame_len(bps, index);
            let frame = media::wrap(codec, index == 0, &media::body(index, len));
            let clock = Instant::now();
            call.a.send_video(now, u64::from(index) * 1500, &frame)?;
            out.processing += clock.elapsed();
            sizes.push(len);
        }
        if scenario.with_file && now < end {
            let clock = Instant::now();
            while call.a.send_file(now, &message)? {}
            out.processing += clock.elapsed();
        }

        let clock = Instant::now();
        let received = call.step(now)?;
        out.processing += clock.elapsed();
        for action in received {
            match action {
                Action::Voice(data) => {
                    if let Some(index) = media::voice_index(&data) {
                        out.voice.push(now.duration_since(begin + VOICE_EVERY * index));
                    }
                }
                Action::Video(data) => {
                    if let Some(index) = media::video_index(&data, &sizes, seen_video) {
                        seen_video = index + 1;
                        let sent = begin + Duration::from_secs(index as u64) / FPS;
                        out.video.push(now.duration_since(sent));
                        out.longest_freeze = out.longest_freeze.max(now.duration_since(last_frame));
                        last_frame = now;
                    }
                }
                Action::File(data) => out.file_bytes += data.len(),
                _ => {}
            }
        }
        if now >= begin + Duration::from_secs(out.target.len() as u64 + 1) {
            out.target.push(call.a.target_bps() / 1e6);
        }
        out.wakeups += 1;
        let mut next = call.next(now);
        for at in [voice_at, video_at] {
            if at > now {
                next = next.min(at);
            }
        }
        now = next;
    }
    out.video_sent = sizes.len();
    out.wire_bytes = call.to_b.sent_bytes;
    Ok(out)
}

/// O primeiro quadro é cinco vezes maior, como um quadro completo.
fn frame_len(bps: f64, index: u32) -> usize {
    let len = bps / 8.0 / f64::from(FPS) * if index == 0 { 5.0 } else { 1.0 };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let len = len.max(200.0) as usize;
    len
}
