//! `evalkit`: backtester and strategy leaderboard for the paper-trading
//! and evaluation side. Replays recorded ticks through `papertrade`'s own
//! fill-simulation engine (never a second, parallel accounting model),
//! scores each run (net P&L, max drawdown, win rate, a Sharpe-like
//! ratio, trade count), ranks the results, and writes them to JSON and
//! SQLite. Ships two baseline strategies ([`strategies::BuyAndHold`],
//! [`strategies::MomentumThreshold`]) so the leaderboard has real
//! entries from the start.
//!
//! Per the owner's own stated gate for this product (see
//! `plans/memetrader.md`, 2026-11-16 "0.5 SOL to $100k" entry): real
//! money only ever goes to a strategy with a real paper-trading track
//! record over at least 7 days. This crate is the "track record" half of
//! that gate — it has no signer, no keystore, and no RPC send path
//! anywhere in its dependency tree, same as `papertrade`.

#![forbid(unsafe_code)]

pub mod error;
pub mod fixtures;
pub mod leaderboard;
pub mod metrics;
pub mod replay;
pub mod strategies;

pub use error::{EvalError, EvalResult};
pub use fixtures::{load_ticks_file, load_ticks_jsonl};
pub use leaderboard::{
    build as build_leaderboard, write_json, write_sqlite, Leaderboard, RankedScore,
};
pub use metrics::{score, StrategyScore};
pub use replay::{run_backtest, walk_forward_split, BacktestReport};
pub use strategies::{BuyAndHold, MomentumThreshold};
