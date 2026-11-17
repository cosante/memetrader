//! Checks that labels do not leak future data into features, by
//! comparing the real information coefficient against the mean IC over
//! several deterministic shuffles of the labels. A real, non-leaked
//! relationship survives shuffling being destroyed (shuffled IC
//! collapses toward zero); a leaked one that is really just an
//! artifact of row order can still show a suspiciously high shuffled
//! IC. This module only reports the two numbers — a caller (an agent,
//! an experiment runner) decides what ratio counts as a red flag.

use crate::error::AlphaResult;
use crate::ic::information_coefficient;

/// Real IC vs. the mean IC over `shuffled_samples` deterministic
/// shuffles of the same labels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LeakageCheck {
    pub real_ic: f64,
    pub shuffled_ic_mean: f64,
    pub shuffled_samples: usize,
}

/// A tiny, dependency-free, deterministic PRNG (xorshift64) — this
/// crate does not pin a `rand` version of its own, and a shuffle only
/// needs to be reproducible across runs, not cryptographically random.
struct XorShift64(u64);

impl XorShift64 {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// Fisher-Yates shuffle, in place on a fresh copy of `values`.
    fn shuffled(&mut self, values: &[f64]) -> Vec<f64> {
        let mut out = values.to_vec();
        for i in (1..out.len()).rev() {
            let j = (self.next_u64() as usize) % (i + 1);
            out.swap(i, j);
        }
        out
    }
}

/// Runs [`check`] with `shuffles` deterministic reshufflings of
/// `labels` (seeded from `shuffles` itself, so the same inputs always
/// produce the same report).
pub fn check_no_leakage(
    scores: &[f64],
    labels: &[f64],
    shuffles: usize,
) -> AlphaResult<LeakageCheck> {
    let real_ic = information_coefficient(scores, labels)?;

    if shuffles == 0 || labels.len() < 2 {
        return Ok(LeakageCheck {
            real_ic,
            shuffled_ic_mean: 0.0,
            shuffled_samples: 0,
        });
    }

    let mut rng = XorShift64::new(0x5EED_1234 ^ shuffles as u64);
    let mut total = 0.0;
    for _ in 0..shuffles {
        let shuffled_labels = rng.shuffled(labels);
        total += information_coefficient(scores, &shuffled_labels)?;
    }

    Ok(LeakageCheck {
        real_ic,
        shuffled_ic_mean: total / shuffles as f64,
        shuffled_samples: shuffles,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shuffled_future_label_does_not_inflate_ic() {
        let scores: Vec<f64> = (0..200).map(|i| i as f64).collect();
        let labels: Vec<f64> = (0..200).map(|i| i as f64 * 0.37).collect();

        let report = check_no_leakage(&scores, &labels, 64).unwrap();

        assert!(report.real_ic > 0.99);
        // Shuffling destroys the real relationship; the shuffled mean
        // must stay far below the real IC, never close to it.
        assert!(report.shuffled_ic_mean.abs() < report.real_ic * 0.3);
    }

    #[test]
    fn zero_shuffles_reports_an_empty_sample_not_an_error() {
        let report = check_no_leakage(&[1.0, 2.0], &[1.0, 2.0], 0).unwrap();
        assert_eq!(report.shuffled_samples, 0);
    }
}
