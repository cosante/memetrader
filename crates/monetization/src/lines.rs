//! [`Line`]: every revenue line named in
//! `plans/ss-2026-11-15/monetization-map.md`'s "Map at a glance" table,
//! typed. Six of the eleven map 1:1 onto one of
//! `policy::MonetizationFlags`' six off-by-default booleans; the other
//! five (the core engine's own trading P&L and creator fees, Cosante's
//! always-on educational drafts, referral tracking, and airdrop/points
//! farming) are gated by a different crate entirely (`policy::Caps`,
//! `referrals::RateSource`, `airdrop::CampaignRunner`) — never a
//! `MonetizationFlags` field, so [`Line::is_enabled`] correctly reports
//! them as always on from this crate's own point of view.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use policy::MonetizationFlags;

/// One row of `monetization-map.md`'s revenue-line table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Line {
    /// Map row 1: the core engine's spot (and later perp) P&L.
    TradingPnl,
    /// Map row 2: creator fees from our own launches.
    CreatorFees,
    /// Map row 3 (drafts half): @cosanteshills educational/opinion
    /// posts — always allowed to draft, never gated by a monetization
    /// flag (gated instead by `social::MonetizationFlags`-independent
    /// draft-only default, and by `policy::flags::share_calls_publicly_enabled`
    /// for the "live calls" half, see [`Line::ShareCallsPublicly`]).
    CosanteOpinions,
    /// Map row 3 (live-calls half): sharing a call publicly, live, not
    /// as an educational draft.
    ShareCallsPublicly,
    /// A public token launch marketed to other people (distinct from a
    /// private/owner-only create, which `launch::cap` already gates by
    /// `policy::Caps::max_launches_per_day`).
    PublicTokenLaunchPromo,
    /// Map row 4: disclosed KOL / paid-promo / sponsorships.
    DisclosedSponsorship,
    /// Map row 5: paid groups. Other people's money.
    PaidGroups,
    /// Map row 6: platform referral/affiliate programs.
    Referrals,
    /// Map row 7: copy-trade subscriptions. Other people's money.
    CopyTradeSubscriptions,
    /// Map row 8: airdrop and points farming.
    AirdropFarming,
    /// Map row 9: selling data/signal access. Other people's money.
    SignalsSale,
}

impl Line {
    pub fn as_str(self) -> &'static str {
        match self {
            Line::TradingPnl => "trading_pnl",
            Line::CreatorFees => "creator_fees",
            Line::CosanteOpinions => "cosante_opinions",
            Line::ShareCallsPublicly => "share_calls_publicly",
            Line::PublicTokenLaunchPromo => "public_token_launch_promo",
            Line::DisclosedSponsorship => "disclosed_sponsorship",
            Line::PaidGroups => "paid_groups",
            Line::Referrals => "referrals",
            Line::CopyTradeSubscriptions => "copy_trade_subscriptions",
            Line::AirdropFarming => "airdrop_farming",
            Line::SignalsSale => "signals_sale",
        }
    }

    /// Per `monetization-map.md`'s own "Off. Other people's money."
    /// rows (5, 7, 9) — the three lines that take money from strangers,
    /// not the owner's own funds.
    pub fn is_other_peoples_money(self) -> bool {
        matches!(
            self,
            Line::PaidGroups | Line::CopyTradeSubscriptions | Line::SignalsSale
        )
    }

    /// Whether `flags` currently permits this line. The five lines
    /// gated by something other than `MonetizationFlags` (see this
    /// module's own doc comment) always report `true` here — their
    /// real gate lives in the crate that actually owns it, not in
    /// this one.
    pub fn is_enabled(self, flags: &MonetizationFlags) -> bool {
        match self {
            Line::TradingPnl
            | Line::CreatorFees
            | Line::CosanteOpinions
            | Line::Referrals
            | Line::AirdropFarming => true,
            Line::ShareCallsPublicly => flags.share_calls_publicly_enabled,
            Line::PublicTokenLaunchPromo => flags.public_token_launch_enabled,
            Line::DisclosedSponsorship => flags.cosante_sponsorships_enabled,
            Line::PaidGroups => flags.paid_groups_enabled,
            Line::CopyTradeSubscriptions => flags.copy_trade_subscriptions_enabled,
            Line::SignalsSale => flags.data_signal_sales_enabled,
        }
    }
}

impl fmt::Display for Line {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Line {
    type Err = crate::error::MonetizationError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "trading_pnl" => Ok(Line::TradingPnl),
            "creator_fees" => Ok(Line::CreatorFees),
            "cosante_opinions" => Ok(Line::CosanteOpinions),
            "share_calls_publicly" => Ok(Line::ShareCallsPublicly),
            "public_token_launch_promo" => Ok(Line::PublicTokenLaunchPromo),
            "disclosed_sponsorship" => Ok(Line::DisclosedSponsorship),
            "paid_groups" => Ok(Line::PaidGroups),
            "referrals" => Ok(Line::Referrals),
            "copy_trade_subscriptions" => Ok(Line::CopyTradeSubscriptions),
            "airdrop_farming" => Ok(Line::AirdropFarming),
            "signals_sale" => Ok(Line::SignalsSale),
            other => Err(crate::error::MonetizationError::UnknownLine(
                other.to_string(),
            )),
        }
    }
}

/// A revenue line the owner has not enabled, carried as the reason a
/// [`crate::error::MonetizationError::LineDisabled`] fired — kept as
/// its own named type (per FP-29's "Key types": `DisabledLine`) rather
/// than folding it into the error enum's tuple field alone, so a
/// caller (e.g. `mcp_server`) can report "this line is disabled" as a
/// typed value in a `ToolResult`, not just a formatted string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisabledLine {
    pub line: Line,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_round_trips_through_its_own_string() {
        for line in [
            Line::TradingPnl,
            Line::CreatorFees,
            Line::CosanteOpinions,
            Line::ShareCallsPublicly,
            Line::PublicTokenLaunchPromo,
            Line::DisclosedSponsorship,
            Line::PaidGroups,
            Line::Referrals,
            Line::CopyTradeSubscriptions,
            Line::AirdropFarming,
            Line::SignalsSale,
        ] {
            let s = line.as_str();
            assert_eq!(Line::from_str(s).unwrap(), line);
        }
    }

    #[test]
    fn only_the_three_other_peoples_money_lines_are_flagged_as_such() {
        assert!(Line::PaidGroups.is_other_peoples_money());
        assert!(Line::CopyTradeSubscriptions.is_other_peoples_money());
        assert!(Line::SignalsSale.is_other_peoples_money());
        assert!(!Line::TradingPnl.is_other_peoples_money());
        assert!(!Line::Referrals.is_other_peoples_money());
    }

    #[test]
    fn default_flags_leave_every_flag_gated_line_off() {
        let flags = MonetizationFlags::default();
        assert!(!Line::PaidGroups.is_enabled(&flags));
        assert!(!Line::CopyTradeSubscriptions.is_enabled(&flags));
        assert!(!Line::SignalsSale.is_enabled(&flags));
        assert!(!Line::DisclosedSponsorship.is_enabled(&flags));
        assert!(!Line::PublicTokenLaunchPromo.is_enabled(&flags));
        assert!(!Line::ShareCallsPublicly.is_enabled(&flags));
    }

    #[test]
    fn default_flags_leave_the_five_non_flag_gated_lines_on() {
        let flags = MonetizationFlags::default();
        assert!(Line::TradingPnl.is_enabled(&flags));
        assert!(Line::CreatorFees.is_enabled(&flags));
        assert!(Line::CosanteOpinions.is_enabled(&flags));
        assert!(Line::Referrals.is_enabled(&flags));
        assert!(Line::AirdropFarming.is_enabled(&flags));
    }

    #[test]
    fn an_unknown_line_string_is_a_typed_error_not_a_panic() {
        assert!(Line::from_str("not_a_real_line").is_err());
    }
}
