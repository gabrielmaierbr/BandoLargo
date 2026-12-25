//! Quanto cabe na conexão até uma pessoa.
//!
//! O motor de rede mede a banda pelo atraso dos pacotes. Uma pausa curta, comum no Wi-Fi, parece
//! falta de banda para ele, e a estimativa cai a uma fração do que cabe, para voltar só muitos
//! segundos depois. Aqui, a cada queda, um eco diz se a conexão está mesmo cheia: com a fila
//! vazia, volta a valer o que já estava provado.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use str0m::Rtc;
use str0m::bwe::Bitrate;

/// Palpite inicial, até a primeira medida, em bits por segundo.
pub const START_BPS: u32 = 8_000_000;
/// O resto da banda fica para voz e retransmissões, em porcentagem.
const VIDEO_SHARE: u64 = 80;
/// Abaixo disto a imagem não presta. Melhor atrasar.
const MIN_VIDEO_BPS: u32 = 300_000;
/// Intervalo para tentar de novo quando a banda medida é menor que a desejada.
const PROBE_EVERY: Duration = Duration::from_secs(3);
/// O que fica acima desta parte do provado não conta como queda.
const FELL: f64 = 0.9;
/// Espera na fila que ainda é variação normal.
const CLEAR: Duration = Duration::from_millis(25);
/// Sem perguntas repetidas mais perto que isto.
const ASK_EVERY: Duration = Duration::from_millis(80);
/// Enquanto a resposta não chega, a imagem continua como estava, por no máximo este tempo.
const DOUBT: Duration = Duration::from_millis(400);
const MOST_DOUBT: Duration = Duration::from_millis(900);
/// Com pouca fila no caminho, a falta de banda aparece como perda, e não como espera.
const TOO_LOST: f32 = 0.03;
/// Uma taxa está provada depois de valer por este tempo com a fila vazia.
const PROVEN: Duration = Duration::from_secs(4);
/// Voltar ao provado mais vezes que isto neste tempo quer dizer que ele não cabe mais.
const MOST_RETURNS: usize = 6;
const RETURNS: Duration = Duration::from_secs(15);
const SAME: Duration = Duration::from_millis(1200);

#[derive(Debug)]
pub struct Band {
    /// Última estimativa do motor.
    estimate: Option<f64>,
    /// Banda que as minhas imagens precisam. Zero quando a pessoa não está assistindo.
    needed: u32,
    probed: Instant,
    /// O pedido foi reduzido e sobe na próxima volta.
    lowered: bool,
    /// Menor eco visto, com a conexão livre.
    floor: Option<Duration>,
    /// A maior taxa que já coube sem encher a fila, e a que está sendo provada.
    proven: Option<f64>,
    proving: Option<(f64, Instant)>,
    /// Desde quando a estimativa está abaixo do provado.
    fell: Option<Instant>,
    asked: Option<Instant>,
    /// Os pacotes estão se perdendo mais do que uma rede sem fio explica.
    is_losing: bool,
    /// Quando o provado voltou a valer.
    returns: VecDeque<Instant>,
}

/// Tempo de alguns ecos, em conexões longas.
fn doubt(floor: Duration) -> Duration {
    (floor * 3).clamp(DOUBT, MOST_DOUBT)
}

impl Band {
    pub const fn new(now: Instant) -> Self {
        Self {
            estimate: None,
            needed: 0,
            probed: now,
            lowered: false,
            floor: None,
            proven: None,
            proving: None,
            fell: None,
            asked: None,
            is_losing: false,
            returns: VecDeque::new(),
        }
    }

    /// O que vale a pena provar: mais que o necessário não faz diferença.
    fn useful(&self, estimate: f64) -> f64 {
        estimate.min(f64::from(self.needed))
    }

    /// O motor mudou a estimativa. Verdadeiro pede um eco agora.
    pub fn estimated(&mut self, estimate: f64, now: Instant) -> bool {
        self.estimate = Some(estimate);
        if self.needed == 0 {
            return false;
        }
        let useful = self.useful(estimate);
        let has_fallen = self.proven.is_some_and(|proven| useful < self.useful(proven) * FELL);
        if !has_fallen {
            self.fell = None;
        } else if self.fell.is_none() {
            self.fell = Some(now);
        }
        // O que caiu recomeça a ser provado de onde está.
        if self.proving.is_none_or(|(rate, _)| useful < rate * FELL) {
            self.proving = Some((useful, now));
        }
        self.asks(now)
    }

    /// Parte dos pacotes que se perdeu há pouco, de 0 a 1.
    pub fn lost(&mut self, part: f32) {
        self.is_losing = part > TOO_LOST;
        if self.is_losing {
            self.proving = None;
            if self.fell.is_some() {
                self.give_up();
            }
        }
    }

    fn asks(&mut self, now: Instant) -> bool {
        let is_early = self.asked.is_some_and(|at| now.duration_since(at) < ASK_EVERY);
        let asks = self.fell.is_some() && !is_early;
        if asks {
            self.asked = Some(now);
        }
        asks
    }

    /// Verdadeiro pede outro eco. Chamar várias vezes por segundo.
    pub fn wants_echo(&mut self, now: Instant) -> bool {
        self.asks(now)
    }

    /// Quando perguntar de novo, enquanto houver dúvida.
    pub fn next_echo(&self) -> Option<Instant> {
        self.fell.and(self.asked).map(|at| at + ASK_EVERY)
    }

    /// Um eco voltou.
    pub fn heard(&mut self, echo: Duration, now: Instant, rtc: &mut Rtc) {
        // Sobe um pouco com o tempo, para o caso de o caminho ter mudado.
        let floor = self.floor.map_or(echo, |floor| (floor + floor / 1000).min(echo));
        self.floor = Some(floor);
        let Some(estimate) = self.estimate.filter(|_| self.needed > 0) else { return };
        if self.is_losing || echo > floor + CLEAR.max(floor / 4) {
            // A fila está enchendo: nada fica provado agora.
            self.proving = None;
            let is_late = |since| now.duration_since(since) > doubt(floor);
            if self.fell.is_some_and(|since| self.is_losing || is_late(since)) {
                self.give_up();
            }
            return;
        }
        let useful = self.useful(estimate);
        let (rate, since) = *self.proving.get_or_insert((useful, now));
        if self.fell.is_none() && now.duration_since(since) >= PROVEN {
            self.proving = Some((useful, now));
            self.proven = Some(self.proven.map_or(rate, |proven| proven.max(rate)));
        }
        let (Some(proven), Some(fell)) = (self.proven, self.fell) else { return };
        // Um eco de antes da queda não diz nada sobre ela.
        if now.duration_since(fell) < echo {
            return;
        }
        while self.returns.front().is_some_and(|at| now.duration_since(*at) > RETURNS) {
            self.returns.pop_front();
        }
        // Depois de uma pausa, o motor ainda cai algumas vezes: é tudo uma volta só.
        let is_same = self.returns.back().is_some_and(|at| now.duration_since(*at) < SAME);
        if !is_same && self.returns.len() >= MOST_RETURNS {
            return self.give_up();
        }
        if !is_same {
            self.returns.push_back(now);
        }
        rtc.bwe().reset(Bitrate::from(proven));
        self.estimate = Some(proven);
        self.fell = None;
        // O pedido é refeito, porque a medida recomeçou.
        self.lowered = true;
    }

    /// A queda é de verdade: vale a estimativa, e o que couber agora será provado de novo.
    fn give_up(&mut self) {
        (self.proven, self.proving, self.fell) = (None, None, None);
        self.returns.clear();
    }

    /// Diz quanto as minhas imagens precisam, em bits por segundo. Com zero, nada é sondado.
    pub fn need(&mut self, bitrate: u32, now: Instant, rtc: &mut Rtc) {
        let needed = u32::try_from(u64::from(bitrate) * 100 / VIDEO_SHARE).unwrap_or(u32::MAX);
        let is_short = self.estimate.is_some_and(|estimate| estimate < f64::from(needed));
        let full = Bitrate::from(f64::from(needed));
        // Só um pedido maior que o anterior faz a conexão procurar mais banda. O menor precisa
        // ser visto antes, em outra volta. Sem isto, ela não sobe mais depois de uma queda.
        if self.needed != needed || self.lowered {
            rtc.bwe().set_bitrate(Bitrate::ZERO, full);
            (self.needed, self.lowered) = (needed, false);
        } else if is_short && now.duration_since(self.probed) > PROBE_EVERY {
            rtc.bwe().set_bitrate(Bitrate::ZERO, full * 0.5);
            (self.probed, self.lowered) = (now, true);
        }
    }

    /// Quanto do que as imagens pedem cabe nesta conexão.
    pub fn limit(&self, bitrate: u32, now: Instant) -> u32 {
        let estimate = self.estimate.unwrap_or_else(|| f64::from(START_BPS));
        let doubt = doubt(self.floor.unwrap_or_default());
        let is_doubtful = self.fell.is_some_and(|since| now.duration_since(since) < doubt);
        let estimate =
            if is_doubtful { estimate.max(self.proven.unwrap_or(0.0)) } else { estimate };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let share = u32::try_from(estimate as u64 * VIDEO_SHARE / 100).unwrap_or(u32::MAX);
        share.clamp(MIN_VIDEO_BPS.min(bitrate), bitrate)
    }
}

#[cfg(test)]
mod tests {
    //! Dois motores de rede de verdade ligados por uma conexão simulada, em tempo acelerado.

    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    use std::net::SocketAddr;

    use str0m::bwe::BweKind;
    use str0m::change::{SdpAnswer, SdpOffer};
    use str0m::format::Codec;
    use str0m::media::{Direction, Frequency, MediaKind, MediaTime, Mid};
    use str0m::net::{Protocol, Receive};
    use str0m::{Candidate, Event, Input, Output};

    use super::*;

    /// O que a imagem pede, em bits por segundo.
    const TARGET: u32 = 5_900_000;

    #[derive(Clone, Copy)]
    struct Net {
        /// Bits por segundo, e quanto passa a ser depois de um minuto.
        capacity: [f64; 2],
        /// Fila do roteador, em segundos. O que passa disto se perde.
        queue: f64,
        /// Pausas do Wi-Fi: quanto duram e o intervalo médio entre elas, em segundos.
        pause: (f64, f64),
        /// A tela alterna entre parada e em movimento.
        rests: bool,
        /// Parte dos pacotes que se perde ao acaso.
        loss: f64,
    }

    const FAST: Net =
        Net { capacity: [50e6; 2], queue: 0.25, pause: (0.0, 1e9), rests: false, loss: 0.0 };

    /// Sorteio que se repete igual a cada vez.
    struct Luck(u64);

    impl Luck {
        #[allow(clippy::cast_precision_loss)]
        fn part(&mut self) -> f64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as f64 / (1_u64 << 53) as f64
        }

        fn around(&mut self, mean: f64) -> f64 {
            -mean * (1.0 - self.part()).ln()
        }
    }

    struct Way {
        free: f64,
        last: f64,
        paused_until: f64,
        next_pause: f64,
    }

    impl Way {
        /// Quando este pacote chega. `None` se não couber na fila.
        fn carry(&mut self, net: Net, luck: &mut Luck, now: f64, bytes: usize) -> Option<f64> {
            const DELAY: f64 = 0.043;
            let start = self.free.max(now);
            if start - now > net.queue || (net.loss > 0.0 && luck.part() < net.loss) {
                return None;
            }
            if now >= self.next_pause {
                self.paused_until = now + net.pause.0;
                self.next_pause = now + net.pause.1 * (0.5 + luck.part());
            }
            #[allow(clippy::cast_precision_loss)]
            let bits = (bytes + 40) as f64 * 8.0;
            self.free = start + bits / net.capacity[usize::from(now > 60.0)];
            let at = self.free.max(self.paused_until) + DELAY + luck.around(0.002);
            self.last = self.last.max(at);
            Some(self.last)
        }
    }

    #[derive(Debug, Default)]
    struct Seen {
        /// Parte do tempo com menos de 85% da taxa pedida.
        poor: f64,
        /// Menor parte da taxa pedida.
        worst: f64,
        /// Espera na fila que quase nunca é passada, em segundos.
        wait: f64,
        lost: f64,
    }

    /// Quando chega, ordem, para quem e o quê.
    type Flying = (u64, u64, usize, Vec<u8>);

    struct Lab {
        start: Instant,
        net: Net,
        luck: Luck,
        ways: [Way; 2],
        flying: BinaryHeap<Reverse<Flying>>,
        count: u64,
        sent: f64,
        lost: f64,
    }

    impl Lab {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        fn send(&mut self, from: usize, now: f64, data: Vec<u8>) {
            let arrives = self.ways[from].carry(self.net, &mut self.luck, now, data.len());
            if from == 0 {
                self.sent += 1.0;
                self.lost += f64::from(u8::from(arrives.is_none()));
            }
            if let Some(at) = arrives {
                self.count += 1;
                self.flying.push(Reverse(((at * 1e9) as u64, self.count, 1 - from, data)));
            }
        }

        /// Esvazia a saída de um motor. Devolve quando ele quer voltar.
        fn drain(&mut self, who: usize, rtc: &mut Rtc, band: &mut Band, now: f64) -> f64 {
            loop {
                match rtc.poll_output().unwrap() {
                    Output::Timeout(at) => return at.duration_since(self.start).as_secs_f64(),
                    Output::Transmit(packet) => self.send(who, now, packet.contents.to_vec()),
                    Output::Event(event) if who == 0 => match event {
                        Event::EgressBitrateEstimate(BweKind::Twcc { estimate, .. }) => {
                            band.estimated(estimate.as_f64(), self.at(now));
                        }
                        Event::PeerStats(stats) => {
                            band.lost(stats.egress_loss_fraction.unwrap_or(0.0));
                        }
                        _ => {}
                    },
                    Output::Event(_) => {}
                }
            }
        }

        fn at(&self, now: f64) -> Instant {
            self.start + Duration::from_secs_f64(now)
        }
    }

    fn connect(start: Instant, places: [SocketAddr; 2]) -> ([Rtc; 2], Mid) {
        let mut both = places.map(|place| {
            let mut rtc = Rtc::builder()
                .clear_codecs()
                .enable_opus(true, false)
                .enable_h264(true)
                .enable_bwe(Some(Bitrate::from(f64::from(START_BPS))))
                .set_stats_interval(Some(Duration::from_millis(500)))
                .build(start);
            rtc.add_local_candidate(Candidate::host(place, "udp").unwrap());
            rtc
        });
        let [a, b] = &mut both;
        let mut changes = a.sdp_api();
        let video = changes.add_media(MediaKind::Video, Direction::SendRecv, None, None, None);
        let (offer, waiting) = changes.apply().unwrap();
        let offer = SdpOffer::from_sdp_string(&offer.to_sdp_string()).unwrap();
        let answer = b.sdp_api().accept_offer(offer).unwrap().to_sdp_string();
        a.sdp_api().accept_answer(waiting, SdpAnswer::from_sdp_string(&answer).unwrap()).unwrap();
        (both, video)
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn show(rtc: &mut Rtc, video: Mid, now: (Instant, f64), bytes: f64) {
        show_kind(rtc, video, now, bytes, 0x41);
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn show_kind(rtc: &mut Rtc, video: Mid, now: (Instant, f64), bytes: f64, kind: u8) {
        let Some(writer) = rtc.writer(video) else { return };
        let is_h264 = |params: &&str0m::format::PayloadParams| params.spec().codec == Codec::H264;
        let Some(pt) = writer.payload_params().find(is_h264).map(|params| params.pt()) else {
            return;
        };
        let mut data = vec![0, 0, 0, 1, kind];
        data.resize(5 + bytes.max(120.0) as usize, 0xAB);
        let time = MediaTime::new((now.1 * 90_000.0) as u64, Frequency::NINETY_KHZ);
        let _ = writer.write(pt, now.0, time, data);
    }

    /// Dois minutos de transmissão. As medidas começam depois dos primeiros dez segundos.
    fn watch(net: Net, seed: u64) -> Seen {
        let start = Instant::now();
        let places = ["1.1.1.1:1000", "2.2.2.2:2000"].map(|place| place.parse().unwrap());
        let (mut both, video) = connect(start, places);
        let mut luck = Luck(0x9E37_79B9_7F4A_7C15 ^ (seed << 40));
        let ways = [(); 2].map(|()| {
            let next_pause = luck.around(net.pause.1);
            Way { free: 0.0, last: 0.0, paused_until: 0.0, next_pause }
        });
        let flying = BinaryHeap::new();
        let mut lab = Lab { start, net, luck, ways, flying, count: 0, sent: 0.0, lost: 0.0 };
        let mut band = Band::new(start);
        let (mut frame, mut tick, mut now) = (0.0, 0.0, 0.0_f64);
        let mut echoes: Vec<(f64, f64, bool)> = Vec::new();
        let (mut rate, mut poor, mut worst) = (f64::from(TARGET), Vec::new(), 1.0_f64);
        let mut waits = Vec::new();
        while now < 120.0 {
            let [a, b] = &mut both;
            let wakes = [lab.drain(0, a, &mut band, now), lab.drain(1, b, &mut band, now)];
            #[allow(clippy::cast_precision_loss)]
            let arrives = lab.flying.peek().map_or(f64::MAX, |it| it.0.0 as f64 / 1e9);
            let echo = echoes.iter().map(|echo| echo.0).fold(f64::MAX, f64::min);
            let next = [wakes[0], wakes[1], arrives, echo, frame, tick];
            now = next.into_iter().fold(f64::MAX, f64::min).max(now + 0.000_05);
            let at = lab.at(now);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let nanos = (now * 1e9) as u64;
            while lab.flying.peek().is_some_and(|it| it.0.0 <= nanos) {
                let Some(Reverse((_, _, to, data))) = lab.flying.pop() else { break };
                let (source, destination) = (places[1 - to], places[to]);
                let contents = data.as_slice().try_into().unwrap();
                let packet = Receive { proto: Protocol::Udp, source, destination, contents };
                let _ = both[to].handle_input(Input::Receive(at, packet));
                lab.drain(to, &mut both[to], &mut band, now);
            }
            for (rtc, wake) in both.iter_mut().zip(wakes) {
                if wake <= now {
                    rtc.handle_input(Input::Timeout(at)).unwrap();
                }
            }
            let is_usual = now >= tick;
            if band.wants_echo(at) || is_usual {
                // Um aviso pequeno, que espera nas mesmas filas.
                let there = lab.ways[0].carry(net, &mut lab.luck, now, 60);
                let back = there.and_then(|at| lab.ways[1].carry(net, &mut lab.luck, at, 60));
                echoes.extend(back.map(|back| (back, now, is_usual)));
            }
            echoes.retain(|(back, sent, is_usual)| {
                if *back <= now {
                    band.heard(Duration::from_secs_f64(now - sent), at, &mut both[0]);
                    waits.extend((*is_usual && now > 10.0).then_some(now - sent - 0.086));
                }
                *back > now
            });
            let limit = f64::from(band.limit(TARGET, at));
            if (limit - rate).abs() > rate * 0.05 {
                rate = limit;
            }
            if now >= frame {
                frame += 1.0 / 60.0;
                let is_resting = net.rests && (now / 7.0) % 2.0 < 1.0;
                let motion = if is_resting { 0.04 } else { 0.75 + 0.25 * (now * 0.7).sin() };
                let bytes = rate * motion / 480.0 * (0.7 + lab.luck.around(0.3));
                show(&mut both[0], video, (at, now), bytes);
            }
            if is_usual {
                tick += 0.5;
                band.need(TARGET, at, &mut both[0]);
                if now > 10.0 {
                    let part = limit / f64::from(TARGET);
                    poor.push(part < 0.85);
                    worst = worst.min(part);
                }
            }
        }
        waits.sort_by(f64::total_cmp);
        #[allow(clippy::cast_precision_loss)]
        let poor = poor.iter().filter(|it| **it).count() as f64 / poor.len() as f64;
        let wait = waits[waits.len() * 95 / 100];
        Seen { poor, worst, wait, lost: lab.lost / lab.sent }
    }

    /// Alguém passa a assistir a uma tela que já estava no ar. Uma imagem completa tem `whole` bytes.
    /// As duas pontas seguem as regras do programa: quem envia repete a imagem parada de tempos em
    /// tempos, e quem espera pede de novo. Devolve quando ela aparece.
    fn arrive(net: Net, seed: u64, whole: f64, is_still: bool) -> Option<f64> {
        const BEATS: [f64; 4] = [0.1, 0.25, 0.5, 1.0];
        let (mut beat, mut beats) = (f64::MAX, 0);
        let start = Instant::now();
        let places = ["1.1.1.1:1000", "2.2.2.2:2000"].map(|place| place.parse().unwrap());
        let (mut both, video) = connect(start, places);
        let mut luck = Luck(0x9E37_79B9_7F4A_7C15 ^ (seed << 40) ^ seed);
        let ways = [(); 2].map(|()| Way {
            free: 0.0,
            last: 0.0,
            paused_until: 0.0,
            next_pause: luck.around(net.pause.1),
        });
        let flying = BinaryHeap::new();
        let mut lab = Lab { start, net, luck, ways, flying, count: 0, sent: 0.0, lost: 0.0 };
        let mut band = Band::new(start);
        let (mut frame, mut tick, mut now) = (1.0, 0.0, 0.0_f64);
        // O pedido chega junto com o aviso de que esta pessoa assiste.
        let (mut wanted, mut last_whole, mut asked, mut again) = (true, -9.0, -9.0, 2.5);
        let mut lost = true;
        while now < 21.0 {
            let mut seen = Vec::new();
            let mut wakes = [0.0; 2];
            for who in 0..2 {
                wakes[who] = loop {
                    match both[who].poll_output().unwrap() {
                        Output::Timeout(at) => break at.duration_since(start).as_secs_f64(),
                        Output::Transmit(packet) => lab.send(who, now, packet.contents.to_vec()),
                        Output::Event(Event::KeyframeRequest(_)) => {
                            wanted = true;
                        }
                        Output::Event(Event::EgressBitrateEstimate(BweKind::Twcc {
                            estimate,
                            ..
                        })) if who == 0 => {
                            band.estimated(estimate.as_f64(), lab.at(now));
                        }
                        Output::Event(Event::MediaData(media)) if who == 1 => seen.push(media),
                        Output::Event(_) => {}
                    }
                };
            }
            for media in seen {
                let is_whole = media.data.get(4) == Some(&0x65);
                lost = !is_whole && (lost || !media.contiguous);
                if !lost {
                    return Some(now - 1.0);
                }
                if now - asked > 0.3 {
                    asked = now;
                    if let Some(mut writer) = both[1].writer(video) {
                        use str0m::media::KeyframeRequestKind;
                        let _ = writer.request_keyframe(None, KeyframeRequestKind::Pli);
                    }
                }
            }
            #[allow(clippy::cast_precision_loss)]
            let arrives = lab.flying.peek().map_or(f64::MAX, |it| it.0.0 as f64 / 1e9);
            let next = [wakes[0], wakes[1], arrives, frame, tick, again];
            now = next.into_iter().fold(f64::MAX, f64::min).max(now + 0.000_05);
            let at = lab.at(now);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let nanos = (now * 1e9) as u64;
            while lab.flying.peek().is_some_and(|it| it.0.0 <= nanos) {
                let Some(Reverse((_, _, to, data))) = lab.flying.pop() else { break };
                let (source, destination) = (places[1 - to], places[to]);
                let contents = data.as_slice().try_into().unwrap();
                let packet = Receive { proto: Protocol::Udp, source, destination, contents };
                let _ = both[to].handle_input(Input::Receive(at, packet));
                if to == 0 {
                    break;
                }
            }
            for (rtc, wake) in both.iter_mut().zip(wakes) {
                if wake <= now {
                    rtc.handle_input(Input::Timeout(at)).unwrap();
                }
            }
            if now >= again {
                // Pelo canal de avisos, que não perde nada.
                (again, wanted) = (now + 1.5, true);
            }
            if now >= tick {
                tick += 0.1;
                band.need(TARGET, at, &mut both[0]);
            }
            if now >= frame {
                frame += 1.0 / 60.0;
                let rate = f64::from(band.limit(TARGET, at));
                if wanted && now - last_whole >= 1.0 {
                    (wanted, last_whole, beats, beat) = (false, now, 0, now + BEATS[0]);
                    show_kind(&mut both[0], video, (at, now), whole, 0x65);
                } else if !is_still {
                    show(&mut both[0], video, (at, now), rate / 480.0);
                } else if now >= beat {
                    beats = (beats + 1).min(BEATS.len() - 1);
                    beat = now + BEATS[beats];
                    show(&mut both[0], video, (at, now), 200.0);
                }
            }
        }
        None
    }

    /// Parada ou em movimento, a primeira imagem sempre aparece, mesmo com pacotes se perdendo.
    #[test]
    fn the_first_picture_always_arrives() {
        for (name, net, most) in [
            ("limpa", FAST, 0.5),
            ("1% de perda", Net { loss: 0.01, ..FAST }, 3.0),
            ("3% de perda", Net { loss: 0.03, ..FAST }, 7.0),
            ("10 Mbps e 1%", Net { capacity: [10e6; 2], loss: 0.01, ..FAST }, 3.0),
            ("10 Mbps, fila curta", Net { capacity: [10e6; 2], queue: 0.05, ..FAST }, 3.0),
        ] {
            for whole in [60_000.0, 190_000.0] {
                for is_still in [false, true] {
                    let all = (1..=8).map(|seed| arrive(net, seed, whole, is_still));
                    let all: Vec<_> = all.map(|at| at.unwrap_or(f64::MAX)).collect();
                    let slowest = all.iter().copied().fold(0.0, f64::max);
                    println!("{name}, {whole} bytes, parada {is_still}: {all:.1?}");
                    assert!(slowest < most, "{name}: {all:?}");
                }
            }
        }
    }

    /// Há banda de sobra, e o Wi-Fi para por um décimo de segundo de vez em quando.
    #[test]
    fn short_pauses_do_not_lower_the_picture() {
        for rests in [false, true] {
            for seed in 0..3 {
                let seen = watch(Net { pause: (0.1, 5.0), rests, ..FAST }, seed);
                println!("pausas, parada {rests}: {seen:?}");
                assert!(seen.poor < 0.05, "{seen:?}");
            }
        }
    }

    /// Wi-Fi longe do roteador, com fila comprida: a imagem cede, e a voz espera pouco. Nas pausas
    /// dele, ela só espera a própria pausa.
    #[test]
    fn a_poor_wireless_network_spares_the_voice() {
        let long = Net { queue: 1.0, ..FAST };
        for (name, net, most) in [
            ("cai para 4 Mbps", Net { capacity: [50e6, 4e6], ..long }, 0.3),
            ("cai para 2 Mbps", Net { capacity: [50e6, 2e6], ..long }, 0.2),
            ("pausas em 8 Mbps", Net { capacity: [8e6; 2], pause: (0.15, 3.0), ..long }, 0.15),
        ] {
            let seen = watch(net, 0);
            println!("{name}: {seen:?}");
            assert!(seen.wait < most && seen.lost < 0.01, "{name}: {seen:?}");
        }
    }

    /// A banda acaba de verdade no meio. A imagem cede, e a voz não espera nem se perde.
    #[test]
    fn real_shortage_is_respected() {
        for queue in [0.25, 0.03] {
            for rests in [false, true] {
                let net = Net { capacity: [50e6, 3e6], queue, rests, ..FAST };
                let seen = watch(net, 0);
                println!("falta de banda, fila {queue}, parada {rests}: {seen:?}");
                assert!(seen.poor > 0.4 && seen.worst < 0.6, "{seen:?}");
                assert!(seen.wait < 0.16 && seen.lost < 0.03, "{seen:?}");
            }
        }
    }
}
