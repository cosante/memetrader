//! `lander`: transaction landing. The one crate in this workspace that
//! actually takes an unsigned [`ix::compose::BuiltTx`], runs it through
//! [`simulate`] one more time, asks [`signer::SignerClient`] for a real
//! signature, and puts the resulting bytes on the wire — via a multi-RPC
//! race, via Jito, or both — then confirms and audits the outcome.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-14-lander.md` and
//! `plans/ss-2026-11-15/file-tree/14-lander.md` for the full spec this
//! crate implements.
//!
//! **The non-negotiable order, enforced by [`pipeline::run`], the one
//! place that calls every other step:**
//!
//! ```text
//! kill check -> idempotency claim -> policy caps -> sim -> sign -> send -> confirm -> audit
//! ```
//!
//! [`kill::KillSwitch::is_tripped`] and [`policy::Caps`] are both checked
//! *before* this crate ever asks [`signer::SignerClient`] for a
//! signature — a tripped switch or a capped request never reaches the
//! trust boundary that can actually produce a real signature. Nothing in
//! this crate reads, logs, or stores a key: every type that could even
//! theoretically reach that boundary is a public pubkey/signature string
//! already produced by `signer`, or a plain base64 transaction — see
//! `README.md`.
//!
//! **This crate deliberately does not depend on `cxx_hotpath` (FP-15, not
//! built yet).** See `src/hotpath.rs`.

#![forbid(unsafe_code)]

pub mod audit;
pub mod confirm;
mod error;
pub mod hotpath;
pub mod jito;
pub mod pipeline;
pub mod retry;
pub mod rpc_send;
pub mod tips;

pub use error::{LandError, LanderResult};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use solana_sdk::pubkey::Pubkey;

use types::{IdempotencyKey, Lamports, Mint, Mode, Venue};

/// One planned Jito tip + bundle/single-tx submission. Carries the raw
/// requested tip; [`tips::capped_tip`] is what actually clamps it to
/// [`policy::Caps::max_tip_lamports`] before anything is signed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JitoPlan {
    pub tip_lamports: Lamports,
    #[serde(with = "pubkey_as_string")]
    pub tip_account: Pubkey,
    /// `true` submits every landing attempt's transaction as a
    /// (today, single-transaction) bundle via `sendBundle`; `false`
    /// submits the one transaction via Jito's own `sendTransaction`
    /// passthrough, which still honors the tip instruction inside it.
    pub as_bundle: bool,
    /// e.g. `https://mainnet.block-engine.jito.wtf`.
    pub block_engine_url: String,
}

mod pubkey_as_string {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use solana_sdk::pubkey::Pubkey;
    use std::str::FromStr;

    pub fn serialize<S: Serializer>(value: &Pubkey, serializer: S) -> Result<S::Ok, S::Error> {
        value.to_string().serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Pubkey, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Pubkey::from_str(&raw).map_err(serde::de::Error::custom)
    }
}

/// How one land attempt should try to reach the network. Either, both,
/// or (in `Mode::Paper`/`Mode::Replay`) neither — `pipeline::run` never
/// sends regardless of this plan unless `mode.permits_live_send()`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RacePlan {
    /// Race this signed transaction across every healthy endpoint in the
    /// `rpc::Pool`, taking whichever accepts it first. See
    /// `rpc_send.rs` for why this is a genuine concurrent race, distinct
    /// from `rpc::Pool::send_transaction`'s sequential failover.
    pub rpc_race: bool,
    /// Also append a tip instruction and submit via Jito.
    pub jito: Option<JitoPlan>,
}

impl RacePlan {
    pub fn is_empty(&self) -> bool {
        !self.rpc_race && self.jito.is_none()
    }
}

/// One request to land an already-built, unsigned transaction.
#[derive(Debug, Clone)]
pub struct LandRequest {
    pub mode: Mode,
    /// Caller-chosen, stable across retries of the *same* logical
    /// attempt — see `retry.rs`.
    pub idempotency_key: IdempotencyKey,
    /// Which key `signer::SignerClient::sign` should sign with.
    pub key_id: String,
    /// The unsigned transaction `ix` (FP-13) built. `lander` only ever
    /// compiles this against a fresh blockhash and signs it — it never
    /// builds or edits a trade instruction itself.
    pub built_tx: ix::compose::BuiltTx,
    pub venue: Venue,
    pub mint: Mint,
    /// Trade notional, when known — threaded into `simulate::SimRequest`
    /// for its venue-fee-bps line and into `policy::Caps::permits_trade_size`.
    /// `None` only for an action with no spend-sized leg (should be rare
    /// for anything this crate is asked to land).
    pub spend_lamports: Option<Lamports>,
    pub expected_amount: u64,
    pub max_slippage_bps: u32,
    pub fees: simulate::FeePlan,
    pub honeypot_probe: Option<simulate::HoneypotProbe>,
    pub plan: RacePlan,
}

/// Outcome of one `Lander::land` call, serialized straight into
/// `audit::record`'s storage row. Every variant is exhaustive over "what
/// could have happened" — there is no catch-all `Other(String)`, so a
/// new way to fail forces a deliberate addition here instead of a
/// silently-unlabeled bucket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LandOutcome {
    /// `mode` did not permit a live send: the pipeline ran kill/policy
    /// checks and (if requested) simulation, but never asked `signer`
    /// for a signature and never made a send-shaped network call.
    DryRun { reason: String },
    /// The kill switch was tripped. Refused before idempotency claim,
    /// policy check, sim, sign, or send.
    KillStopped { reason: String },
    /// `policy::Caps` rejected this request's size/position count.
    /// Refused before sim, sign, or send.
    PolicyRejected { reason: String },
    /// A prior call already claimed this exact idempotency key; this is
    /// a replay, not a new attempt. `original_claimed_at` is when the
    /// first attempt ran.
    AlreadyClaimed { original_claimed_at: DateTime<Utc> },
    /// `simulate::Simulator::simulate` said this would not succeed.
    /// Refused before sign or send.
    SimRejected { reason: String },
    /// Signed and accepted over at least one requested path.
    Sent {
        rpc_signature: Option<String>,
        jito_bundle_id: Option<String>,
        jito_signature: Option<String>,
    },
    /// Signed, but every requested send path failed.
    SendFailed { reason: String },
}

impl LandOutcome {
    /// True only for [`LandOutcome::Sent`] — the one variant where a
    /// real signed transaction actually left this process.
    pub fn was_sent(&self) -> bool {
        matches!(self, LandOutcome::Sent { .. })
    }
}

/// The full, auditable result of one `Lander::land` call.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LandResult {
    pub idempotency_key: String,
    pub mode: Mode,
    pub venue: Venue,
    pub outcome: LandOutcome,
    /// Present whenever simulation actually ran (every path except
    /// `KillStopped`/`PolicyRejected`/`AlreadyClaimed`, which refuse
    /// before sim).
    pub sim: Option<simulate::SimReport>,
    /// Present only after a real send attempt that reached
    /// `confirm::wait_for_confirmation`.
    pub confirmation: Option<rpc::ConfirmationStatus>,
    pub landed_at: DateTime<Utc>,
}

/// Outcome of one concrete send attempt (RPC race and/or Jito),
/// independent of the kill/policy/sim gates `pipeline::run` already
/// applied before calling a [`SendStrategy`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SendOutcome {
    pub rpc_signature: Option<String>,
    pub jito_bundle_id: Option<String>,
    pub jito_signature: Option<String>,
    /// One entry per path that was attempted and failed — empty on full
    /// success; may be non-empty even when this struct's other fields
    /// are `Some`, if (for example) the RPC race succeeded while Jito
    /// failed.
    pub errors: Vec<String>,
}

impl SendOutcome {
    pub fn landed_anywhere(&self) -> bool {
        self.rpc_signature.is_some()
            || self.jito_bundle_id.is_some()
            || self.jito_signature.is_some()
    }
}

/// Something that can actually move an already-signed transaction toward
/// the network, according to a [`RacePlan`]. Implemented by
/// [`pipeline::DefaultSendStrategy`]; kept as a trait so a test can swap
/// in a fake without touching `pipeline::run`'s own gating logic.
#[async_trait]
pub trait SendStrategy: Send + Sync {
    async fn send(
        &self,
        mode: Mode,
        signed_tx_base64: &str,
        jito_signed_tx_base64: Option<&str>,
        plan: &RacePlan,
    ) -> LanderResult<SendOutcome>;
}

/// The one entry point `agents_runtime` (FP-33, not built yet) and any
/// MCP execute tool are expected to call to land a trade. Implemented by
/// [`pipeline::DefaultLander`].
#[async_trait]
pub trait Lander: Send + Sync {
    async fn land(&self, request: LandRequest) -> LanderResult<LandResult>;
}
