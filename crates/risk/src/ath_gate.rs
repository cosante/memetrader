//! Live CoinGecko "price vs all-time-high" gate.
//!
//! This is the gate `README.md` has described since before this module
//! existed ("CoinGecko's Onchain DEX & Pools API for price-vs-ATH"), but
//! that no crate in this workspace actually implemented — confirmed by
//! `plans/submission-packets/2026-12-09-HACK-7-HACK-8-long-tail-check.md`'s
//! own live audit: zero CoinGecko/GeckoTerminal calls anywhere in the
//! submitted Trading-track code outside the separate, read-only
//! `gecko_analytics` crate. Built 2026-12-09 (after the hackathon's
//! 2026-12-01 start date) as the real, Dec-1+-built feature the Long
//! Tail "Trading & Financial Markets" track's own rule requires
//! ("Coingecko API data must be a core part of the product" / "an
//! existing project may enter only with a new, clearly separate feature
//! built from 1 Dec").
//!
//! Reuses [`gecko_analytics::GeckoClient`] rather than hand-rolling a
//! second HTTP client against the same API — same "don't duplicate a
//! sibling crate's logic" convention `honeypot.rs` already follows for
//! `simulate::probe_honeypot`. `gecko_analytics` stays a read-only,
//! wallet-free crate either way (`tests/no_wallet_deps.rs` only checks
//! what *it* depends on, not who depends on it); this crate becomes its
//! second real caller, alongside the Analytics-track binary.
//!
//! A network/parse failure here never fails the whole [`crate::RiskReport`]
//! — same fail-open-on-infrastructure-error convention
//! `check_mint_authorities` already uses for a missing on-chain account:
//! logged, the ATH view comes back `None`, every other check in the
//! report still runs. A mint CoinGecko has never listed (the normal case
//! for a brand-new launch) is not itself risk signal this gate can speak
//! to, so it is treated the same way as a real lookup failure: `None`,
//! not a flag.

use gecko_analytics::{ContractPriceVsAth, GeckoClient};

use crate::RiskFlag;

/// A mint is flagged once its live USD price has fallen to this
/// percentage or less of its own all-time high — the classic "buying
/// someone else's dump" entry this gate exists to catch. A fixed,
/// documented threshold, not tuned on this workspace's own trade
/// history (that is a `signal_score`-crate decision, not this one's).
pub const FAR_BELOW_ATH_THRESHOLD_PCT: f64 = 20.0;

/// CoinGecko's own asset-platform id for Solana contract/mint-address
/// lookups — see [`gecko_analytics::GeckoClient::contract_price_vs_ath`]'s
/// doc comment.
pub const SOLANA_PLATFORM_ID: &str = "solana";

/// Flags a live price that has fallen far enough below its own
/// all-time high to read as a late, post-dump entry.
pub fn flags_for(view: &ContractPriceVsAth) -> Vec<RiskFlag> {
    if view.pct_of_ath <= FAR_BELOW_ATH_THRESHOLD_PCT {
        let pct_of_ath_bps = (view.pct_of_ath * 100.0).round().clamp(0.0, 10_000.0) as u16;
        vec![RiskFlag::FarBelowAth { pct_of_ath_bps }]
    } else {
        Vec::new()
    }
}

/// Looks up `mint_address` on live CoinGecko by Solana contract address
/// and raises [`RiskFlag::FarBelowAth`] if the live price has fallen far
/// enough below the coin's all-time high. Never returns an error: a
/// missing listing or a transient CoinGecko/network failure both come
/// back as `(None, vec![])`, logged via `tracing::warn`, exactly like
/// this crate's other best-effort checks.
pub async fn check(
    client: &GeckoClient,
    mint_address: &str,
) -> (Option<ContractPriceVsAth>, Vec<RiskFlag>) {
    match client
        .contract_price_vs_ath(SOLANA_PLATFORM_ID, mint_address)
        .await
    {
        Ok(view) => {
            let flags = flags_for(&view);
            (Some(view), flags)
        }
        Err(err) => {
            tracing::warn!(
                %mint_address,
                error = %err,
                "risk: coingecko price-vs-ath lookup failed or has no listing for this mint"
            );
            (None, Vec::new())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(pct_of_ath: f64) -> ContractPriceVsAth {
        ContractPriceVsAth {
            current_price_usd: pct_of_ath / 100.0,
            ath_usd: 1.0,
            pct_of_ath,
        }
    }

    #[test]
    fn flags_a_price_far_below_its_own_ath() {
        let flags = flags_for(&view(5.0));
        assert_eq!(
            flags,
            vec![RiskFlag::FarBelowAth {
                pct_of_ath_bps: 500
            }]
        );
    }

    #[test]
    fn exactly_at_the_threshold_still_flags() {
        let flags = flags_for(&view(FAR_BELOW_ATH_THRESHOLD_PCT));
        assert_eq!(
            flags,
            vec![RiskFlag::FarBelowAth {
                pct_of_ath_bps: 2_000
            }]
        );
    }

    #[test]
    fn a_price_near_its_own_ath_is_not_flagged() {
        assert_eq!(flags_for(&view(85.0)), Vec::new());
    }
}
