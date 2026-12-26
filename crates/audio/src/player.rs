//! Reprodução das vozes recebidas, com folga contra a variação da rede.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use rtrb::Consumer;

use crate::block::{Block, samples_to_nanos};
use crate::microphone::soften;

/// Quadros acumulados além da folga antes de descartar os mais velhos.
const MAX_EXCESS: usize = 3;

/// Até onde a folga cresce em uma rede que oscila, em quadros.
const MOST_MARGIN: usize = 12;
/// Sem faltar som por este tempo, a folga diminui um quadro.
const CALM: u64 = 20_000_000_000;
/// Entre dois quadros captados, mais que isto é uma pausa de quem fala, e não atraso.
const PAUSE: u64 = 60_000_000;
const EACH: u64 = 10_000_000;

/// Medidas da saída de voz.
#[derive(Debug, Default)]
pub(crate) struct Counters {
    /// Da captação à reprodução, em nanossegundos.
    pub latency: AtomicU64,
    pub underruns: AtomicU32,
    pub dropped: AtomicU32,
}

/// O maior volume que se pode escolher, em porcentagem.
pub const MAX_VOLUME: u16 = 250;
/// Reforço a cada 100% acima de 100%, em decibéis.
const BOOST: f32 = 12.0;

/// Volume de 0 a 1, ou mais para reforçar. Clonar compartilha o mesmo valor.
#[derive(Debug, Clone)]
pub struct Volume(Arc<AtomicU32>);

impl Default for Volume {
    fn default() -> Self {
        Self(Arc::new(AtomicU32::new(1.0_f32.to_bits())))
    }
}

impl Volume {
    pub fn set(&self, volume: f32) {
        self.0.store(volume.clamp(0.0, 8.0).to_bits(), Ordering::Relaxed);
    }

    /// De 0 a [`MAX_VOLUME`]. Até 100 é proporcional. Acima, cada passo reforça o mesmo tanto ao ouvido.
    pub fn set_percent(&self, percent: u16) {
        let part = f32::from(percent.min(MAX_VOLUME)) / 100.0;
        self.set(if part <= 1.0 { part } else { 10.0_f32.powf((part - 1.0) * BOOST / 20.0) });
    }

    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
}

/// Voz de uma pessoa, ou o som da tela dela.
pub(crate) struct Player {
    blocks: Consumer<Block>,
    counters: Arc<Counters>,
    current: Block,
    position: usize,
    /// Quadros esperados antes de começar ou recomeçar. Cresce quando a rede atrasa mais do que eles
    /// cobrem, e volta ao de sempre, `least`, quando ela sossega.
    margin: usize,
    least: usize,
    most: usize,
    /// Quando faltou som, até chegar o próximo.
    dry: Option<u64>,
    /// A última vez em que a folga mudou, ou faltou som.
    changed: u64,
    /// Quantos a mais podem esperar.
    excess: usize,
    playing: bool,
    /// Amostras seguidas do mesmo instante, uma por lado.
    channels: usize,
    volume: Volume,
}

impl Player {
    pub fn new(blocks: Consumer<Block>, counters: Arc<Counters>, margin: usize) -> Self {
        Self {
            blocks,
            counters,
            current: Block::empty(),
            position: 0,
            margin,
            least: margin,
            most: MOST_MARGIN.max(margin),
            dry: None,
            changed: 0,
            excess: MAX_EXCESS,
            playing: false,
            channels: 1,
            volume: Volume::default(),
        }
    }

    /// Voz com volume próprio.
    pub fn with_volume(self, volume: Volume) -> Self {
        Self { volume, ..self }
    }

    /// Som da tela, com os dois lados e volume próprio.
    pub fn stereo(self, volume: Volume) -> Self {
        Self { channels: 2, volume, ..self }
    }

    /// Música: já está toda aqui, e quem a manda não passa do que cabe.
    pub fn patient(self) -> Self {
        Self { excess: usize::MAX / 2, most: self.margin, ..self }
    }

    /// A pessoa saiu e tudo que ela disse já tocou.
    fn is_over(&self) -> bool {
        self.blocks.is_abandoned() && self.blocks.is_empty() && self.position == self.current.len
    }

    /// Soma à saída. `plays_at` é o instante em que a primeira amostra sai no fone.
    fn mix(&mut self, output: &mut [f32], channels: usize, plays_at: u64, audible: bool) {
        self.adapt(plays_at);
        while self.blocks.slots() > self.margin + self.excess {
            let _ = self.blocks.pop();
            self.counters.dropped.fetch_add(1, Ordering::Relaxed);
        }
        let volume = self.volume.get();
        for (index, frame) in output.chunks_exact_mut(channels).enumerate() {
            let [left, right] = self.next(plays_at + samples_to_nanos(index));
            if !audible {
                continue;
            }
            if let [only] = frame {
                *only += (left + right) / 2.0 * volume;
                continue;
            }
            // Em aparelhos com mais caixas, o par da frente se repete nas outras.
            for (side, slot) in frame.iter_mut().enumerate() {
                *slot += if side % 2 == 0 { left } else { right } * volume;
            }
        }
    }

    /// Acerta a folga pelo que a rede fez.
    fn adapt(&mut self, now: u64) {
        if let Some(since) = self.dry
            && let Ok(block) = self.blocks.peek()
        {
            self.dry = None;
            // O que chegou continua de onde parou: não foi uma pausa, foi a rede.
            let is_late = block.captured_at.saturating_sub(self.current.captured_at) < PAUSE;
            if is_late {
                let missed = usize::try_from(now.saturating_sub(since) / EACH).unwrap_or(0) + 1;
                self.margin = (self.margin + missed).min(self.most);
                self.changed = now;
            }
        }
        if self.margin > self.least && now.saturating_sub(self.changed) > CALM {
            self.margin -= 1;
            self.changed = now;
        }
    }

    fn next(&mut self, plays_at: u64) -> [f32; 2] {
        if self.position == self.current.len {
            if !self.playing && self.blocks.slots() <= self.margin {
                return [0.0; 2];
            }
            let Ok(block) = self.blocks.pop() else {
                self.playing = false;
                self.dry = Some(plays_at);
                self.counters.underruns.fetch_add(1, Ordering::Relaxed);
                return [0.0; 2];
            };
            self.playing = true;
            let latency = plays_at.saturating_sub(block.captured_at);
            self.counters.latency.store(latency, Ordering::Relaxed);
            self.current = block;
            self.position = 0;
        }
        let left = self.current.samples[self.position];
        let right = self.current.samples[self.position + self.channels - 1];
        self.position += self.channels;
        [left, right]
    }
}

/// Todas as vozes da sala.
#[derive(Default)]
pub(crate) struct Mixer {
    players: Vec<Player>,
    /// De tudo que vem da chamada.
    pub volume: Volume,
    /// O que sobra dela com o áudio total reduzido.
    pub kept: Volume,
}

impl Mixer {
    pub fn add(&mut self, player: Player) {
        self.players.push(player);
    }

    /// Com `audible` falso as vozes andam em silêncio, para voltarem no ponto certo.
    pub fn fill(&mut self, output: &mut [f32], channels: usize, plays_at: u64, audible: bool) {
        output.fill(0.0);
        for player in &mut self.players {
            player.mix(output, channels, plays_at, audible);
        }
        self.players.retain(|player| !player.is_over());
        let volume = self.volume.get() * self.kept.get();
        for sample in output {
            *sample = soften(*sample * volume);
        }
    }
}

#[cfg(test)]
mod tests {
    use rtrb::{Producer, RingBuffer};

    use super::*;

    fn block(captured_at: u64) -> Block {
        Block { captured_at, len: 480, samples: [0.5; crate::block::MAX_SAMPLES] }
    }

    fn voice(margin: usize) -> (Producer<Block>, Arc<Counters>, Player) {
        let (blocks, consumer) = RingBuffer::new(16);
        let counters = Arc::new(Counters::default());
        (blocks, counters.clone(), Player::new(consumer, counters, margin))
    }

    #[test]
    fn waits_for_margin_then_counts_latency_and_underrun() {
        let (mut blocks, counters, player) = voice(1);
        let mut mixer = Mixer { players: vec![player], ..Mixer::default() };
        let mut output = [1.0; 960];
        blocks.push(block(0)).unwrap();
        mixer.fill(&mut output, 2, 20_000_000, true);
        assert_eq!(output, [0.0; 960]);

        blocks.push(block(10_000_000)).unwrap();
        mixer.fill(&mut output, 2, 30_000_000, true);
        assert_eq!(output, [0.5; 960]);
        assert_eq!(counters.latency.load(Ordering::Relaxed), 30_000_000);

        mixer.fill(&mut output, 2, 40_000_000, true);
        mixer.fill(&mut output, 2, 50_000_000, true);
        assert_eq!(output, [0.0; 960]);
        assert_eq!(counters.underruns.load(Ordering::Relaxed), 1);
    }

    /// Fala por `seconds`, com cada quadro chegando `late(quadro)` ms depois do normal, em ordem. Devolve
    /// quantas vezes faltou som em cada segundo, e a folga em que terminou.
    fn talk(seconds: usize, adapts: bool, late: impl Fn(usize) -> u64) -> (Vec<u32>, usize) {
        let (blocks, consumer) = RingBuffer::new(64);
        let (mut blocks, counters) = (blocks, Arc::new(Counters::default()));
        let mut player = Player::new(consumer, counters.clone(), 2);
        if !adapts {
            player.most = player.margin;
        }
        let (mut sent, mut arrives, mut each) = (0, 0, Vec::new());
        for turn in 0..seconds * 100 {
            let now = turn as u64 * EACH;
            loop {
                let at = (sent as u64 * EACH + late(sent) * 1_000_000).max(arrives);
                if at > now {
                    break;
                }
                arrives = at;
                let _ = blocks.push(block(sent as u64 * EACH));
                sent += 1;
            }
            player.mix(&mut [0.0; 480], 1, now, true);
            if turn % 100 == 99 {
                let before: u32 = each.iter().sum();
                each.push(counters.underruns.load(Ordering::Relaxed) - before);
            }
        }
        (each, player.margin)
    }

    /// Picos de 43 a 84 ms, como os medidos entre a Europa e o Brasil.
    #[test]
    fn a_shaky_network_cuts_once_and_a_calm_one_costs_nothing() {
        let shaky =
            |frame: usize| if frame % 150 < 3 { 43 + (frame / 150 % 5) as u64 * 10 } else { 0 };
        let cuts = |(each, _): &(Vec<u32>, usize)| each[10..].iter().sum::<u32>();
        let (fixed, adapts) = (talk(60, false, shaky), talk(60, true, shaky));
        println!("sem se adaptar, {} faltas; adaptando, {}", cuts(&fixed), cuts(&adapts));
        assert!(cuts(&fixed) > 20 && cuts(&adapts) <= 2, "{fixed:?} {adapts:?}");
        assert!((6..=MOST_MARGIN).contains(&adapts.1));
        // Uma rede boa continua com o atraso de sempre.
        assert_eq!(talk(30, true, |_| 0), (vec![0; 30], 2));
        // Depois do pior, volta.
        let once = |frame: usize| if (500..505).contains(&frame) { 80 } else { 0 };
        assert!(talk(8, true, once).1 > 6);
        assert_eq!(talk(400, true, once).1, 2);
    }

    #[test]
    fn a_pause_in_speech_is_not_a_bad_network() {
        let (mut blocks, _, mut player) = voice(2);
        let mut now = 0;
        for start in [0, 100, 200_u64] {
            for frame in start..start + 10 {
                blocks.push(block(frame * EACH)).unwrap();
                player.mix(&mut [0.0; 480], 1, now, true);
                now += EACH;
            }
            for _ in 0..90 {
                player.mix(&mut [0.0; 480], 1, now, true);
                now += EACH;
            }
        }
        assert_eq!(player.margin, 2);
    }

    #[test]
    fn screen_sound_keeps_sides_and_volume() {
        let (mut blocks, _, player) = voice(0);
        let volume = Volume::default();
        volume.set(0.5);
        let mut stereo = Block { len: 960, ..block(0) };
        for pair in stereo.samples.chunks_mut(2) {
            pair.copy_from_slice(&[0.8, 0.2]);
        }
        blocks.push(stereo).unwrap();
        blocks.push(stereo).unwrap();
        let mut mixer = Mixer { players: vec![player.stereo(volume)], ..Mixer::default() };
        let mut output = [0.0; 960];
        mixer.fill(&mut output, 2, 0, true);
        assert_eq!(output[..2], [0.4, 0.1]);
        assert_eq!(output[958..], [0.4, 0.1]);
        let mut mono = [0.0; 4];
        mixer.fill(&mut mono, 1, 0, true);
        assert_eq!(mono, [0.25; 4]);
    }

    #[test]
    fn drops_oldest_when_late() {
        let (mut blocks, counters, player) = voice(1);
        for index in 0..6 {
            blocks.push(block(index)).unwrap();
        }
        Mixer { players: vec![player], ..Mixer::default() }.fill(&mut [0.0; 2], 2, 10, true);
        assert_eq!(counters.dropped.load(Ordering::Relaxed), 2);
        assert_eq!(counters.latency.load(Ordering::Relaxed), 8);
    }

    #[test]
    fn voices_add_up_without_distortion_and_leave_when_done() {
        let voices: Vec<_> = (0..3).map(|_| voice(0)).collect();
        let mut mixer = Mixer::default();
        let mut senders = Vec::new();
        for (mut blocks, _, player) in voices {
            blocks.push(block(0)).unwrap();
            blocks.push(block(0)).unwrap();
            mixer.add(player);
            senders.push(blocks);
        }
        let mut output = [0.0; 480];
        mixer.fill(&mut output, 1, 0, true);
        assert!(output.iter().all(|sample| (0.95..=1.0).contains(sample)));
        drop(senders);
        // Desligado, as vozes continuam andando.
        mixer.fill(&mut output, 1, 0, false);
        assert_eq!(output, [0.0; 480]);
        mixer.fill(&mut output, 1, 0, true);
        assert!(mixer.players.is_empty());
    }

    #[test]
    fn each_person_and_the_whole_call_have_a_volume() {
        let (mut blocks, _, player) = voice(0);
        let own = Volume::default();
        let mut mixer =
            Mixer { players: vec![player.with_volume(own.clone())], ..Mixer::default() };
        let mut quiet = block(0);
        quiet.samples.fill(0.1);
        blocks.push(quiet).unwrap();
        let mut hear = |person, call| {
            blocks.push(quiet).unwrap();
            own.set_percent(person);
            mixer.volume.set_percent(call);
            let mut output = [0.0; 480];
            mixer.fill(&mut output, 1, 0, true);
            output[100]
        };
        let near = |a: f32, b: f32| (a - b).abs() < 0.001;
        assert!(near(hear(100, 100), 0.1) && near(hear(50, 100), 0.05));
        // 200% são 12 dB, quase quatro vezes. 250% são 18 dB, quase oito, sem passar do máximo.
        assert!((0.75..0.8).contains(&hear(250, 100)) && hear(250, 250) <= 1.0);
        assert!(near(hear(200, 100), 0.398) && near(hear(200, 50), 0.199));
    }
}
