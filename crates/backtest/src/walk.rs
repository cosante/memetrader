//! Walk-forward splits. Re-exports `walkfwd`'s canonical fold-splitting
//! type rather than defining a second copy — see
//! `plans/memetrader.md`'s 2026-11-17 design note: `alpha::ic` and this
//! crate used to each have their own `WalkForward`-shaped type (or, in
//! an earlier draft, `alpha` depended on this crate just to reuse this
//! one), closing a three-crate cycle. `walkfwd` is now the single real
//! implementation both depend on.

pub use walkfwd::{Fold, WalkForward};
