//! Allowlisted KOL-wallet activity features. Only ever reads an
//! allowlist the caller already has (from `signals::allowlist`, FP-26,
//! once that crate exists, or the owner's own config) — this module
//! never builds or fetches an allowlist itself.

use std::collections::BTreeSet;

use chrono::{DateTime, Utc};
use ingest::TradeUpdate;
use types::Mint;

use crate::error::AlphaResult;
use crate::{FeatureRow, FeatureSource};

pub struct WalletSource;

impl FeatureSource for WalletSource {
    fn name(&self) -> &'static str {
        "wallet"
    }

    fn columns(&self) -> &'static [&'static str] {
        &[
            "wallet_allowlisted_volume_share",
            "wallet_allowlisted_trade_count",
        ]
    }
}

/// `wallet_allowlisted_volume_share` is the fraction of resolved SOL
/// volume in `trades` whose `trader` is in `allowlist` (`0.0` when no
/// trade resolved both a trader and a SOL amount).
/// `wallet_allowlisted_trade_count` is a plain count.
pub fn compute(
    mint: Mint,
    observed_at: DateTime<Utc>,
    trades: &[TradeUpdate],
    allowlist: &BTreeSet<String>,
) -> AlphaResult<FeatureRow> {
    let mut allowlisted_volume = 0u64;
    let mut total_volume = 0u64;
    let mut allowlisted_count = 0usize;

    for trade in trades {
        let Some(sol) = trade.sol_lamports else {
            continue;
        };
        total_volume = total_volume.saturating_add(sol);
        if let Some(trader) = &trade.trader {
            if allowlist.contains(trader) {
                allowlisted_volume = allowlisted_volume.saturating_add(sol);
                allowlisted_count += 1;
            }
        }
    }

    let share = if total_volume > 0 {
        allowlisted_volume as f64 / total_volume as f64
    } else {
        0.0
    };

    let mut row = FeatureRow::new(mint, observed_at);
    row.values
        .insert("wallet_allowlisted_volume_share".to_string(), share);
    row.values.insert(
        "wallet_allowlisted_trade_count".to_string(),
        allowlisted_count as f64,
    );
    Ok(row)
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_sdk::pubkey::Pubkey;
    use types::{Side, TokenProgramKind, Venue};

    fn mint() -> Mint {
        Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
    }

    fn trade(mint: Mint, trader: Option<&str>, sol: u64) -> TradeUpdate {
        TradeUpdate {
            venue: Venue::Pump,
            mint,
            side: Side::Buy,
            signature: "sig".to_string(),
            trader: trader.map(|s| s.to_string()),
            sol_lamports: Some(sol),
            token_amount: None,
            slot: 1,
            observed_at: Utc::now(),
        }
    }

    #[test]
    fn allowlisted_volume_is_isolated_from_the_rest() {
        let m = mint();
        let mut allowlist = BTreeSet::new();
        allowlist.insert("kol1".to_string());
        let trades = vec![trade(m, Some("kol1"), 100), trade(m, Some("stranger"), 100)];
        let row = compute(m, Utc::now(), &trades, &allowlist).unwrap();
        assert_eq!(row.get("wallet_allowlisted_volume_share"), Some(0.5));
        assert_eq!(row.get("wallet_allowlisted_trade_count"), Some(1.0));
    }

    #[test]
    fn no_volume_is_zero_not_an_error() {
        let m = mint();
        let row = compute(m, Utc::now(), &[], &BTreeSet::new()).unwrap();
        assert_eq!(row.get("wallet_allowlisted_volume_share"), Some(0.0));
    }
}
