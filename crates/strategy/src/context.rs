//! [`StrategyContext`]: everything a [`crate::Strategy`] reads to
//! decide whether to emit a signal. Every field is a read-only view —
//! no key, no signer, no kill-switch handle (only a plain
//! already-computed `kill_tripped: bool`, so this crate never has to
//! depend on `kill` itself).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{DateTime, Utc};
use decode::PumpCurve;
use ingest::TradeUpdate;
use risk::RiskScore;
use types::{AlphaId, Mint};

use crate::EngineConfig;

/// A perp quote this crate's own `perp_basis` strategy reads — no
/// venue client lives in this crate, a caller hands in whatever it
/// already fetched from `apex`/`venues`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PerpQuote {
    pub perp_price_usd: f64,
    pub funding_rate_bps: i64,
}

#[allow(clippy::too_many_arguments)]
pub struct StrategyContext<'a> {
    pub now: DateTime<Utc>,
    pub engine_config: &'a EngineConfig,
    pub portfolio: &'a dyn portfolio::PortfolioView,
    pub positions: &'a dyn positions::PositionManager,
    pub policy: &'a dyn policy::PolicySnapshot,
    /// Already-computed by the caller from a real `kill::KillSwitch`
    /// read, outside this crate — see `kill_hook.rs`.
    pub kill_tripped: bool,
    /// Mints this tick is actually considering; every other map below
    /// may or may not have an entry for a given mint, and a strategy
    /// should only ever iterate this list, never guess a mint out of
    /// thin air.
    pub candidate_mints: &'a [Mint],
    pub prices_usd: &'a HashMap<Mint, f64>,
    /// Short-horizon price history, oldest first, for `momentum`/
    /// `mean_revert`/`alpha::features::vol`-shaped reads.
    pub price_history_usd: &'a HashMap<Mint, Vec<f64>>,
    pub curves: &'a HashMap<Mint, PumpCurve>,
    pub risk_scores: &'a HashMap<Mint, RiskScore>,
    pub recent_trades: &'a [TradeUpdate],
    pub copy_allowlist: &'a BTreeSet<String>,
    pub perp_quotes: &'a BTreeMap<String, PerpQuote>,
    /// Current score per `(alpha candidate id, mint)`, already computed
    /// upstream (by `alpha::experiments`/`alpha::publish` plumbing) —
    /// `promoted.rs` reads this rather than re-scoring anything itself.
    pub alpha_scores: &'a BTreeMap<AlphaId, HashMap<Mint, f64>>,
}

impl<'a> StrategyContext<'a> {
    pub fn price_of(&self, mint: Mint) -> Option<f64> {
        self.prices_usd.get(&mint).copied()
    }
}
