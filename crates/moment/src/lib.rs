//! Os últimos segundos da tela a que se assiste, para salvar quando algo bom acontece.
//!
//! O vídeo fica como chegou, comprimido: guardar não gasta placa nem processador, e o que se salva é
//! exatamente o que se viu.

mod film;

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use bandolargo_protocol::Codec;

pub use film::write;

/// Quanto se salva.
pub const LENGTH: Duration = Duration::from_secs(30);
const SPAN: u64 = LENGTH.as_nanos() as u64;
/// Memória que os quadros podem ocupar. Além disto, só o que veio desde a última imagem completa.
const MOST: usize = 160 << 20;
/// Um vídeo só começa em uma imagem completa. Com tanto desde a última, vale pedir outra.
const HEAVY: usize = 56 << 20;
const BETWEEN_ASKS: u64 = 10_000_000_000;

#[derive(Debug, Clone)]
struct Picture {
    data: Arc<[u8]>,
    is_keyframe: bool,
    captured_at: u64,
    came_at: u64,
}

/// O que chegou de uma tela.
#[derive(Debug, Default)]
pub struct Recent {
    codec: Option<Codec>,
    pictures: VecDeque<Picture>,
    size: usize,
    /// Desde a última imagem completa.
    since_key: usize,
    asked_at: u64,
}

/// O trecho escolhido, ainda sem o som.
#[derive(Debug, Clone)]
pub struct Cut {
    codec: Codec,
    /// Cada quadro, se é uma imagem completa, e quando aparece, em nanossegundos do relógio daqui.
    pictures: Vec<(Arc<[u8]>, bool, u64)>,
    /// Onde o trecho começa. O primeiro quadro pode ser de antes: os outros dependem dele.
    pub from: u64,
    pub length: Duration,
}

impl Recent {
    /// Guarda um quadro. Verdadeiro quando é hora de pedir uma imagem completa a quem transmite.
    pub fn push(
        &mut self,
        codec: Codec,
        (data, is_keyframe): (Arc<[u8]>, bool),
        captured_at: u64,
        now: u64,
    ) -> bool {
        let goes_back = self.pictures.back().is_some_and(|it| it.captured_at > captured_at);
        // Outra transmissão começou.
        if self.codec != Some(codec) || goes_back {
            *self = Self { codec: Some(codec), ..Self::default() };
        }
        if self.pictures.is_empty() && !is_keyframe {
            return false;
        }
        self.size += data.len();
        self.since_key = if is_keyframe { 0 } else { self.since_key + data.len() };
        self.pictures.push_back(Picture { data, is_keyframe, captured_at, came_at: now });
        self.trim(now);
        let last_key = self.pictures.iter().rev().find(|it| it.is_keyframe);
        let is_old = last_key.is_some_and(|it| now.saturating_sub(it.came_at) > SPAN);
        let wants =
            (is_old || self.since_key > HEAVY) && now.saturating_sub(self.asked_at) > BETWEEN_ASKS;
        if wants {
            self.asked_at = now;
        }
        wants
    }

    /// Tira do começo o que já não serve: tudo antes da imagem completa que ainda cobre o trecho.
    fn trim(&mut self, now: u64) {
        let oldest = now.saturating_sub(SPAN);
        loop {
            let next = self.pictures.iter().skip(1).position(|it| it.is_keyframe);
            let Some(next) = next.map(|at| at + 1) else {
                // Nem uma imagem completa a mais: sem ela, o resto não abriria.
                if self.size > 2 * MOST {
                    *self = Self { codec: self.codec, ..Self::default() };
                }
                return;
            };
            if self.pictures[next].came_at > oldest && self.size <= MOST {
                return;
            }
            self.size -= self.pictures.drain(..next).map(|it| it.data.len()).sum::<usize>();
        }
    }

    /// Os últimos segundos. `None` se quase nada chegou ainda.
    pub fn cut(&self, now: u64) -> Option<Cut> {
        let codec = self.codec?;
        // O relógio de quem transmite não treme como a rede: vale ele, com o menor atraso visto.
        let late = |it: &Picture| i128::from(it.came_at) - i128::from(it.captured_at);
        let shift = self.pictures.iter().map(late).min()?;
        let shown = |it: &Picture| u64::try_from(i128::from(it.captured_at) + shift).unwrap_or(0);
        // Se o tamanho da imagem mudou no meio, o vídeo começa daí: ele só tem um.
        let head = |it: &Picture| film::head(codec, &it.data);
        let last = self.pictures.iter().rev().find(|it| it.is_keyframe).and_then(head)?;
        let mut start = 0;
        for (index, picture) in self.pictures.iter().enumerate().filter(|(_, it)| it.is_keyframe) {
            if head(picture).as_ref() != Some(&last) {
                start = index + 1;
            }
        }
        let rest = self.pictures.iter().skip(start).position(|it| it.is_keyframe)?;
        let start = start + rest;
        let from = now.saturating_sub(SPAN).max(shown(&self.pictures[start]));
        // A última imagem completa que ainda vem antes do começo.
        let before = self.pictures.iter().enumerate().skip(start);
        let first = before.filter(|(_, it)| it.is_keyframe && shown(it) <= from).last()?.0;
        let pictures: Vec<_> = self
            .pictures
            .iter()
            .skip(first)
            .map(|it| (it.data.clone(), it.is_keyframe, shown(it)))
            .collect();
        let length = Duration::from_nanos(now.saturating_sub(from));
        (length >= Duration::from_secs(1)).then_some(Cut { codec, pictures, from, length })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: u64 = 1_000_000_000;

    fn h264(is_key: bool, number: u8, sps: u8) -> (Arc<[u8]>, bool) {
        let mut data = Vec::new();
        if is_key {
            data.extend([0, 0, 0, 1, 0x67, 0x64, 0, sps, 0xac, 0, 0, 0, 1, 0x68, 0xee, 0x3c]);
        }
        data.extend([0, 0, 1, if is_key { 0x65 } else { 0x41 }, number, 7]);
        (data.into(), is_key)
    }

    /// Dez quadros por segundo, com uma imagem completa quando pedida.
    fn watch(recent: &mut Recent, seconds: std::ops::Range<u64>, sps: u8) -> u32 {
        let (mut wants, mut asked) = (recent.pictures.is_empty(), 0);
        for step in seconds.start * 10..seconds.end * 10 {
            // Quem transmite está em outro relógio, e a rede atrasa um pouco cada quadro.
            let captured = 5 * SECOND + step * SECOND / 10;
            let came = 100 * SECOND + step * SECOND / 10 + (step % 4) * 3_000_000;
            let picture = h264(wants, (step % 200) as u8, sps);
            wants = recent.push(Codec::H264, picture, captured, came);
            asked += u32::from(wants);
        }
        asked
    }

    #[test]
    fn half_a_minute_is_kept_and_little_is_asked() {
        let mut recent = Recent::default();
        // Em dois minutos, uma imagem completa a mais a cada meio.
        let asked = watch(&mut recent, 0..120, 40);
        assert!((3..=4).contains(&asked), "{asked}");
        assert!(recent.pictures.len() <= 620, "{}", recent.pictures.len());
        let now = 220 * SECOND;
        let cut = recent.cut(now).unwrap();
        assert_eq!((cut.from, cut.length), (190 * SECOND, LENGTH));
        assert!(cut.pictures[0].1 && cut.pictures[0].2 <= cut.from);
        // Sem o tremor da rede.
        assert!(cut.pictures.windows(2).all(|it| it[1].2 - it[0].2 == SECOND / 10));
    }

    #[test]
    fn a_new_size_or_another_screen_starts_again() {
        let mut recent = Recent::default();
        assert!(recent.cut(SECOND).is_none());
        // Sem uma imagem completa, nada abre.
        assert!(!recent.push(Codec::H264, h264(false, 1, 40), 1, 1));
        assert!(recent.pictures.is_empty());
        watch(&mut recent, 0..10, 40);
        recent.push(Codec::H264, h264(true, 0, 42), 15 * SECOND, 110 * SECOND);
        watch(&mut recent, 11..15, 42);
        let cut = recent.cut(115 * SECOND).unwrap();
        assert_eq!(cut.length, Duration::from_secs(5));
        // Outro formato, ou um relógio que voltou: é outra transmissão.
        recent.push(Codec::H264, h264(true, 0, 42), SECOND, 116 * SECOND);
        assert_eq!(recent.pictures.len(), 1);
    }

    #[test]
    fn memory_has_a_limit() {
        let mut recent = Recent::default();
        let heavy: Arc<[u8]> = vec![1; 1 << 20].into();
        for step in 0..600_u64 {
            let picture = (heavy.clone(), step % 100 == 0);
            recent.push(Codec::H264, picture, step, step * SECOND / 30);
            assert!(recent.size <= MOST + (101 << 20));
        }
        // Sem nunca vir outra imagem completa, também.
        for step in 600..1200_u64 {
            recent.push(Codec::H264, (heavy.clone(), false), step, step * SECOND / 30);
            assert!(recent.size <= 2 * MOST + (1 << 20));
        }
    }
}
