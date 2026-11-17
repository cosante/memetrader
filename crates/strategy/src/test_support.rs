//! Shared `#[cfg(test)]`-only fixtures for building a minimal, real
//! [`StrategyContext`] in every strategy module's own unit tests,
//! without any network, key, or signer access. Only compiled under
//! `#[cfg(test)]` (declared that way in `lib.rs`) — never part of this
//! crate's real public API.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use chrono::Utc;
use decode::PumpCurve;
use ingest::TradeUpdate;
use risk::RiskScore;
use types::{AlphaId, Mint, Mode, UsdMicros};

use crate::context::PerpQuote;
use crate::{EngineConfig, StrategyContext};

pub struct Fixture {
    pub positions: Arc<positions::DefaultPositionManager>,
    pub portfolio: portfolio::DefaultPortfolio,
    pub policy: policy::Policy,
    pub candidate_mints: Vec<Mint>,
    pub prices_usd: HashMap<Mint, f64>,
    pub price_history_usd: HashMap<Mint, Vec<f64>>,
    pub curves: HashMap<Mint, PumpCurve>,
    pub risk_scores: HashMap<Mint, RiskScore>,
    pub recent_trades: Vec<TradeUpdate>,
    pub copy_allowlist: BTreeSet<String>,
    pub perp_quotes: BTreeMap<String, PerpQuote>,
    pub alpha_scores: BTreeMap<AlphaId, HashMap<Mint, f64>>,
    pub kill_tripped: bool,
}

impl Fixture {
    pub fn new() -> Self {
        let positions = Arc::new(positions::DefaultPositionManager::new());
        let portfolio = portfolio::DefaultPortfolio::new(
            positions.clone(),
            UsdMicros::from_usd(1_000.0).unwrap(),
        );
        let policy = policy::Policy {
            mode: Mode::Paper,
            kill_switch_path: PathBuf::from("kill.flag"),
            caps: policy::Caps::conservative_default(),
            venues: Default::default(),
            budget: Default::default(),
            flags: Default::default(),
            quotas: Default::default(),
            votes: Default::default(),
        };

        Self {
            positions,
            portfolio,
            policy,
            candidate_mints: Vec::new(),
            prices_usd: HashMap::new(),
            price_history_usd: HashMap::new(),
            curves: HashMap::new(),
            risk_scores: HashMap::new(),
            recent_trades: Vec::new(),
            copy_allowlist: BTreeSet::new(),
            perp_quotes: BTreeMap::new(),
            alpha_scores: BTreeMap::new(),
            kill_tripped: false,
        }
    }

    pub fn with_kill_tripped(mut self, tripped: bool) -> Self {
        self.kill_tripped = tripped;
        self
    }

    pub fn context<'a>(&'a self, config: &'a EngineConfig) -> StrategyContext<'a> {
        StrategyContext {
            now: Utc::now(),
            engine_config: config,
            portfolio: &self.portfolio,
            positions: self.positions.as_ref(),
            policy: &self.policy,
            kill_tripped: self.kill_tripped,
            candidate_mints: &self.candidate_mints,
            prices_usd: &self.prices_usd,
            price_history_usd: &self.price_history_usd,
            curves: &self.curves,
            risk_scores: &self.risk_scores,
            recent_trades: &self.recent_trades,
            copy_allowlist: &self.copy_allowlist,
            perp_quotes: &self.perp_quotes,
            alpha_scores: &self.alpha_scores,
        }
    }
}
