//! An optional small live canary: once a candidate is promoted to
//! `types::Mode::Live`, it runs first inside a tight, owner-set notional
//! and trade-count cap — still subject to `policy::Caps`/the kill switch
//! upstream, this module only adds a second, promotion-specific ceiling
//! on top. This module never raises a cap itself; it only compares a
//! caller-supplied cap against caller-supplied progress and says whether
//! the canary is still inside it.

use serde::{Deserialize, Serialize};

/// The ceiling a freshly promoted strategy must stay inside before it is
/// trusted with the slot's normal (non-canary) size.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LiveCanary {
    pub max_notional_usd_micros: types::UsdMicros,
    pub max_trades: u64,
}

impl Default for LiveCanary {
    /// $20 and 10 trades — enough to prove the strategy survives real
    /// fills and real fees without risking real size on day one.
    fn default() -> Self {
        Self {
            max_notional_usd_micros: types::UsdMicros::from_usd(20.0)
                .unwrap_or(types::UsdMicros::ZERO),
            max_trades: 10,
        }
    }
}

/// Running tally of what a live canary has actually spent/traded so far,
/// fed in by the caller (`agents_runtime`/`ops`, not built here).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CanaryProgress {
    pub trades_so_far: u64,
    pub notional_used_usd_micros: types::UsdMicros,
}

impl CanaryProgress {
    pub const NONE: CanaryProgress = CanaryProgress {
        trades_so_far: 0,
        notional_used_usd_micros: types::UsdMicros::ZERO,
    };
}

impl LiveCanary {
    /// `true` while there is still room in both the trade-count and the
    /// notional ceiling. `false` the moment either ceiling is reached —
    /// the canary graduates (or is rolled back) outside this module.
    pub fn within_caps(&self, progress: &CanaryProgress) -> bool {
        progress.trades_so_far < self.max_trades
            && progress.notional_used_usd_micros.0 < self.max_notional_usd_micros.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_progress_is_within_caps() {
        let canary = LiveCanary::default();
        assert!(canary.within_caps(&CanaryProgress::NONE));
    }

    #[test]
    fn hitting_the_trade_cap_is_outside_caps() {
        let canary = LiveCanary::default();
        let progress = CanaryProgress {
            trades_so_far: canary.max_trades,
            notional_used_usd_micros: types::UsdMicros::ZERO,
        };
        assert!(!canary.within_caps(&progress));
    }

    #[test]
    fn hitting_the_notional_cap_is_outside_caps() {
        let canary = LiveCanary::default();
        let progress = CanaryProgress {
            trades_so_far: 0,
            notional_used_usd_micros: canary.max_notional_usd_micros,
        };
        assert!(!canary.within_caps(&progress));
    }
}
