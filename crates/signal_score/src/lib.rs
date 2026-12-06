//! `signal_score`: H5 signal-score harness.
//!
//! Hypothesis under test (owner, 2026-12-06): the live bot's accept gate
//! (`rugCheck`/`socialCheck`/`athGate` in `~/.padre-bot/bot.mjs`) screens out
//! scams, but has no evidence either way on whether it also screens out
//! *losers* — ordinary candidates that would have been bad trades for
//! reasons the rug/social/ATH checks were never designed to catch (thin
//! liquidity, no real buy pressure, a stale runner).
//!
//! This crate does three things, in order:
//! 1. [`features`] turns one logged decision (a `PROPOSE`, a gate
//!    rejection, a real `BUY`/`AUTO-BUY`) into a fixed feature vector,
//!    using only fields the bot already had *at decision time* — never
//!    anything learned afterward.
//! 2. [`model`] fits a plain logistic regression over those features
//!    against a real-world label (did the token's liquidity multiply or
//!    did it die), computed in `../../data/signal/build-dataset.mjs` from
//!    DexScreener's current pair snapshot plus a public Solana RPC call —
//!    never GeckoTerminal.
//! 3. [`cv`] cross-validates that model two ways appropriate to this
//!    dataset's small, time-ordered n: leave-one-out, and a walk-forward
//!    (train-on-past, test-on-next) split — and reports per-feature
//!    separation with honest, explicit uncertainty, not a single
//!    overconfident number.
//!
//! No network access, no keys, no trade path anywhere in this crate — it
//! only ever reads a CSV someone else built and writes a report/model
//! file. See `big-projects/memetrader/research/signal-score-2026-12-06.md`
//! for the real run's results and `data/signal/` for the data-prep scripts.

#![forbid(unsafe_code)]

pub mod cv;
pub mod dataset;
pub mod features;
pub mod model;
pub mod report;

pub use cv::{leave_one_out, walk_forward, CvReport, FoldResult};
pub use dataset::{load_csv, DatasetRow};
pub use features::{Candidate, FEATURE_NAMES};
pub use model::LogisticModel;
pub use report::render_report;
