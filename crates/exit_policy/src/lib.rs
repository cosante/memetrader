//! `exit_policy`: the workspace's own pluggable exit-policy trait,
//! lifted out of `crates/shadow` (2026-12-06), plus a trailing-stop +
//! time-decay alternative and a replay harness that reconstructs real
//! price paths for the bot's real closed trades to compare them —
//! never on fixtures, never an invented number.
//!
//! - [`policy`]: [`policy::ExitPolicy`] trait, [`policy::ExitContext`],
//!   [`policy::ExitReason`], [`policy::FlatTpStopPolicy`] (the default,
//!   the live TS bot's own real thresholds).
//! - [`trailing`]: [`trailing::TrailingStopTimeDecayPolicy`], the
//!   alternative `plans/memetrader.md`'s H1 asks this crate to test.
//! - [`real_trades`]: loads the bot's real closed, mint-tagged trades
//!   from `data/signal/events.json`.
//! - [`price_source`] / [`onchain`]: the two real, keyless public
//!   sources (DexScreener, public Solana RPC) a price path is built
//!   from — never CoinGecko/GeckoTerminal anywhere in this crate.
//! - [`real_path`]: ties the three above into one real
//!   [`replay::PricePath`] per trade.
//! - [`replay`]: the pure, deterministic step-through-real-points
//!   engine, and [`report`]'s aggregate stats.
//!
//! `src/bin/replay.rs` is the one binary that actually runs all of
//! this against live data and prints the comparison
//! `research/exit-policy-replay-2026-12-06.md` is built from.

#![forbid(unsafe_code)]

pub mod error;
pub mod onchain;
pub mod policy;
pub mod price_source;
pub mod real_path;
pub mod real_trades;
pub mod replay;
pub mod report;
pub mod trailing;

pub use error::{ExitPolicyError, ExitPolicyResult};
pub use policy::{ExitContext, ExitPolicy, ExitReason, FlatTpStopPolicy};
pub use trailing::TrailingStopTimeDecayPolicy;
