//! `papertrade`: a paper-trading engine that consumes read-only public
//! price/pool data (live or replayed) and simulates fills with realistic
//! fees, slippage, and failed-transaction rates. Built for the owner's
//! "0.5 SOL to $100k" goal's own stated gate: real money only ever goes to
//! a strategy with a real paper-trading track record, so this crate's
//! numbers have to be honest, not optimistic.
//!
//! **Hard boundary, enforced by dependency choice, not just a comment:**
//! this crate depends on no `signer`, no `keystore`, and no `rpc` send
//! path. It cannot sign a transaction, hold a key, or broadcast anything —
//! the only network call anywhere in this crate is a plain, keyless GET
//! against a public price endpoint in [`feed::JupiterPriceFeed`].
//!
//! `evalkit` (backtester + leaderboard, in the same workspace) depends on
//! this crate to replay recorded ticks through the same fill-simulation
//! code paper trading uses live, so a backtest and a live paper run are
//! never scored by two different cost models.

#![forbid(unsafe_code)]

mod account;
mod costs;
mod engine;
mod error;
mod feed;
mod strategy;

pub use account::PaperAccount;
pub use costs::{CostModel, FillOutcome};
pub use engine::PaperEngine;
pub use error::{PaperError, PaperResult};
pub use feed::{FixtureFeed, JupiterPriceFeed, MarketTick, PriceFeed};
pub use strategy::{AccountView, SimpleLiveMomentum, Strategy, StrategyAction};
