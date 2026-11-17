//! The ledger refuses to attribute a Cosante post as a storefront.
//! Per `monetization-map.md`'s own constraint ("Cosante **cannot** be
//! the sales channel for memetrader, paid groups, copy-trade
//! subscriptions, or the rest of the portfolio"), this module is the
//! one place every revenue-recording path that takes a free-text
//! "where did this come from" context checks before writing anything.

use crate::{Line, MonetizationError, MonetizationResult};

/// Revenue-bearing lines Cosante must never be credited as the source
/// of. `TradingPnl`/`CreatorFees` are excluded on purpose — those are
/// the owner's own engine results, not something a Cosante post could
/// plausibly cause, so there is nothing to guard there.
const COSANTE_FORBIDDEN_LINES: &[Line] = &[
    Line::Referrals,
    Line::PaidGroups,
    Line::CopyTradeSubscriptions,
    Line::SignalsSale,
    Line::PublicTokenLaunchPromo,
    Line::DisclosedSponsorship,
];

/// Refuses (`Err(MonetizationError::CosanteNotAStorefront)`) when
/// `source_context` names Cosante (case-insensitively, matching
/// "cosante" or the handle "@cosanteshills") **and** `line` is one of
/// the lines Cosante must never be credited as the source of.
/// Everything else passes through untouched.
pub fn guard_against_cosante_storefront(
    line: Line,
    source_context: &str,
) -> MonetizationResult<()> {
    let lowered = source_context.to_ascii_lowercase();
    let mentions_cosante = lowered.contains("cosante");
    if mentions_cosante && COSANTE_FORBIDDEN_LINES.contains(&line) {
        return Err(MonetizationError::CosanteNotAStorefront(line));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cosante_sourced_referral_is_refused() {
        let err = guard_against_cosante_storefront(Line::Referrals, "cosanteshills_post:draft-42")
            .unwrap_err();
        assert!(matches!(
            err,
            MonetizationError::CosanteNotAStorefront(Line::Referrals)
        ));
    }

    #[test]
    fn a_non_cosante_sourced_referral_passes() {
        assert!(guard_against_cosante_storefront(Line::Referrals, "owner_terminal").is_ok());
    }

    #[test]
    fn trading_pnl_is_never_guarded_even_if_the_context_names_cosante() {
        assert!(guard_against_cosante_storefront(Line::TradingPnl, "cosante_mentioned_it").is_ok());
    }
}
