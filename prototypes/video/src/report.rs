use std::fmt;
use std::time::Duration;

/// Resultado de uma codificação.
#[derive(Debug, Default)]
pub struct Report {
    pub encoder: String,
    pub size: (u32, u32),
    pub fps: u32,
    /// Da chegada do quadro até os bytes prontos.
    pub times: Vec<Duration>,
    pub bytes: Vec<usize>,
    pub keyframes: u32,
    pub dropped: u32,
    pub elapsed: Duration,
}

/// Valor abaixo do qual está a fração pedida das medições.
fn percentile<T: Copy + Ord>(values: &[T], percent: usize) -> Option<T> {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    sorted.get((sorted.len() * percent).div_ceil(100).saturating_sub(1)).copied()
}

#[allow(clippy::cast_precision_loss)]
impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ms =
            |percent| percentile(&self.times, percent).unwrap_or_default().as_secs_f64() * 1000.0;
        let kib = |percent| percentile(&self.bytes, percent).unwrap_or_default() as f64 / 1024.0;
        let frames = self.times.len();
        let total: usize = self.bytes.iter().sum();
        // Taxa sobre a duração do vídeo, não sobre o tempo de processamento.
        let mbps = total as f64 * 8.0 * f64::from(self.fps) / frames.max(1) as f64 / 1e6;
        writeln!(f, "codificador: {}", self.encoder)?;
        writeln!(
            f,
            "{} × {}, {frames} quadros em {:.2} s ({:.1} por segundo), {} descartados",
            self.size.0,
            self.size.1,
            self.elapsed.as_secs_f64(),
            frames as f64 / self.elapsed.as_secs_f64().max(f64::EPSILON),
            self.dropped
        )?;
        writeln!(
            f,
            "tempo por quadro: mediana {:.2} ms, P95 {:.2} ms, máximo {:.2} ms",
            ms(50),
            ms(95),
            ms(100)
        )?;
        write!(
            f,
            "taxa a {} FPS: {mbps:.1} Mbps, quadro mediano {:.0} KiB, maior {:.0} KiB, {} completos",
            self.fps,
            kib(50),
            kib(100),
            self.keyframes
        )
    }
}

#[cfg(test)]
mod tests {
    use super::percentile;

    #[test]
    fn percentiles_use_nearest_rank() {
        let values: Vec<u32> = (1..=100).rev().collect();
        assert_eq!(percentile(&values, 50), Some(50));
        assert_eq!(percentile(&values, 95), Some(95));
        assert_eq!(percentile::<u32>(&[], 50), None);
    }
}
