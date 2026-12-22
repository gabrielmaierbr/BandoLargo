//! Resumo das medições.

use std::time::Duration;

#[derive(Debug, Default)]
pub struct Report {
    pub latencies: Vec<u64>,
    pub underruns: u32,
    pub dropped: u32,
}

/// Valor abaixo do qual está a fração pedida das medições.
pub fn percentile(sorted: &[u64], percent: usize) -> f64 {
    let index = (sorted.len() * percent).div_ceil(100).saturating_sub(1);
    sorted.get(index).map_or(0.0, |nanos| Duration::from_nanos(*nanos).as_secs_f64() * 1000.0)
}

#[cfg(test)]
mod tests {
    use super::percentile;

    #[test]
    fn percentiles_use_nearest_rank() {
        let values: Vec<u64> = (1..=100).map(|ms| ms * 1_000_000).collect();
        assert!((percentile(&values, 50) - 50.0).abs() < 1e-9);
        assert!((percentile(&values, 95) - 95.0).abs() < 1e-9);
        assert!((percentile(&values, 100) - 100.0).abs() < 1e-9);
        assert!(percentile(&[], 50).abs() < 1e-9);
    }
}
