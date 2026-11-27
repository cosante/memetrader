//! `types`: shared domain types for every memetrader crate. Modes, intents,
//! P&L, agent ids, venues, money. **No I/O.** If a change to this crate
//! needs a network call, a file read, or a signer handle, it belongs in a
//! different crate.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-01-types.md` and
//! `plans/ss-2026-11-15/file-tree/01-types.md` for the full spec this crate
//! implements.

#![forbid(unsafe_code)]

mod agent;
mod error;
mod explain;
mod hash;
mod idempotency;
mod ids;
mod intent;
mod mint;
mod mode;
mod money;
mod pnl;
mod policy_view;
mod position;
mod result;
mod side;
mod signal;
mod time;
mod venue;

pub use agent::AgentId;
pub use error::{TypesError, TypesResult};
pub use explain::{Explainable, Explanation, Reason};
pub use hash::{hash_intent, IntentHash};
pub use idempotency::{HasIdempotencyKey, IdempotencyKey};
pub use ids::{AlphaId, IntentId, StrategyId, VoteId};
pub use intent::{pubkey_reason, LaunchIntent, PerpIntent, PostIntent, TradeIntent};
pub use mint::{Mint, TokenProgramKind};
pub use mode::Mode;
pub use money::{AccountLamports, Lamports, MoneyLike, TokenAmount, UsdMicros};
pub use pnl::{FailedTxCost, FeeLine, Fill, PnlSnapshot, TipLine};
pub use policy_view::{
    PublicPolicyView, DEFAULT_MAX_DAILY_LOSS_LAMPORTS, DEFAULT_MAX_LAMPORTS_PER_TRADE,
    DEFAULT_MAX_LAUNCHES_PER_DAY, DEFAULT_MAX_OPEN_POSITIONS,
};
pub use position::{average_in, Position, PositionId};
pub use result::{SimulationOutcome, ToolResult};
pub use side::{ReduceOnly, Side};
pub use signal::{MarketEvent, ScoredSignal, Untrusted};
pub use time::{format_istanbul, to_istanbul, ExchangeTimestamp, ISTANBUL_UTC_OFFSET_SECONDS};
pub use venue::Venue;
