//! `gecko_analytics`: standalone long-tail market analytics on live
//! CoinGecko Onchain DEX data for Solana pools.
//!
//! Built for Superteam Earn's **Long Tail** hackathon (CoinGecko API +
//! Solana, 2026-12-01..15), **Analytics, Data & Media track** — a
//! second, deliberately separate entry alongside `memetrader`'s own
//! Trading-track submission (see `SUBMISSION-DRAFT.md` at the repo
//! root for Trading, and `SUBMISSION-DRAFT-ANALYTICS.md` for this
//! crate). This crate is read-only research/reporting: it holds no
//! wallet, no signer, no keystore, and places no trade — it cannot
//! depend on `signer`/`keystore`/`kill` even by accident, because it
//! does not depend on them at all (see `Cargo.toml`).
//!
//! ## What it does
//! 1. Calls CoinGecko's free, public Onchain DEX API
//!    (`GET /onchain/networks/{network}/trending_pools`) for real,
//!    live Solana pool data — no API key required at this tier; an
//!    optional `COINGECKO_API_KEY` (the free Analyst plan every
//!    registered builder can claim) is used automatically if present
//!    (see `client.rs`).
//! 2. Parses each pool into a [`pool::PoolSnapshot`], tolerant of
//!    missing fields (`pool.rs`).
//! 3. Scores each pool with a deterministic, fully-documented
//!    long-tail risk formula — no LLM, no learned weights
//!    (`score::LongTailScore`, see its own doc comment for the exact
//!    formula).
//! 4. Renders the scored pools into a markdown report for a human and
//!    a JSON report for an agent, built from one in-memory value so
//!    the two can never disagree (`report::LongTailReport`).
//!
//! Run it for real: `cargo run -p gecko_analytics --bin
//! longtail_analytics` (see `src/bin/longtail_analytics.rs`).

#![forbid(unsafe_code)]

pub mod client;
pub mod coin_market;
pub mod coin_score;
pub mod error;
pub mod pool;
pub mod report;
pub mod score;
pub mod token_market;

pub use client::{ContractPriceVsAth, GeckoClient};
pub use coin_market::CoinMarketSnapshot;
pub use coin_score::LongTailCoinScore;
pub use error::{GeckoError, GeckoResult};
pub use pool::PoolSnapshot;
pub use report::{CoinMarketLongTailReport, LongTailReport};
pub use score::LongTailScore;
pub use token_market::{fetch_token_market, TokenMarket, ATTRIBUTION};
