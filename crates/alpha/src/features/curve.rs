//! pump.fun curve progress and velocity, from two [`decode::PumpCurve`]
//! snapshots of the same mint.

use chrono::{DateTime, Utc};
use decode::PumpCurve;
use types::Mint;

use crate::error::{AlphaError, AlphaResult};
use crate::{FeatureRow, FeatureSource};

pub struct CurveSource;

impl FeatureSource for CurveSource {
    fn name(&self) -> &'static str {
        "curve"
    }

    fn columns(&self) -> &'static [&'static str] {
        &["curve_progress", "curve_velocity"]
    }
}

/// `curve_progress` is the fraction of total supply already sold off
/// the curve (`1.0` at migration). `curve_velocity` is the change in
/// progress per second since `prev`, `0.0` when `prev` is `None` (a
/// first observation has no rate yet) or when `dt_seconds` is not a
/// finite positive number.
pub fn compute(
    mint: Mint,
    observed_at: DateTime<Utc>,
    now: &PumpCurve,
    prev: Option<(&PumpCurve, f64)>,
) -> AlphaResult<FeatureRow> {
    if now.token_total_supply == 0 {
        return Err(AlphaError::invalid(
            "curve",
            "token_total_supply must be non-zero",
        ));
    }

    let progress =
        now.real_token_reserves.min(now.token_total_supply) as f64 / now.token_total_supply as f64;
    // Tokens sold is total minus what remains in the curve's real
    // reserves; progress is the fraction of supply already sold.
    let progress = 1.0 - progress;

    let velocity = match prev {
        Some((prev_curve, dt_seconds)) if dt_seconds.is_finite() && dt_seconds > 0.0 => {
            let prev_progress = 1.0
                - (prev_curve
                    .real_token_reserves
                    .min(prev_curve.token_total_supply) as f64
                    / prev_curve.token_total_supply.max(1) as f64);
            (progress - prev_progress) / dt_seconds
        }
        _ => 0.0,
    };

    let mut row = FeatureRow::new(mint, observed_at);
    row.values.insert("curve_progress".to_string(), progress);
    row.values.insert("curve_velocity".to_string(), velocity);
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

    fn curve(real_token_reserves: u64, total_supply: u64) -> PumpCurve {
        PumpCurve {
            virtual_token_reserves: 0,
            virtual_sol_reserves: 0,
            real_token_reserves,
            real_sol_reserves: 0,
            token_total_supply: total_supply,
            complete: false,
        }
    }

    #[test]
    fn progress_grows_as_real_reserves_fall() {
        let fresh = curve(1_000_000, 1_000_000);
        let row = compute(mint(), Utc::now(), &fresh, None).unwrap();
        assert_eq!(row.get("curve_progress"), Some(0.0));

        let half_sold = curve(500_000, 1_000_000);
        let row = compute(mint(), Utc::now(), &half_sold, None).unwrap();
        assert_eq!(row.get("curve_progress"), Some(0.5));
    }

    #[test]
    fn velocity_is_zero_with_no_prior_observation() {
        let now = curve(500_000, 1_000_000);
        let row = compute(mint(), Utc::now(), &now, None).unwrap();
        assert_eq!(row.get("curve_velocity"), Some(0.0));
    }

    #[test]
    fn velocity_is_positive_when_progress_increased() {
        let prev = curve(900_000, 1_000_000);
        let now = curve(500_000, 1_000_000);
        let row = compute(mint(), Utc::now(), &now, Some((&prev, 10.0))).unwrap();
        assert!(row.get("curve_velocity").unwrap() > 0.0);
    }

    #[test]
    fn zero_total_supply_is_rejected() {
        let now = curve(0, 0);
        assert!(compute(mint(), Utc::now(), &now, None).is_err());
    }
}
