//! Gross and net exposure by venue and by mint. "Gross" sums the
//! absolute value of every open position (how much capital is at risk
//! in total); "net" sums signed value (buys/longs positive, sells/
//! shorts negative) so a long and a short on the same mint can net
//! each other out instead of double-counting risk.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use positions::ManagedPosition;
use types::{Mint, UsdMicros, Venue};

use crate::error::{PortfolioError, PortfolioResult};

/// One open position's current value, before it is folded into a venue
/// or mint total: `size_token_amount * price_usd_micros`, the same
/// unit convention `positions::pnl`'s own doc comment establishes
/// (no separate mint-decimals normalization step here either — that
/// belongs to `decode`, not a workspace dependency of this crate).
fn signed_value_usd_micros(managed: &ManagedPosition) -> PortfolioResult<UsdMicros> {
    let price = managed
        .last_mark
        .map(|m| m.fee_adjusted_price())
        .transpose()?
        .unwrap_or(managed.position.avg_entry_price_usd_micros);
    let size = managed.position.size_token_amount as i128;
    let signed_price = if managed.position.side.is_increasing() {
        price.0 as i128
    } else {
        -(price.0 as i128)
    };
    let value = size
        .checked_mul(signed_price)
        .ok_or(PortfolioError::overflow("exposure_signed_value"))?;
    if value > i64::MAX as i128 || value < i64::MIN as i128 {
        return Err(PortfolioError::overflow("exposure_signed_value"));
    }
    Ok(UsdMicros(value as i64))
}

/// Gross/net exposure for one venue, summed across every mint traded
/// on it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct VenueExposure {
    pub venue: Venue,
    pub gross_usd_micros: UsdMicros,
    pub net_usd_micros: UsdMicros,
}

/// Gross/net exposure for one mint, summed across every venue it is
/// held on.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MintExposure {
    pub mint: Mint,
    pub gross_usd_micros: UsdMicros,
    pub net_usd_micros: UsdMicros,
}

/// The full exposure breakdown this crate reports: per-venue, per-mint
/// (spot only — a perp's "mint" is a symbol string, tracked separately
/// by [`positions::perp`], not aggregated here), and the two portfolio-
/// wide totals.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Exposure {
    pub by_venue: Vec<VenueExposure>,
    pub by_mint: Vec<MintExposure>,
    pub total_gross_usd_micros: UsdMicros,
    pub total_net_usd_micros: UsdMicros,
}

fn add(a: UsdMicros, b: UsdMicros, what: &'static str) -> PortfolioResult<UsdMicros> {
    (a + b).map_err(|_| PortfolioError::overflow(what))
}

/// Computes [`Exposure`] over every position handed in, open or
/// closed — callers (`PortfolioView` impls) are expected to pass only
/// `PositionManager::open_positions()`, but this function itself has
/// no opinion on that; it just sums what it is given.
pub fn compute_exposure(positions: &[ManagedPosition]) -> PortfolioResult<Exposure> {
    let mut by_venue: HashMap<Venue, (UsdMicros, UsdMicros)> = HashMap::new();
    let mut by_mint: HashMap<Mint, (UsdMicros, UsdMicros)> = HashMap::new();
    let mut total_gross = UsdMicros::ZERO;
    let mut total_net = UsdMicros::ZERO;

    for managed in positions {
        let signed = signed_value_usd_micros(managed)?;
        let gross = UsdMicros(signed.0.unsigned_abs() as i64);

        let venue_entry = by_venue
            .entry(managed.position.venue)
            .or_insert((UsdMicros::ZERO, UsdMicros::ZERO));
        venue_entry.0 = add(venue_entry.0, gross, "exposure_venue_gross")?;
        venue_entry.1 = add(venue_entry.1, signed, "exposure_venue_net")?;

        if let Some(mint) = managed.position.mint {
            let mint_entry = by_mint
                .entry(mint)
                .or_insert((UsdMicros::ZERO, UsdMicros::ZERO));
            mint_entry.0 = add(mint_entry.0, gross, "exposure_mint_gross")?;
            mint_entry.1 = add(mint_entry.1, signed, "exposure_mint_net")?;
        }

        total_gross = add(total_gross, gross, "exposure_total_gross")?;
        total_net = add(total_net, signed, "exposure_total_net")?;
    }

    let mut by_venue: Vec<VenueExposure> = by_venue
        .into_iter()
        .map(
            |(venue, (gross_usd_micros, net_usd_micros))| VenueExposure {
                venue,
                gross_usd_micros,
                net_usd_micros,
            },
        )
        .collect();
    by_venue.sort_by_key(|v| v.venue.as_str());

    let mut by_mint: Vec<MintExposure> = by_mint
        .into_iter()
        .map(|(mint, (gross_usd_micros, net_usd_micros))| MintExposure {
            mint,
            gross_usd_micros,
            net_usd_micros,
        })
        .collect();
    by_mint.sort_by_key(|m| m.mint.pubkey.to_string());

    Ok(Exposure {
        by_venue,
        by_mint,
        total_gross_usd_micros: total_gross,
        total_net_usd_micros: total_net,
    })
}

#[cfg(test)]
mod tests {
    use chrono::Utc;
    use solana_sdk::pubkey::Pubkey;

    use positions::{Mark, MarkKind};
    use types::{Position, PositionId, Side};

    use super::*;

    fn fixture_position(side: Side, venue: Venue, size: u64, entry_usd: f64) -> ManagedPosition {
        ManagedPosition::opened(
            Position {
                id: PositionId::new(),
                venue,
                mint: Some(Mint::legacy(Pubkey::new_unique())),
                symbol: None,
                side,
                size_token_amount: size,
                avg_entry_price_usd_micros: UsdMicros::from_usd(entry_usd).unwrap(),
                opened_at: Utc::now(),
                closed_at: None,
            },
            None,
            None,
            None,
        )
    }

    #[test]
    fn a_single_long_position_is_gross_and_net_equal_and_positive() {
        let managed = fixture_position(Side::Buy, Venue::Pump, 1_000, 1.0);
        let exposure = compute_exposure(&[managed]).unwrap();
        assert_eq!(
            exposure.total_gross_usd_micros,
            UsdMicros::from_usd(1_000.0).unwrap()
        );
        assert_eq!(
            exposure.total_net_usd_micros,
            UsdMicros::from_usd(1_000.0).unwrap()
        );
    }

    #[test]
    fn a_short_position_is_gross_positive_but_net_negative() {
        let managed = fixture_position(Side::Short, Venue::ApexOmni, 500, 2.0);
        let exposure = compute_exposure(&[managed]).unwrap();
        assert_eq!(
            exposure.total_gross_usd_micros,
            UsdMicros::from_usd(1_000.0).unwrap()
        );
        assert_eq!(
            exposure.total_net_usd_micros,
            UsdMicros::from_usd(-1_000.0).unwrap()
        );
    }

    #[test]
    fn a_long_and_a_short_of_equal_size_net_to_zero_but_gross_sums() {
        let long = fixture_position(Side::Buy, Venue::Pump, 1_000, 1.0);
        let short = fixture_position(Side::Short, Venue::ApexOmni, 1_000, 1.0);
        let exposure = compute_exposure(&[long, short]).unwrap();
        assert_eq!(exposure.total_net_usd_micros, UsdMicros::ZERO);
        assert_eq!(
            exposure.total_gross_usd_micros,
            UsdMicros::from_usd(2_000.0).unwrap()
        );
    }

    #[test]
    fn exposure_uses_the_fee_adjusted_mark_when_present_not_the_raw_entry_price() {
        let mut managed = fixture_position(Side::Buy, Venue::Pump, 1_000, 1.0);
        // Mark at $2 raw, but with a 10% assumed exit fee -> $1.8 fee-adjusted.
        managed.last_mark = Some(Mark::new(
            UsdMicros::from_usd(2.0).unwrap(),
            MarkKind::Mid,
            1_000,
        ));
        let exposure = compute_exposure(&[managed]).unwrap();
        assert_eq!(
            exposure.total_gross_usd_micros,
            UsdMicros::from_usd(1_800.0).unwrap()
        );
    }

    #[test]
    fn two_venues_each_get_their_own_row_summing_correctly() {
        let pump = fixture_position(Side::Buy, Venue::Pump, 100, 1.0);
        let jupiter = fixture_position(Side::Buy, Venue::Jupiter, 200, 1.0);
        let exposure = compute_exposure(&[pump, jupiter]).unwrap();
        assert_eq!(exposure.by_venue.len(), 2);
        let total: i64 = exposure.by_venue.iter().map(|v| v.gross_usd_micros.0).sum();
        assert_eq!(total, exposure.total_gross_usd_micros.0);
    }
}
