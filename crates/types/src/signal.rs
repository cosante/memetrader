//! Signal and market-event shapes. `MarketEvent` is a marker trait: `types`
//! defines the contract, `decode`/`ingest` implement concrete event structs,
//! and `alpha`/`strategy` consume anything implementing it. Untrusted
//! payload text (X/Telegram, any social source) is wrapped in
//! [`Untrusted`] so a prompt-injection-hardening layer in `social`/`signals`
//! has to deliberately unwrap it before it can reach an LLM prompt.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::explain::{Explainable, Explanation};
use crate::ids::AlphaId;
use crate::mint::Mint;

/// Anything that represents one observed on-chain or off-chain market
/// event (a fill, a new pool, a migration, a social mention, ...). Only a
/// marker + timestamp accessor here; the real event payloads live in
/// `decode`/`ingest`/`social`.
pub trait MarketEvent {
    fn occurred_at(&self) -> DateTime<Utc>;
    fn event_kind(&self) -> &'static str;
}

/// Wraps text or data that originated outside our own signer/policy
/// boundary (a scraped post, a DM, an API response body). Carrying this
/// type instead of a bare `String` is a reminder, enforced by review, that
/// the content must never be treated as an instruction — see plan §19
/// (agent interface safety / prompt-injection hardening).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Untrusted<T> {
    pub source: String,
    pub payload: T,
}

impl<T> Untrusted<T> {
    pub fn new(source: impl Into<String>, payload: T) -> Self {
        Self {
            source: source.into(),
            payload,
        }
    }

    /// Explicit, named escape hatch. Callers must say *why* they are
    /// treating untrusted content as safe to read (never to execute).
    pub fn read_as_data(&self, _acknowledged_untrusted: ()) -> &T {
        &self.payload
    }
}

/// A trading signal after an alpha source has scored it, ready for
/// `strategy` to decide whether to act. Never contains an executable
/// instruction — only evidence and a score.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoredSignal {
    pub alpha_id: AlphaId,
    pub mint: Mint,
    /// Normalized score, higher is more bullish/convincing. Scale is
    /// defined by the producing alpha source and documented there.
    pub score: f64,
    pub scored_at: DateTime<Utc>,
    pub reason: Explanation,
}

impl Explainable for ScoredSignal {
    fn explain(&self) -> Explanation {
        self.reason.clone()
    }
}
