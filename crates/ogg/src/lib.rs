//! Lê um Ogg com Opus sem abrir o som: só separa os pacotes. É o que o programa toca nas mensagens de
//! voz e na música dos bots, e o que o servidor confere antes de mandá-la.

/// Quantas amostras por segundo, sempre.
pub const RATE: u64 = 48_000;
/// O que cabe em um pacote, somando os canais: um com 20 ms, ou dois com 10 ms.
pub const MAX_SAMPLES: usize = 960;

/// O som, em pacotes ainda fechados.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opus {
    pub packets: Vec<Vec<u8>>,
    /// Em que amostra cada pacote começa, e onde o último acaba.
    pub starts: Vec<u64>,
    pub channels: usize,
}

/// Quantas amostras por canal há em um pacote, sem abri-lo.
fn samples_in(packet: &[u8]) -> Option<usize> {
    let first = *packet.first()?;
    let kind = usize::from(first >> 3);
    // Em 48 kHz, 120 amostras são 2,5 ms.
    let each = match kind {
        0..12 => [480, 960, 1920, 2880][kind % 4],
        12..16 => [480, 960][kind % 2],
        _ => 120 << (kind % 4),
    };
    let count = match first & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => usize::from(packet.get(1)? & 0x3f),
    };
    Some(each * count).filter(|all| (1..=5760).contains(all))
}

impl Opus {
    /// `None` se não for um Ogg com Opus, ou se tiver pacotes maiores do que [`MAX_SAMPLES`].
    pub fn read(mut data: &[u8]) -> Option<Self> {
        let mut packets = Vec::new();
        let mut open = Vec::new();
        while let Some(rest) = data.strip_prefix(b"OggS") {
            let (head, rest) = rest.split_at_checked(23)?;
            let (sizes, rest) = rest.split_at_checked(usize::from(head[22]))?;
            let mut rest = rest;
            for size in sizes {
                // Um arquivo cortado toca até onde veio.
                let Some((piece, after)) = rest.split_at_checked(usize::from(*size)) else {
                    rest = &[];
                    break;
                };
                open.extend_from_slice(piece);
                rest = after;
                if *size < 255 {
                    packets.push(std::mem::take(&mut open));
                }
            }
            data = rest;
        }
        let mut packets = packets.into_iter();
        let head = packets.next()?;
        let channels = usize::from(*head.strip_prefix(b"OpusHead")?.get(1)?);
        packets.next().filter(|tags| tags.starts_with(b"OpusTags"))?;
        let packets: Vec<_> = packets.filter(|packet| !packet.is_empty()).collect();
        let mut starts = vec![0_u64];
        for packet in &packets {
            let samples = samples_in(packet)?;
            if samples * channels > MAX_SAMPLES {
                return None;
            }
            starts.push(starts.last()? + samples as u64);
        }
        let is_known = (1..=2).contains(&channels) && !packets.is_empty();
        is_known.then_some(Self { packets, starts, channels })
    }

    /// Quantas amostras por canal há ao todo.
    pub fn whole(&self) -> u64 {
        self.starts.last().copied().unwrap_or(0)
    }

    /// Quanto dura, em milésimos.
    pub fn millis(&self) -> u64 {
        self.whole() * 1000 / RATE
    }

    /// O pacote que toca neste ponto, em milésimos. No fim ou depois dele, quantos há.
    pub fn at(&self, millis: u64) -> usize {
        let sample = millis.saturating_mul(RATE) / 1000;
        self.starts
            .partition_point(|start| *start <= sample)
            .saturating_sub(1)
            .min(self.packets.len())
    }
}

/// Separa os pacotes de um Ogg que ainda está chegando, como o de uma rádio.
#[derive(Debug, Default)]
pub struct Arriving {
    waiting: Vec<u8>,
    open: Vec<u8>,
    /// Os dois primeiros pacotes descrevem o som, e não tocam.
    heads: usize,
}

impl Arriving {
    const HEADS: usize = 2;

    /// Junta `data` e devolve os pacotes que ficaram inteiros. `None` se não for um Ogg.
    pub fn push(&mut self, data: &[u8]) -> Option<Vec<Vec<u8>>> {
        self.waiting.extend_from_slice(data);
        let (mut packets, mut used) = (Vec::new(), 0);
        while let Some((head, rest)) = self.waiting[used..].split_at_checked(27) {
            if !head.starts_with(b"OggS") {
                return None;
            }
            let Some((sizes, rest)) = rest.split_at_checked(usize::from(head[26])) else { break };
            let whole: usize = sizes.iter().map(|size| usize::from(*size)).sum();
            let Some(mut body) = rest.get(..whole) else { break };
            for size in sizes {
                let (piece, after) = body.split_at(usize::from(*size));
                self.open.extend_from_slice(piece);
                body = after;
                if *size < 255 {
                    let packet = std::mem::take(&mut self.open);
                    if self.heads < Self::HEADS {
                        self.heads += 1;
                    } else if !packet.is_empty() {
                        packets.push(packet);
                    }
                }
            }
            used += 27 + sizes.len() + whole;
        }
        self.waiting.drain(..used);
        Some(packets)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Uma página com estes pacotes, todos menores que 255.
    fn page(packets: &[&[u8]]) -> Vec<u8> {
        let mut page = b"OggS".to_vec();
        page.extend([0; 22]);
        page.push(u8::try_from(packets.len()).unwrap());
        page.extend(packets.iter().map(|it| u8::try_from(it.len()).unwrap()));
        page.extend(packets.concat());
        page
    }

    #[test]
    fn what_arrives_in_pieces_becomes_whole_packets() {
        let mut all = page(&[b"OpusHead"]);
        all.extend(page(&[b"OpusTags"]));
        all.extend(page(&[b"um", b"dois"]));
        all.extend(page(&[b"tres"]));
        for size in [1, 7, 30, all.len()] {
            let mut arriving = Arriving::default();
            let packets: Vec<_> =
                all.chunks(size).flat_map(|it| arriving.push(it).unwrap()).collect();
            assert_eq!(packets, [&b"um"[..], b"dois", b"tres"], "{size}");
        }
        assert!(Arriving::default().push(&[b'x'; 40]).is_none());
    }

    #[test]
    fn a_moment_finds_its_packet() {
        // Dez pacotes de 10 ms.
        let starts: Vec<_> = (0..=10).map(|at| at * 480).collect();
        let sound = Opus { packets: vec![vec![0]; 10], starts, channels: 2 };
        assert_eq!(sound.millis(), 100);
        for (millis, packet) in [(0, 0), (9, 0), (10, 1), (55, 5), (99, 9), (100, 10), (999, 10)] {
            assert_eq!(sound.at(millis), packet, "{millis}");
        }
        assert!(Opus::read(b"").is_none() && Opus::read(b"OggS").is_none());
    }
}
