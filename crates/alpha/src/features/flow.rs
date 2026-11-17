//! Swap-flow and taker-imbalance features over a window of
//! [`ingest::TradeUpdate`]s for one mint.

use chrono::{DateTime, Utc};
use ingest::TradeUpdate;
use types::{Mint, Side};

use crate::error::{AlphaError, AlphaResult};
use crate::{FeatureRow, FeatureSource};

pub struct FlowSource;

impl FeatureSource for FlowSource {
    fn name(&self) -> &'static str {
        "flow"
    }

    fn columns(&self) -> &'static [&'static str] {
        &["flow_buy_count", "flow_sell_count", "flow_taker_imbalance"]
    }
}

/// Builds one [`FeatureRow`] from every trade in `trades` for `mint`,
/// stamped at `observed_at`. `flow_taker_imbalance` is
/// `(buy_sol - sell_sol) / (buy_sol + sell_sol)` over trades that
/// resolved a real SOL amount — `1.0` all-buy, `-1.0` all-sell, `0.0`
/// when nothing resolved a SOL amount at all (never a division by
/// zero, and never silently dropped).
pub fn compute(
    mint: Mint,
    observed_at: DateTime<Utc>,
    trades: &[TradeUpdate],
) -> AlphaResult<FeatureRow> {
    if trades.iter().any(|t| t.mint != mint) {
        return Err(AlphaError::invalid(
            "trades",
            "every trade passed to flow::compute must be for the same mint",
        ));
    }

    let buy_count = trades.iter().filter(|t| t.side == Side::Buy).count();
    let sell_count = trades.iter().filter(|t| t.side == Side::Sell).count();

    let buy_sol: u64 = trades
        .iter()
        .filter(|t| t.side == Side::Buy)
        .filter_map(|t| t.sol_lamports)
        .sum();
    let sell_sol: u64 = trades
        .iter()
        .filter(|t| t.side == Side::Sell)
        .filter_map(|t| t.sol_lamports)
        .sum();

    let total = buy_sol as f64 + sell_sol as f64;
    let taker_imbalance = if total > 0.0 {
        (buy_sol as f64 - sell_sol as f64) / total
    } else {
        0.0
    };

    let mut row = FeatureRow::new(mint, observed_at);
    row.values
        .insert("flow_buy_count".to_string(), buy_count as f64);
    row.values
        .insert("flow_sell_count".to_string(), sell_count as f64);
    row.values
        .insert("flow_taker_imbalance".to_string(), taker_imbalance);
    Ok(row)
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_sdk::pubkey::Pubkey;
    use types::TokenProgramKind;

    fn mint() -> Mint {
        Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
    }

    fn trade(mint: Mint, side: Side, sol: Option<u64>) -> TradeUpdate {
        TradeUpdate {
            venue: types::Venue::Pump,
            mint,
            side,
            signature: "sig".to_string(),
            trader: None,
            sol_lamports: sol,
            token_amount: None,
            slot: 1,
            observed_at: Utc::now(),
        }
    }

    #[test]
    fn all_buys_gives_full_positive_imbalance() {
        let m = mint();
        let trades = vec![
            trade(m, Side::Buy, Some(1_000)),
            trade(m, Side::Buy, Some(2_000)),
        ];
        let row = compute(m, Utc::now(), &trades).unwrap();
        assert_eq!(row.get("flow_taker_imbalance"), Some(1.0));
        assert_eq!(row.get("flow_buy_count"), Some(2.0));
    }

    #[test]
    fn no_resolved_sol_amount_is_zero_not_an_error() {
        let m = mint();
        let trades = vec![trade(m, Side::Buy, None)];
        let row = compute(m, Utc::now(), &trades).unwrap();
        assert_eq!(row.get("flow_taker_imbalance"), Some(0.0));
    }

    #[test]
    fn a_mismatched_mint_is_rejected() {
        let a = mint();
        let b = mint();
        let trades = vec![trade(b, Side::Buy, Some(1))];
        assert!(compute(a, Utc::now(), &trades).is_err());
    }
}
