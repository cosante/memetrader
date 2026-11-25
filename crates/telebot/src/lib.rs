//! `telebot`: a Telegram bot / terminal front-end over memetrader's
//! paper engine. **PAPER MODE ONLY** — this crate has no dependency
//! anywhere in its `Cargo.toml` on `keystore`, `signer`, `kill`,
//! `rpc`, `ix`, or `lander`, so it is structurally incapable of
//! reading a key, clearing the kill switch, or sending a real
//! transaction, not just policy-incapable. `/status`'s kill-switch
//! state comes from `memetrader-api`'s own `get_policy_public` route
//! (a `bool` field on `types::PublicPolicyView`) over plain HTTP via
//! `api_client.rs`, never from this crate opening the `kill` crate's
//! on-disk file itself.
//!
//! Fee/referral config is disclosed and read from `TELEBOT.toml`
//! (see `config.rs`) — never hardcoded. When `MEMETRADER_TELEGRAM_BOT_TOKEN`
//! is unset, `main.rs` runs the dry CLI harness (`dry_harness.rs`)
//! instead of opening a real connection, so this crate's behavior can
//! always be proven locally without an owner-supplied token.
//!
//! `/status`, `/pnl` and `/positions` read real paper-engine state from
//! a running `memetrader-api` server (`api_client.rs`, the same
//! read-only routes `apps/dashboard` already calls) — when no server
//! is reachable they say so plainly rather than fabricating a number.

#![forbid(unsafe_code)]

pub mod api_client;
pub mod commands;
pub mod config;
pub mod dry_harness;
pub mod error;
pub mod telegram_client;

pub use error::{TelebotError, TelebotResult};

use backtest::Tick;

/// Loads the bundled demo tick fixture (`testdata/ticks_demo.jsonl`),
/// or whatever `config.tick_fixture_path` names instead, if set.
pub fn load_demo_ticks(config: &config::TelebotConfig) -> TelebotResult<Vec<Tick>> {
    let path = config.tick_fixture_path.clone().unwrap_or_else(|| {
        concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/ticks_demo.jsonl").to_string()
    });
    Ok(backtest::load_ticks_jsonl(path)?)
}
