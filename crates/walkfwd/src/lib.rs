//! `walkfwd`: the single walk-forward fold-splitting type and function
//! shared by `alpha::ic` (information-coefficient walk-forward stats)
//! and `backtest::walk` (replay train/test segmentation).
//!
//! Extracted out of `backtest` into its own tiny, dependency-free,
//! no-I/O crate, lower in the dependency graph than either of its two
//! real consumers, to break the `alpha -> backtest -> strategy -> alpha`
//! cycle flagged in `plans/memetrader.md`'s 2026-11-17 design note:
//! `alpha` needed exactly one thing out of `backtest` (this type), so it
//! now depends on `walkfwd` instead of all of `backtest`.
//! `backtest::walk` re-exports this crate's [`WalkForward`]/[`Fold`]
//! rather than defining its own copy, so there is one canonical
//! fold-splitting implementation, not two that could drift apart.
//!
//! No I/O, no network, no key, no secret of any kind — pure index math
//! over a known sequence length.

#![forbid(unsafe_code)]

mod error;
mod split;

pub use error::{WalkForwardError, WalkForwardResult};
pub use split::{Fold, WalkForward};
