//! Um MP4 com o vídeo como chegou e o som em Opus.

use bandolargo_protocol::Codec;

use crate::Cut;

/// Por segundo, no vídeo e no som.
const VIDEO: u64 = 90_000;
const SOUND: u64 = 48_000;
/// Amostras de um pacote de som, e as que o Opus gasta para começar.
const PACKET: u64 = 480;
const SKIP: u16 = 312;

/// O que abre o vídeo: no H.264, os dois conjuntos de parâmetros. No AV1, o cabeçalho da sequência.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Head {
    H264 { sps: Vec<u8>, pps: Vec<u8> },
    Av1(Vec<u8>),
}

/// Os pedaços de um quadro H.264, sem as marcas que os separam.
fn units(data: &[u8]) -> Vec<&[u8]> {
    let (mut all, mut start, mut at) = (Vec::new(), None, 0);
    while at + 3 <= data.len() {
        if data[at..at + 3] == [0, 0, 1] {
            if let Some(start) = start {
                all.push(&data[start..at]);
            }
            start = Some(at + 3);
            at += 3;
        } else {
            at += 1;
        }
    }
    all.extend(start.map(|start| &data[start..]));
    // Um zero a mais antes da marca é dela, e não do pedaço.
    let trimmed = all.into_iter().map(|it| {
        let end = it.iter().rposition(|byte| *byte != 0).map_or(0, |at| at + 1);
        &it[..end]
    });
    trimmed.filter(|it| !it.is_empty()).collect()
}

/// Os pedaços de um quadro AV1: o tipo e tudo o que ele ocupa.
fn obus(mut data: &[u8]) -> Vec<(u8, &[u8])> {
    let mut all = Vec::new();
    while let Some(first) = data.first() {
        let kind = (first >> 3) & 15;
        let head = 1 + usize::from(first & 4 != 0);
        let mut len = data.len();
        if first & 2 != 0 {
            let (mut size, mut read) = (0_usize, 0);
            for (index, byte) in data.iter().skip(head).take(5).enumerate() {
                size |= usize::from(byte & 127) << (7 * index);
                read = index + 1;
                if byte & 128 == 0 {
                    break;
                }
            }
            len = head + read + size;
        }
        let Some((obu, rest)) = data.split_at_checked(len) else { break };
        all.push((kind, obu));
        data = rest;
    }
    all
}

/// `None` se o quadro não traz o que abre o vídeo.
pub fn head(codec: Codec, data: &[u8]) -> Option<Head> {
    match codec {
        Codec::H264 => {
            let all = units(data);
            let find = |kind: u8| all.iter().find(|it| it[0] & 31 == kind).map(|it| it.to_vec());
            let sps = find(7).filter(|sps| sps.len() >= 4)?;
            Some(Head::H264 { sps, pps: find(8)? })
        }
        Codec::Av1 => {
            let found = obus(data).into_iter().find(|(kind, _)| *kind == 1);
            found.map(|(_, obu)| Head::Av1(obu.to_vec()))
        }
    }
}

/// O quadro como o MP4 o guarda.
fn sample(codec: Codec, data: &[u8]) -> Vec<u8> {
    let mut all = Vec::with_capacity(data.len() + 16);
    match codec {
        Codec::H264 => {
            // Os parâmetros já estão no começo do arquivo, e as marcas de quadro não servem aqui.
            for unit in units(data).into_iter().filter(|it| !matches!(it[0] & 31, 7..=9)) {
                all.extend(u32::try_from(unit.len()).unwrap_or(0).to_be_bytes());
                all.extend(unit);
            }
        }
        Codec::Av1 => {
            obus(data).iter().filter(|(kind, _)| *kind != 2).for_each(|(_, obu)| all.extend(*obu));
        }
    }
    all
}

struct Bits<'a>(&'a [u8], usize);

impl Bits<'_> {
    fn take(&mut self, count: usize) -> u32 {
        (0..count).fold(0, |all, _| {
            let bit = self.0.get(self.1 / 8).map_or(0, |byte| byte >> (7 - self.1 % 8) & 1);
            self.1 += 1;
            all << 1 | u32::from(bit)
        })
    }
}

/// O perfil, o nível e a faixa de um AV1.
fn av1_level(obu: &[u8]) -> (u8, u8, u8) {
    let first = obu.first().copied().unwrap_or(0);
    let mut at = 1 + usize::from(first & 4 != 0);
    if first & 2 != 0 {
        while obu.get(at).is_some_and(|byte| byte & 128 != 0) {
            at += 1;
        }
        at += 1;
    }
    let mut bits = Bits(obu.get(at..).unwrap_or_default(), 0);
    let profile = bits.take(3) as u8;
    let _still = bits.take(1);
    if bits.take(1) == 1 {
        return (profile, bits.take(5) as u8, 0);
    }
    if bits.take(1) == 1 {
        // Com os tempos escritos ali, o nível fica longe: o 5.1 serve a qualquer tela.
        return (profile, 13, 0);
    }
    let _delay = bits.take(1);
    let _points = bits.take(5);
    let _operating = bits.take(12);
    let level = bits.take(5) as u8;
    (profile, level, if level > 7 { bits.take(1) as u8 } else { 0 })
}

fn atom(kind: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let size = 8 + parts.iter().map(|part| part.len()).sum::<usize>();
    let mut all = Vec::with_capacity(size);
    all.extend(u32::try_from(size).unwrap_or(u32::MAX).to_be_bytes());
    all.extend(kind);
    parts.iter().for_each(|part| all.extend(*part));
    all
}

fn words(all: &[u32]) -> Vec<u8> {
    all.iter().flat_map(|it| it.to_be_bytes()).collect()
}

fn small(number: u64) -> u32 {
    u32::try_from(number).unwrap_or(u32::MAX)
}

/// A mesma medida para tudo o que não gira nem estica.
const MATRIX: [u32; 9] = [0x1_0000, 0, 0, 0, 0x1_0000, 0, 0, 0, 0x4000_0000];

struct Track {
    number: u32,
    /// Por segundo.
    scale: u64,
    /// Quanto do começo não aparece, e o que aparece, em milésimos.
    skip: u64,
    shown: u64,
    size: (u32, u32),
    handler: &'static [u8; 4],
    media: Vec<u8>,
    entry: Vec<u8>,
    sizes: Vec<u32>,
    lasts: Vec<u32>,
    /// `None`: todos servem de começo.
    keys: Option<Vec<u32>>,
    /// Quantos vão em cada parte do arquivo.
    parts: Vec<u32>,
}

impl Track {
    fn atom(&self, offsets: &[u32]) -> Vec<u8> {
        let whole: u64 = self.lasts.iter().map(|it| u64::from(*it)).sum();
        let is_video = self.handler == b"vide";
        let volume = if is_video { 0 } else { 0x0100_0000 };
        let (width, height) = self.size;
        let mut head = words(&[7, 0, 0, self.number, 0, small(self.shown), 0, 0, 0, volume]);
        head.extend(words(&MATRIX));
        head.extend(words(&[width << 16, height << 16]));
        let edit = words(&[0, 1, small(self.shown), small(self.skip), 0x1_0000]);
        let edits = atom(b"edts", &[&atom(b"elst", &[&edit])]);
        // O idioma: nenhum.
        let about = words(&[0, 0, 0, small(self.scale), small(whole), 0x55c4_0000]);
        let handler = [&[0; 8][..], self.handler, &[0; 13]].concat();
        let place = atom(b"url ", &[&words(&[1])]);
        let place = atom(b"dinf", &[&atom(b"dref", &[&words(&[0, 1]), &place])]);
        let mut runs: Vec<[u32; 2]> = Vec::new();
        for lasts in &self.lasts {
            match runs.last_mut() {
                Some([count, same]) if same == lasts => *count += 1,
                _ => runs.push([1, *lasts]),
            }
        }
        let times = [vec![0, runs.len() as u32], runs.concat()].concat();
        let keys = self
            .keys
            .as_ref()
            .map(|keys| atom(b"stss", &[&words(&[&[0, keys.len() as u32], &keys[..]].concat())]));
        let mut chunks: Vec<[u32; 3]> = Vec::new();
        for (index, count) in self.parts.iter().enumerate() {
            if chunks.last().is_none_or(|last| last[1] != *count) {
                chunks.push([index as u32 + 1, *count, 1]);
            }
        }
        let chunks = [vec![0, chunks.len() as u32], chunks.concat()].concat();
        let sizes = [&[0, 0, self.sizes.len() as u32], &self.sizes[..]].concat();
        let offsets = [&[0, offsets.len() as u32], offsets].concat();
        let table = atom(
            b"stbl",
            &[
                &atom(b"stsd", &[&words(&[0, 1]), &self.entry]),
                &atom(b"stts", &[&words(&times)]),
                &keys.unwrap_or_default(),
                &atom(b"stsc", &[&words(&chunks)]),
                &atom(b"stsz", &[&words(&sizes)]),
                &atom(b"stco", &[&words(&offsets)]),
            ],
        );
        let inside = atom(b"minf", &[&self.media, &place, &table]);
        let media = [&atom(b"mdhd", &[&about])[..], &atom(b"hdlr", &[&handler]), &inside].concat();
        atom(b"trak", &[&atom(b"tkhd", &[&head]), &edits, &atom(b"mdia", &[&media])])
    }
}

fn video_entry(head: &Head, (width, height): (u32, u32)) -> Vec<u8> {
    let mut entry = vec![0; 6];
    entry.extend([0, 1]);
    entry.extend([0; 16]);
    entry.extend((width as u16).to_be_bytes());
    entry.extend((height as u16).to_be_bytes());
    entry.extend(words(&[0x0048_0000, 0x0048_0000, 0]));
    entry.extend([0, 1]);
    entry.extend([0; 32]);
    entry.extend([0, 24, 0xff, 0xff]);
    match head {
        Head::H264 { sps, pps } => {
            let mut about = vec![1, sps[1], sps[2], sps[3], 0xff, 0xe1];
            about.extend((sps.len() as u16).to_be_bytes());
            about.extend(sps);
            about.push(1);
            about.extend((pps.len() as u16).to_be_bytes());
            about.extend(pps);
            // Do perfil alto em diante, diz também que são 8 bits com a cor pela metade.
            if matches!(sps[1], 100 | 110 | 122 | 144) {
                about.extend([0xfd, 0xf8, 0xf8, 0]);
            }
            atom(b"avc1", &[&entry, &atom(b"avcC", &[&about])])
        }
        Head::Av1(obu) => {
            let (profile, level, tier) = av1_level(obu);
            // 8 bits, com a cor pela metade nos dois sentidos.
            let about = [0x81, profile << 5 | level, tier << 7 | 0b1100, 0];
            atom(b"av01", &[&entry, &atom(b"av1C", &[&about, obu])])
        }
    }
}

fn sound_entry() -> Vec<u8> {
    let mut entry = vec![0; 6];
    entry.extend([0, 1]);
    entry.extend([0; 8]);
    entry.extend([0, 2, 0, 16, 0, 0, 0, 0]);
    entry.extend(words(&[small(SOUND) << 16]));
    let mut about = vec![0, 2];
    about.extend(SKIP.to_be_bytes());
    about.extend(words(&[small(SOUND)]));
    about.extend([0, 0, 0]);
    atom(b"Opus", &[&entry, &atom(b"dOps", &[&about])])
}

/// O arquivo inteiro. `size` é o da imagem, e `sound`, os pacotes de 10 ms em dois canais, a partir do
/// começo do trecho.
pub fn write(cut: &Cut, size: (u32, u32), sound: &[Vec<u8>]) -> Option<Vec<u8>> {
    let head = head(cut.codec, &cut.pictures.first()?.0)?;
    let samples: Vec<_> = cut.pictures.iter().map(|it| sample(cut.codec, &it.0)).collect();
    let start = cut.pictures[0].2;
    let tick = |at: u64| at.saturating_sub(start) * VIDEO / 1_000_000_000;
    let end = cut.from + u64::try_from(cut.length.as_nanos()).ok()?;
    let times: Vec<_> = cut.pictures.iter().map(|it| tick(it.2)).chain([tick(end)]).collect();
    let lasts: Vec<_> =
        times.windows(2).map(|it| small(it[1].saturating_sub(it[0]).max(1))).collect();
    let shown = u64::try_from(cut.length.as_millis()).ok()?;
    let keys = cut.pictures.iter().zip(1..).filter(|(it, _)| it.1).map(|(_, number)| number);
    // Um segundo de vídeo, um de som, e assim por diante: quem toca não precisa ir e voltar.
    let seconds = usize::try_from(times.last()? / VIDEO + 1).ok()?;
    let mut parts = vec![0_u32; seconds];
    times[..samples.len()].iter().for_each(|at| parts[(at / VIDEO) as usize] += 1);
    let skipped = tick(cut.from);
    let video = Track {
        number: 1,
        scale: VIDEO,
        skip: skipped,
        shown,
        size,
        handler: b"vide",
        media: atom(b"vmhd", &[&words(&[1, 0, 0])]),
        entry: video_entry(&head, size),
        sizes: samples.iter().map(|it| small(it.len() as u64)).collect(),
        lasts,
        keys: Some(keys.collect()),
        parts: parts.iter().copied().filter(|count| *count > 0).collect(),
    };
    let each = usize::try_from(SOUND / PACKET).ok()?;
    let voice = Track {
        number: 2,
        scale: SOUND,
        skip: SKIP.into(),
        shown,
        size: (0, 0),
        handler: b"soun",
        media: atom(b"smhd", &[&words(&[0, 0])]),
        entry: sound_entry(),
        sizes: sound.iter().map(|it| small(it.len() as u64)).collect(),
        lasts: vec![small(PACKET); sound.len()],
        keys: None,
        parts: sound.chunks(each).map(|it| it.len() as u32).collect(),
    };
    let kind = atom(b"ftyp", &[b"isom", &words(&[512]), b"isomiso2avc1av01mp41"]);
    let mut about = words(&[0, 0, 0, 1000, small(shown), 0x1_0000, 0x0100_0000, 0, 0]);
    about.extend(words(&MATRIX));
    about.extend([0; 24]);
    about.extend(words(&[3]));
    let index = |offsets: [&[u32]; 2]| {
        let has_sound = !sound.is_empty();
        let voice = has_sound.then(|| voice.atom(offsets[1])).unwrap_or_default();
        atom(b"moov", &[&atom(b"mvhd", &[&about]), &video.atom(offsets[0]), &voice])
    };
    // O índice vem antes, e o tamanho dele não depende do que há nele.
    let empty = [vec![0; video.parts.len()], vec![0; voice.parts.len()]];
    let mut at = kind.len() + index([&empty[0], &empty[1]]).len() + 8;
    let (mut places, mut data) = ([Vec::new(), Vec::new()], Vec::new());
    let (mut pictures, mut packets) = (samples.iter(), sound.iter());
    for turn in 0..video.parts.len().max(voice.parts.len()) {
        let count = |track: &Track| track.parts.get(turn).map(|count| *count as usize);
        let sources: [(Option<usize>, &mut dyn Iterator<Item = &Vec<u8>>); 2] =
            [(count(&video), &mut pictures), (count(&voice), &mut packets)];
        for (place, (count, source)) in places.iter_mut().zip(sources) {
            let Some(count) = count else { continue };
            place.push(u32::try_from(at).ok()?);
            for piece in source.take(count) {
                at += piece.len();
                data.push(piece);
            }
        }
    }
    let size: usize = data.iter().map(|it| it.len()).sum();
    let mut all = kind;
    all.extend(index([&places[0], &places[1]]));
    all.extend(u32::try_from(size + 8).ok()?.to_be_bytes());
    all.extend(b"mdat");
    data.iter().for_each(|it| all.extend(it.iter()));
    Some(all)
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;
    use crate::Recent;

    #[test]
    fn pieces_of_a_picture_are_found() {
        let data = [0, 0, 0, 1, 0x67, 1, 2, 3, 0, 0, 0, 1, 0x68, 9, 0, 0, 1, 0x65, 0, 3, 7];
        assert_eq!(units(&data), [&[0x67, 1, 2, 3][..], &[0x68, 9], &[0x65, 0, 3, 7]]);
        assert_eq!(sample(Codec::H264, &data), [0, 0, 0, 4, 0x65, 0, 3, 7]);
        // Um marco de tempo, o cabeçalho com tamanho, e um quadro.
        let data = [0x12, 0, 0x0a, 2, 0x28, 0x40, 0x32, 1, 0xaa];
        let kinds: Vec<_> = obus(&data).iter().map(|(kind, obu)| (*kind, obu.len())).collect();
        assert_eq!(kinds, [(2, 2), (1, 4), (6, 3)]);
        assert_eq!(sample(Codec::Av1, &data).len(), 7);
        for broken in [&[0x32, 200, 1][..], &[0x32], &[0xff; 9], &[]] {
            assert!(obus(broken).len() <= 1 && head(Codec::Av1, broken).is_none());
            assert!(head(Codec::H264, broken).is_none());
        }
    }

    /// Um vídeo de verdade nos dois formatos, cortado no meio, aberto por outro programa.
    #[test]
    #[ignore = "precisa do ffmpeg, com ffprobe"]
    fn other_programs_open_what_is_saved() {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/filmes");
        std::fs::create_dir_all(&folder).unwrap();
        let run = |program: &str, words: &[&str]| {
            let done = Command::new(program).args(words).output().unwrap();
            assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
            String::from_utf8_lossy(&done.stdout).into_owned()
        };
        let source = "testsrc2=size=640x360:rate=30:duration=40";
        for (codec, name, words) in [
            (Codec::H264, "h264", &["-c:v", "libx264", "-bf", "0", "-g", "600", "-f", "h264"][..]),
            (
                Codec::Av1,
                "av1",
                &[
                    "-c:v",
                    "libsvtav1",
                    "-preset",
                    "12",
                    "-g",
                    "600",
                    "-svtav1-params",
                    "pred-struct=1",
                    "-f",
                    "obu",
                ],
            ),
        ] {
            let raw = folder.join(format!("clipe.{name}"));
            let raw = raw.to_str().unwrap();
            let head = ["-v", "error", "-y", "-f", "lavfi", "-i", source, "-pix_fmt", "yuv420p"];
            run("ffmpeg", &[&head, words, &[raw]].concat());
            let data = std::fs::read(raw).unwrap();
            let mut frames: Vec<Vec<u8>> = Vec::new();
            match codec {
                Codec::H264 => {
                    let mut open = Vec::new();
                    for unit in units(&data) {
                        open.extend([0, 0, 0, 1]);
                        open.extend(unit);
                        if matches!(unit[0] & 31, 1 | 5) {
                            frames.push(std::mem::take(&mut open));
                        }
                    }
                }
                Codec::Av1 => {
                    for (kind, obu) in obus(&data) {
                        if kind == 2 {
                            frames.push(Vec::new());
                        }
                        frames.last_mut().unwrap().extend(obu);
                    }
                }
            }
            assert_eq!(frames.len(), 1200, "{name}");
            let mut recent = Recent::default();
            let at = |frame: usize| 9_000_000_000 + frame as u64 * 1_000_000_000 / 30;
            for (index, frame) in frames.into_iter().enumerate() {
                let is_key = super::head(codec, &frame).is_some();
                recent.push(codec, (Arc::from(frame), is_key), at(index), at(index));
            }
            let cut = recent.cut(at(1200)).unwrap();
            assert_eq!(cut.length, Duration::from_secs(30));
            let tone = folder.join("clipe.ogg");
            let tone = tone.to_str().unwrap();
            run(
                "ffmpeg",
                &[
                    "-v",
                    "error",
                    "-y",
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=duration=30",
                    "-ac",
                    "2",
                    "-c:a",
                    "libopus",
                    "-frame_duration",
                    "10",
                    tone,
                ],
            );
            let sound = ogg::Opus::read(&std::fs::read(tone).unwrap()).unwrap().packets;
            let film = folder.join(format!("clipe-{name}.mp4"));
            std::fs::write(&film, write(&cut, (640, 360), &sound).unwrap()).unwrap();
            let film = film.to_str().unwrap();
            let about = run(
                "ffprobe",
                &[
                    "-v",
                    "error",
                    "-show_entries",
                    "stream=codec_name,width,start_time,duration",
                    "-of",
                    "csv=p=0",
                    film,
                ],
            );
            println!("{about}");
            assert!(about.contains(name) && about.contains("opus") && about.contains("640"));
            // Abre do começo ao fim sem reclamar, e tem mesmo trinta segundos.
            let done = Command::new("ffmpeg")
                .args(["-v", "warning", "-i", film, "-f", "null", "-"])
                .output()
                .unwrap();
            assert!(done.stderr.is_empty(), "{}", String::from_utf8_lossy(&done.stderr));
            let count =
                run("ffmpeg", &["-v", "error", "-i", film, "-map", "0:v", "-f", "framecrc", "-"]);
            let count = count.lines().filter(|it| !it.starts_with('#')).count();
            assert!((899..=902).contains(&count), "{count}");
        }
    }
}
