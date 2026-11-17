//! Forward-return labels for research. Fees and tips are always
//! subtracted before a [`crate::Label`] exists — this module has no
//! "raw" constructor that skips that step, so a label can never
//! accidentally overstate an edge that costs would have eaten.

use chrono::{DateTime, Utc};
use types::{Mint, UsdMicros};

use crate::error::{AlphaError, AlphaResult};
use crate::Label;

/// Builds a fee-aware forward-return label: entering at `entry_price`
/// and exiting at `exit_price`, after `entry_fee_bps` on the way in and
/// `exit_fee_bps` on the way out (both in basis points of notional).
pub fn build_label(
    mint: Mint,
    observed_at: DateTime<Utc>,
    entry_price: UsdMicros,
    exit_price: UsdMicros,
    entry_fee_bps: u32,
    exit_fee_bps: u32,
) -> AlphaResult<Label> {
    if entry_price.0 <= 0 {
        return Err(AlphaError::invalid(
            "entry_price",
            "must be a positive price to compute a return against",
        ));
    }

    let entry_cost = entry_price.as_usd() * (1.0 + entry_fee_bps as f64 / 10_000.0);
    let exit_proceeds = exit_price.as_usd() * (1.0 - exit_fee_bps as f64 / 10_000.0);
    let forward_return = (exit_proceeds - entry_cost) / entry_cost;

    Ok(Label {
        mint,
        observed_at,
        forward_return,
    })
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
    fn a_flat_price_with_fees_on_both_legs_is_a_negative_return() {
        let entry = UsdMicros::from_usd(100.0).unwrap();
        let exit = UsdMicros::from_usd(100.0).unwrap();
        let label = build_label(mint(), Utc::now(), entry, exit, 100, 100).unwrap();
        assert!(label.forward_return < 0.0);
    }

    #[test]
    fn a_non_positive_entry_price_is_rejected() {
        let entry = UsdMicros::ZERO;
        let exit = UsdMicros::from_usd(1.0).unwrap();
        assert!(build_label(mint(), Utc::now(), entry, exit, 0, 0).is_err());
    }

    #[test]
    fn a_real_gain_survives_small_fees() {
        let entry = UsdMicros::from_usd(100.0).unwrap();
        let exit = UsdMicros::from_usd(200.0).unwrap();
        let label = build_label(mint(), Utc::now(), entry, exit, 50, 50).unwrap();
        assert!(label.forward_return > 0.5);
    }
}
