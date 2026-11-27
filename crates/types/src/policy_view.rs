//! The read-only shape of policy that is safe to hand to an MCP tool, the
//! dashboard, or a log line. The real `policy` crate owns mutation and
//! persistence; this crate only defines the shape and guarantees, by
//! construction, that it carries no secret.
//!
//! Per DECISIONS.md items 4 and 9: caps are owner-configurable settings,
//! not hardcoded gates, but no MCP tool may ever raise them or read a key —
//! this type is the proof surface: it is `Clone`, loggable, and
//! serializable precisely because it is guaranteed secret-free.

use serde::{Deserialize, Serialize};

use crate::mode::Mode;
use crate::money::Lamports;

/// MEME-3: the single source of truth for the owner's conservative
/// starting risk caps, per `DECISIONS.md` item 4 ("owner to confirm").
/// Both [`PublicPolicyView::conservative_default`] (this crate) and
/// `policy::Caps::conservative_default` (the `policy` crate, which
/// already depends on `types` — not the other way around, so `types`
/// cannot call into `policy` without a dependency cycle) read these
/// four constants instead of each separately hardcoding the same
/// numbers. `policy::Caps` has two further fields
/// (`max_slippage_bps`/`max_tip_lamports`) with no `PublicPolicyView`
/// counterpart; those stay defined solely in `policy::caps`.
pub const DEFAULT_MAX_LAMPORTS_PER_TRADE: Lamports = Lamports(10_000_000); // 0.01 SOL
pub const DEFAULT_MAX_DAILY_LOSS_LAMPORTS: Lamports = Lamports(100_000_000); // 0.1 SOL
pub const DEFAULT_MAX_OPEN_POSITIONS: u32 = 3;
pub const DEFAULT_MAX_LAUNCHES_PER_DAY: u32 = 0;

/// Caps and flags, with no key material, no signer handle, and no path to
/// any secret store. Safe to serialize into a log line, an MCP tool
/// response, or the dashboard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PublicPolicyView {
    pub mode: Mode,
    pub max_lamports_per_trade: Lamports,
    pub max_daily_loss_lamports: Lamports,
    pub max_open_positions: u32,
    pub max_launches_per_day: u32,
    pub kill_switch_engaged: bool,
    /// Public-facing lines gated off by default per DECISIONS.md item 5:
    /// public launches, sharing calls publicly, paid groups, copy-trade
    /// subscriptions, data/signal sales, Cosante sponsorships.
    pub public_facing_lines_enabled: Vec<String>,
}

impl PublicPolicyView {
    /// Conservative built-in default, matching DECISIONS.md item 4
    /// ("owner to confirm"): 0.01 SOL/trade, 0.1 SOL daily loss, 3 open
    /// positions, zero launches/day, kill switch engaged, nothing
    /// public-facing on. Real values always come from `policy`/`POLICY.md`;
    /// this exists so callers never have to invent a fallback themselves.
    pub fn conservative_default() -> Self {
        Self {
            mode: Mode::Paper,
            max_lamports_per_trade: DEFAULT_MAX_LAMPORTS_PER_TRADE,
            max_daily_loss_lamports: DEFAULT_MAX_DAILY_LOSS_LAMPORTS,
            max_open_positions: DEFAULT_MAX_OPEN_POSITIONS,
            max_launches_per_day: DEFAULT_MAX_LAUNCHES_PER_DAY,
            kill_switch_engaged: true,
            public_facing_lines_enabled: Vec::new(),
        }
    }
}
