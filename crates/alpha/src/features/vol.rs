//! Realized volatility and range over a price series.

use chrono::{DateTime, Utc};
use types::Mint;

use crate::error::{AlphaError, AlphaResult};
use crate::{FeatureRow, FeatureSource};

pub struct VolSource;

impl FeatureSource for VolSource {
    fn name(&self) -> &'static str {
        "vol"
    }

    fn columns(&self) -> &'static [&'static str] {
        &["vol_realized", "vol_range"]
    }
}

/// `vol_realized` is the sample standard deviation of consecutive
/// log-returns in `prices` (oldest first). `vol_range` is
/// `(max - min) / first`. Both are `0.0` on fewer than two finite,
/// positive prices — there is no return and no range to compute yet,
/// which is a real answer, not a missing one.
pub fn compute(mint: Mint, observed_at: DateTime<Utc>, prices: &[f64]) -> AlphaResult<FeatureRow> {
    if prices.iter().any(|p| !p.is_finite() || *p < 0.0) {
        return Err(AlphaError::invalid(
            "prices",
            "every price must be finite and non-negative",
        ));
    }

    let positive: Vec<f64> = prices.iter().copied().filter(|p| *p > 0.0).collect();

    let (realized, range) = if positive.len() < 2 {
        (0.0, 0.0)
    } else {
        let returns: Vec<f64> = positive.windows(2).map(|w| (w[1] / w[0]).ln()).collect();
        let mean = returns.iter().sum::<f64>() / returns.len() as f64;
        let variance = returns.iter().map(|r| (r - mean).powi(2)).sum::<f64>()
            / (returns.len().max(2) - 1) as f64;
        let realized = variance.sqrt();

        let max = positive.iter().cloned().fold(f64::MIN, f64::max);
        let min = positive.iter().cloned().fold(f64::MAX, f64::min);
        let range = (max - min) / positive[0];
        (realized, range)
    };

    let mut row = FeatureRow::new(mint, observed_at);
    row.values.insert("vol_realized".to_string(), realized);
    row.values.insert("vol_range".to_string(), range);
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

    #[test]
    fn fewer_than_two_prices_is_zero_not_an_error() {
        let row = compute(mint(), Utc::now(), &[1.0]).unwrap();
        assert_eq!(row.get("vol_realized"), Some(0.0));
        assert_eq!(row.get("vol_range"), Some(0.0));
    }

    #[test]
    fn a_flat_price_series_has_zero_realized_vol() {
        let row = compute(mint(), Utc::now(), &[1.0, 1.0, 1.0]).unwrap();
        assert_eq!(row.get("vol_realized"), Some(0.0));
    }

    #[test]
    fn a_moving_price_series_has_positive_realized_vol() {
        let row = compute(mint(), Utc::now(), &[1.0, 1.5, 0.8, 1.2]).unwrap();
        assert!(row.get("vol_realized").unwrap() > 0.0);
    }

    #[test]
    fn negative_prices_are_rejected() {
        assert!(compute(mint(), Utc::now(), &[-1.0]).is_err());
    }
}
