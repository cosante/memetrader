//! Short-horizon order-book features, only for venues that give an
//! official depth view (pump.fun's bonding curve is virtual, not a real
//! order book, so most mints never produce one of these).

use chrono::{DateTime, Utc};
use types::Mint;

use crate::error::{AlphaError, AlphaResult};
use crate::{FeatureRow, FeatureSource};

pub struct BookSource;

impl FeatureSource for BookSource {
    fn name(&self) -> &'static str {
        "book"
    }

    fn columns(&self) -> &'static [&'static str] {
        &["book_imbalance"]
    }
}

/// One venue-reported depth snapshot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BookDepth {
    pub bid_depth_lamports: u64,
    pub ask_depth_lamports: u64,
}

/// `None` when `depth` is `None` — there is no row to build at all
/// without a real official depth view, never a guessed/zeroed one.
/// `Some` wraps a [`FeatureRow`] whose `book_imbalance` is
/// `(bid - ask) / (bid + ask)`, `0.0` when both sides are empty.
pub fn compute(
    mint: Mint,
    observed_at: DateTime<Utc>,
    depth: Option<BookDepth>,
) -> AlphaResult<Option<FeatureRow>> {
    let Some(depth) = depth else {
        return Ok(None);
    };

    let total = depth.bid_depth_lamports as f64 + depth.ask_depth_lamports as f64;
    if !total.is_finite() {
        return Err(AlphaError::invalid("book_depth", "must be finite"));
    }
    let imbalance = if total > 0.0 {
        (depth.bid_depth_lamports as f64 - depth.ask_depth_lamports as f64) / total
    } else {
        0.0
    };

    let mut row = FeatureRow::new(mint, observed_at);
    row.values.insert("book_imbalance".to_string(), imbalance);
    Ok(Some(row))
}

#[cfg(test)]
mod tests {
    use super::*;
    use solana_sdk::pubkey::Pubkey;
    use types::TokenProgramKind;

    fn mint() -> Mint {
        Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy)
    }

    #[test]
    fn no_depth_produces_no_row() {
        assert!(compute(mint(), Utc::now(), None).unwrap().is_none());
    }

    #[test]
    fn heavier_bid_side_is_a_positive_imbalance() {
        let depth = BookDepth {
            bid_depth_lamports: 300,
            ask_depth_lamports: 100,
        };
        let row = compute(mint(), Utc::now(), Some(depth)).unwrap().unwrap();
        assert_eq!(row.get("book_imbalance"), Some(0.5));
    }
}
