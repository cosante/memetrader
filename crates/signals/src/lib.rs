//! `signals`: ingests X and Telegram as untrusted data, lints for
//! prompt-injection attempts, and scores items to a number plus tags.
//! Signals inform `alpha`'s social feature (via
//! [`score::to_social_score_input`]); they never drive the signer —
//! there is no type or function anywhere in this crate that turns raw
//! social text into a `types::TradeIntent`.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-26-signals.md` for the full
//! spec this crate implements.
//!
//! This crate never reads or logs a key, never clears the kill switch,
//! and never exposes an MCP tool that raises a cap.

#![forbid(unsafe_code)]

pub mod allowlist;
mod error;
pub mod fence;
pub mod lint;
pub mod score;
pub mod telegram;
pub mod x;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub use error::{SignalError, SignalResult};
pub use fence::FencedText;
pub use lint::LintHit;
pub use score::ScoredItem;

/// One raw item pulled from X or Telegram, before fencing or scoring.
/// Carries `body` as plain text deliberately — it is this crate's own
/// job to fence it (via [`fence::fence`]) before any scoring or
/// linting touches it; a `RawItem` on its own makes no claim about
/// trust.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawItem {
    pub source: String,
    pub external_id: String,
    pub body: String,
    pub observed_at: DateTime<Utc>,
}

/// Anything that can fetch a batch of [`RawItem`]s from one source.
/// Implemented by [`x::XSource`] and [`telegram::TelegramSource`].
/// Object-safe, the same convention `storage::Store`/
/// `positions::PositionManager` already use.
pub trait SignalIngest {
    fn source_name(&self) -> &'static str;
    fn pull(&self) -> SignalResult<Vec<RawItem>>;
}

/// Scans a piece of already-fenced text for known injection phrases.
/// Implemented by [`lint::KeywordLinter`].
pub trait InjectionLinter {
    fn scan(&self, text: &str) -> Vec<LintHit>;
}

/// A minimal HTTP GET abstraction so [`x::XSource`]/
/// [`telegram::TelegramSource`] never open a real socket themselves —
/// a caller supplies a real client (e.g. a thin `reqwest`-backed one
/// in the owning binary) or, in tests, a fixture. Returns the response
/// body as a string, or a plain string error (this crate has no
/// opinion on HTTP status-code semantics beyond "it worked" or "it
/// didn't" — a real client impl surfaces richer detail in that string).
pub trait HttpGet {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<String, String>;
}
