//! `shadow`: memetrader's shadow (paper) trading mode.
//!
//! A long-running process that watches the same free, keyless public
//! sources the TS live bot (`~/.padre-bot/bot.mjs`) watches —
//! DexScreener, Jupiter's `lite-api`, and pump.fun's own on-chain
//! bonding-curve accounts over public Solana RPC (see
//! [`sources`]) — runs this workspace's real `risk` crate safety gates
//! over every candidate, and opens **paper-only** positions through
//! `papertrade::PaperEngine` for everything that clears them. See
//! `README.md` for the full pipeline and the owner-facing runbook.
//!
//! # Never signs, never sends — proved three ways, not just claimed
//!
//! 1. **No dependency at all** on `signer`, `keystore`, `kill`,
//!    `lander`, or `ix` — this crate's own `Cargo.toml` names none of
//!    them, checked by `tests/no_send_capability.rs` reading the
//!    manifest itself (the same pattern `gecko_analytics` already
//!    established in this workspace), so there is no function in
//!    scope anywhere in this binary's dependency graph that could sign
//!    or broadcast a transaction even if a bug tried to call one.
//! 2. **Type-level**: the only execution path through this crate is
//!    [`strategy::PaperExitStrategy`] driving a
//!    `papertrade::PaperEngine` — a type whose own crate-level doc
//!    comment guarantees it "depends on no `signer`, no `keystore`,
//!    and no `rpc` send path. It cannot sign a transaction, hold a
//!    key, or broadcast anything." [`engine::ShadowEngine`] never
//!    constructs any other kind of broker.
//! 3. **Runtime-verified**: `tests/no_send_capability.rs` also runs a
//!    real scan-and-trade cycle against a mocked HTTP server with zero
//!    registered routes and asserts every single request the engine
//!    made was a plain read (`GET`, or a JSON-RPC `getAccountInfo`) —
//!    never a `sendTransaction`/`simulateTransaction`-shaped call —
//!    the same style of proof `apex`'s and `lander`'s own
//!    `paper_does_not_send`/`paper_no_http_order` tests already use for
//!    their own paper paths.

#![forbid(unsafe_code)]

pub mod engine;
pub mod error;
pub mod journal;
pub mod sources;
pub mod strategy;

pub use engine::{ShadowConfig, ShadowEngine};
pub use error::{ShadowError, ShadowResult};
// Re-exported from the real `exit_policy` crate (2026-12-06) — see
// that crate's own doc comment: this is the direct swap this crate's
// own doc comment above anticipated, not an adapter.
pub use exit_policy::{ExitContext, ExitPolicy, ExitReason, FlatTpStopPolicy};
pub use journal::{Journal, JournalEntry};
