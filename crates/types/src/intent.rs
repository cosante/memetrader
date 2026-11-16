//! Intent envelopes: the typed requests an agent produces and a downstream
//! crate (`ix`, `lander`, `launch`, `social`) turns into a real action,
//! always gated by `risk`, `policy`, `signer`, and the kill switch. This
//! crate only defines the shape; it never builds instructions or sends
//! anything.

use serde::{Deserialize, Serialize};
use solana_pubkey::Pubkey;

use crate::agent::AgentId;
use crate::explain::{Explainable, Explanation, Reason};
use crate::idempotency::{HasIdempotencyKey, IdempotencyKey};
use crate::ids::IntentId;
use crate::mint::Mint;
use crate::mode::Mode;
use crate::money::{Lamports, UsdMicros};
use crate::side::{ReduceOnly, Side};
use crate::venue::Venue;

/// A spot buy/sell on a DEX or launch venue (Pump, PumpSwap, Jupiter,
/// Raydium, Meteora).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TradeIntent {
    pub id: IntentId,
    pub agent: AgentId,
    pub mode: Mode,
    pub venue: Venue,
    pub mint: Mint,
    pub side: Side,
    /// Lamports the agent wants to spend (buy) or lamports-equivalent floor
    /// to accept (sell); exact semantics are fixed per-venue in `ix`.
    pub amount_lamports: Lamports,
    pub max_slippage_bps: u32,
    pub reason: Explanation,
}

impl HasIdempotencyKey for TradeIntent {
    fn idempotency_key(&self) -> IdempotencyKey {
        IdempotencyKey::new(format!("trade:{}", self.id)).expect("uuid-based key is non-empty")
    }
}

impl Explainable for TradeIntent {
    fn explain(&self) -> Explanation {
        self.reason.clone()
    }
}

/// A perp order on ApeX Omni (see DECISIONS.md item 3 — never any other
/// "Apex"-named venue).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PerpIntent {
    pub id: IntentId,
    pub agent: AgentId,
    pub mode: Mode,
    pub venue: Venue,
    pub symbol: String,
    pub side: Side,
    pub notional_usd: UsdMicros,
    pub leverage: f64,
    pub reduce_only: ReduceOnly,
    pub reason: Explanation,
}

impl PerpIntent {
    /// Sanity check independent of any live caps: this type alone should
    /// never represent an order on a venue other than ApeX Omni.
    pub fn is_well_formed(&self) -> bool {
        self.venue.is_perp_venue() && self.leverage.is_finite() && self.leverage > 0.0
    }
}

impl HasIdempotencyKey for PerpIntent {
    fn idempotency_key(&self) -> IdempotencyKey {
        IdempotencyKey::new(format!("perp:{}", self.id)).expect("uuid-based key is non-empty")
    }
}

impl Explainable for PerpIntent {
    fn explain(&self) -> Explanation {
        self.reason.clone()
    }
}

/// A request to launch a token on a pad. Per DECISIONS.md item 2, the first
/// pad is pump.fun; `launchpad` stays a free-form venue so later pads don't
/// require a breaking type change. Default SpendGuard `max_launches_per_day`
/// is 0 until the owner raises it; this type has no opinion on that limit,
/// it is enforced by `policy`/`risk`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LaunchIntent {
    pub id: IntentId,
    pub agent: AgentId,
    pub mode: Mode,
    pub launchpad: Venue,
    pub name: String,
    pub symbol: String,
    pub initial_buy_lamports: Lamports,
    /// If true, the launch is or will be marketed to other people. Per
    /// DECISIONS.md items 2 and 5, that triggers the public-facing
    /// disclosure note in the plan; this flag only records the fact.
    pub is_public: bool,
    pub reason: Explanation,
}

impl HasIdempotencyKey for LaunchIntent {
    fn idempotency_key(&self) -> IdempotencyKey {
        IdempotencyKey::new(format!("launch:{}", self.id)).expect("uuid-based key is non-empty")
    }
}

impl Explainable for LaunchIntent {
    fn explain(&self) -> Explanation {
        self.reason.clone()
    }
}

/// A request to post somewhere public (X, Telegram, Cosante, ...). Per
/// DECISIONS.md items 6 and 7, this is a public-facing action and stays off
/// until policy turns it on; this crate only models the shape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PostIntent {
    pub id: IntentId,
    pub agent: AgentId,
    pub mode: Mode,
    pub channel: String,
    pub body: String,
    /// True if the post mentions or implies a trade, a call, or a specific
    /// mint — those carry the call-sharing compliance note in plan §18.
    pub is_trade_related: bool,
    pub reason: Explanation,
}

impl HasIdempotencyKey for PostIntent {
    fn idempotency_key(&self) -> IdempotencyKey {
        IdempotencyKey::new(format!("post:{}", self.id)).expect("uuid-based key is non-empty")
    }
}

impl Explainable for PostIntent {
    fn explain(&self) -> Explanation {
        self.reason.clone()
    }
}

/// A key/account byte pattern sometimes needed for logs or lander retries
/// without re-deriving a `Pubkey`'s raw bytes every time.
pub fn pubkey_reason(label: &str, key: &Pubkey) -> Reason {
    Reason::new("account", format!("{label}={key}"))
}
