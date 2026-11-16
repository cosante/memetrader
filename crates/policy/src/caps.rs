//! Caps: per-trade, daily loss, max positions, slippage, tip, launches —
//! owner-set, freely raised (or lowered) by the owner only. Per
//! `DECISIONS.md` item 9: "Risk caps remain, but they are permissive
//! owner-configurable settings, not architecture gates." Nothing in this
//! crate, or anywhere downstream, enforces a cap other than by reading
//! these values — there is no hardcoded ceiling anywhere.

use serde::{Deserialize, Serialize};
use types::Lamports;

/// Owner-set risk caps. Defaults match `DECISIONS.md` item 4's
/// "default tiny-live caps (owner to confirm)" — the same numbers
/// `types::PublicPolicyView::conservative_default` already uses, so a
/// freshly loaded policy with no `[caps]` section at all behaves
/// identically to that crate's built-in fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Caps {
    pub max_lamports_per_trade: Lamports,
    pub max_daily_loss_lamports: Lamports,
    pub max_open_positions: u32,
    /// Maximum acceptable slippage, in basis points (1 bps = 0.01%).
    pub max_slippage_bps: u32,
    pub max_tip_lamports: Lamports,
    /// `DECISIONS.md` item 2: default 0, the owner raises it.
    pub max_launches_per_day: u32,
}

impl Caps {
    /// `DECISIONS.md` item 4: 0.01 SOL/trade, 0.1 SOL daily loss, 3 open
    /// positions, 0 launches/day. Slippage and tip are this crate's own
    /// conservative starting point (not named in `DECISIONS.md`),
    /// chosen to be small enough to never be the owner's binding
    /// constraint until they explicitly raise it.
    pub fn conservative_default() -> Self {
        Self {
            max_lamports_per_trade: Lamports(10_000_000), // 0.01 SOL
            max_daily_loss_lamports: Lamports(100_000_000), // 0.1 SOL
            max_open_positions: 3,
            max_slippage_bps: 100,                 // 1%
            max_tip_lamports: Lamports(1_000_000), // 0.001 SOL
            max_launches_per_day: 0,
        }
    }

    pub fn permits_trade_size(&self, lamports: Lamports) -> bool {
        lamports.0 <= self.max_lamports_per_trade.0
    }

    pub fn permits_open_positions(&self, current_open: u32) -> bool {
        current_open < self.max_open_positions
    }

    pub fn permits_launch_count(&self, launches_today: u32) -> bool {
        launches_today < self.max_launches_per_day
    }
}

impl Default for Caps {
    fn default() -> Self {
        Self::conservative_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conservative_default_matches_decisions_md_item_4() {
        let caps = Caps::conservative_default();
        assert_eq!(caps.max_lamports_per_trade, Lamports(10_000_000));
        assert_eq!(caps.max_daily_loss_lamports, Lamports(100_000_000));
        assert_eq!(caps.max_open_positions, 3);
        assert_eq!(caps.max_launches_per_day, 0);
    }

    #[test]
    fn permits_trade_size_is_inclusive_of_the_cap() {
        let caps = Caps::conservative_default();
        assert!(caps.permits_trade_size(caps.max_lamports_per_trade));
        assert!(!caps.permits_trade_size(Lamports(caps.max_lamports_per_trade.0 + 1)));
    }

    #[test]
    fn permits_open_positions_is_exclusive_of_the_cap() {
        let caps = Caps::conservative_default();
        assert!(caps.permits_open_positions(caps.max_open_positions - 1));
        assert!(!caps.permits_open_positions(caps.max_open_positions));
    }

    #[test]
    fn zero_launches_per_day_default_permits_no_launches() {
        let caps = Caps::conservative_default();
        assert!(!caps.permits_launch_count(0));
    }
}
