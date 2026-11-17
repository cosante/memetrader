//! [`TickBatcher`]: packs a slice of trade prices into one feature
//! row used by `alpha` (FP-18, not a dependency of this crate — this
//! crate only produces the row, it does not know what `alpha` does
//! with it).
//!
//! Unlike [`crate::send::HotSend`]/[`crate::shred::ShredParser`],
//! [`CxxTickBatcher`] always has a real result to return, feature on
//! or off: [`scalar_batch`] is a plain, always-compiled Rust
//! reduction that the `native` build path's own
//! `tests/batch_matches_scalar.rs` checks against the real C++ SIMD
//! path's output. Without `native`, [`CxxTickBatcher::batch`] simply
//! returns [`scalar_batch`]'s result directly — correct either way,
//! only the speed differs.

use crate::error::{HotpathError, HotpathResult};

/// One batched feature row over a slice of trade prices.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Batch {
    pub count: u64,
    pub sum: f64,
    pub mean: f64,
    pub min: f64,
    pub max: f64,
}

/// Something that can batch a slice of trade prices into one
/// [`Batch`].
pub trait TickBatcher {
    fn batch(&self, prices: &[f64]) -> HotpathResult<Batch>;
}

/// A plain scalar Rust reduction, always compiled in regardless of the
/// `native` feature. The ground truth [`CxxTickBatcher`] (and its own
/// tests) compare the real C++ SIMD path against.
pub fn scalar_batch(prices: &[f64]) -> Batch {
    if prices.is_empty() {
        return Batch {
            count: 0,
            sum: 0.0,
            mean: 0.0,
            min: 0.0,
            max: 0.0,
        };
    }
    let sum: f64 = prices.iter().sum();
    let min = prices.iter().cloned().fold(f64::INFINITY, f64::min);
    let max = prices.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    Batch {
        count: prices.len() as u64,
        sum,
        mean: sum / prices.len() as f64,
        min,
        max,
    }
}

/// The real [`TickBatcher`] implementation.
#[derive(Debug, Default, Clone, Copy)]
pub struct CxxTickBatcher;

impl TickBatcher for CxxTickBatcher {
    fn batch(&self, prices: &[f64]) -> HotpathResult<Batch> {
        if prices.is_empty() {
            return Err(HotpathError::EmptyInput);
        }
        Ok(self.dispatch_batch(prices))
    }
}

#[cfg(feature = "native")]
impl CxxTickBatcher {
    fn dispatch_batch(&self, prices: &[f64]) -> Batch {
        let row = crate::bridge::ffi::hotpath_batch_ticks(prices);
        Batch {
            count: row.count,
            sum: row.sum,
            mean: row.mean,
            min: row.min,
            max: row.max,
        }
    }
}

/// Without the `native` feature, falls straight through to
/// [`scalar_batch`] — a real, correct result, just not the C++ SIMD
/// path.
#[cfg(not(feature = "native"))]
impl CxxTickBatcher {
    fn dispatch_batch(&self, prices: &[f64]) -> Batch {
        scalar_batch(prices)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_prices_are_refused_before_any_dispatch() {
        let batcher = CxxTickBatcher;
        let err = batcher.batch(&[]).unwrap_err();
        assert!(matches!(err, HotpathError::EmptyInput));
    }

    #[test]
    fn scalar_batch_matches_hand_computed_fixture() {
        let prices = [2.0, 4.0, 6.0, 8.0];
        let batch = scalar_batch(&prices);
        assert_eq!(batch.count, 4);
        assert_eq!(batch.sum, 20.0);
        assert_eq!(batch.mean, 5.0);
        assert_eq!(batch.min, 2.0);
        assert_eq!(batch.max, 8.0);
    }

    #[test]
    fn cxx_tick_batcher_matches_scalar_batch_on_every_build() {
        let prices = [1.5, -3.25, 100.0, 0.0, 42.42];
        let via_batcher = CxxTickBatcher.batch(&prices).unwrap();
        let via_scalar = scalar_batch(&prices);
        assert_eq!(via_batcher, via_scalar);
    }
}
