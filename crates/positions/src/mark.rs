//! Mark-to-market price inputs. This crate never decodes a pool account
//! or calls a price API itself (`decode`/`ingest` own that — neither is
//! a workspace dependency of this crate per FP-17's own list); a
//! [`Mark`] is a venue mid/last price the caller already has, handed to
//! [`crate::PositionManager::apply_mark`].
//!
//! The one real I/O this module does is stamp a [`Mark`] with the
//! current chain slot via `rpc::Confirmer`, so a stale mark (one whose
//! slot is far behind the position's last snapshot) can be told apart
//! from a fresh one — the actual, if small, real use of this crate's
//! `rpc` workspace dependency.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use types::UsdMicros;

use crate::error::{PositionError, PositionResult};

/// Whether a venue price is its current mid (best bid/ask midpoint, or
/// an AMM pool's spot price) or its last traded price. Kept distinct
/// because a thin/illiquid pump.fun curve's last trade can be stale
/// while its mid is still live, and `report`/`promote` downstream may
/// want to know which kind of price a mark actually was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkKind {
    Mid,
    Last,
}

/// One venue price observation, with the fee assumption this crate uses
/// to mark-to-market conservatively: unrealized P&L is computed against
/// [`Mark::fee_adjusted_price`], never the raw quote, so an open
/// position's "paper" value already reflects what exiting it would
/// actually cost, not an optimistic fee-free number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    pub price_usd_micros: UsdMicros,
    pub kind: MarkKind,
    /// Assumed round-trip exit cost, in basis points of price, applied
    /// by [`Self::fee_adjusted_price`]. Set by the caller from whatever
    /// this venue's real fee/slippage experience has been (e.g. from
    /// `evalkit`'s own fee stats) — this module has no opinion on the
    /// right number, only on always applying *some* number rather than
    /// silently assuming zero.
    pub assumed_exit_fee_bps: u32,
    /// The chain slot this price was observed at, when known. `None`
    /// for a mark sourced off-chain (e.g. ApeX's own last price).
    pub slot: Option<u64>,
    pub observed_at: DateTime<Utc>,
}

impl Mark {
    pub fn new(price_usd_micros: UsdMicros, kind: MarkKind, assumed_exit_fee_bps: u32) -> Self {
        Self {
            price_usd_micros,
            kind,
            assumed_exit_fee_bps,
            slot: None,
            observed_at: Utc::now(),
        }
    }

    pub fn with_slot(mut self, slot: u64) -> Self {
        self.slot = Some(slot);
        self
    }

    /// `price_usd_micros`, reduced by `assumed_exit_fee_bps` basis
    /// points, rounded down (never up — an exit-fee assumption should
    /// never make a position look *more* valuable than its raw quote).
    pub fn fee_adjusted_price(&self) -> PositionResult<UsdMicros> {
        if self.assumed_exit_fee_bps > 10_000 {
            return Err(PositionError::invalid(
                "assumed_exit_fee_bps",
                "must not exceed 10000 (100%)",
            ));
        }
        let price = self.price_usd_micros.0 as i128;
        if price < 0 {
            // A negative price has no fee-adjusted meaning; return it
            // unchanged rather than inventing a sign flip.
            return Ok(self.price_usd_micros);
        }
        let numerator = price
            .checked_mul(10_000 - self.assumed_exit_fee_bps as i128)
            .ok_or(PositionError::overflow("mark_fee_adjusted_price"))?;
        let adjusted = numerator / 10_000;
        if adjusted > i64::MAX as i128 {
            return Err(PositionError::overflow("mark_fee_adjusted_price"));
        }
        Ok(UsdMicros(adjusted as i64))
    }

    /// How many slots old this mark is, relative to `current_slot`.
    /// `None` when either this mark or the caller has no slot context.
    pub fn slots_since(&self, current_slot: u64) -> Option<u64> {
        self.slot.map(|s| current_slot.saturating_sub(s))
    }
}

/// Fetches the current slot via `confirmer` and stamps it onto `mark`.
/// The one place in this crate that performs real network I/O; every
/// other function here is pure.
pub async fn stamp_current_slot(
    confirmer: &dyn rpc::Confirmer,
    mark: Mark,
) -> PositionResult<Mark> {
    let slot = confirmer.current_slot().await?;
    Ok(mark.with_slot(slot))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fee_adjusted_price_reduces_by_the_assumed_bps() {
        let mark = Mark::new(UsdMicros::from_usd(100.0).unwrap(), MarkKind::Mid, 100); // 1%
        let adjusted = mark.fee_adjusted_price().unwrap();
        assert_eq!(adjusted, UsdMicros::from_usd(99.0).unwrap());
    }

    #[test]
    fn zero_fee_bps_leaves_price_unchanged() {
        let mark = Mark::new(UsdMicros::from_usd(42.0).unwrap(), MarkKind::Last, 0);
        assert_eq!(mark.fee_adjusted_price().unwrap(), mark.price_usd_micros);
    }

    #[test]
    fn a_fee_bps_above_10000_is_rejected() {
        let mark = Mark::new(UsdMicros::from_usd(1.0).unwrap(), MarkKind::Mid, 10_001);
        assert!(mark.fee_adjusted_price().is_err());
    }

    #[test]
    fn slots_since_is_none_without_a_slot() {
        let mark = Mark::new(UsdMicros::ZERO, MarkKind::Mid, 0);
        assert_eq!(mark.slots_since(100), None);
    }

    #[test]
    fn slots_since_saturates_instead_of_underflowing() {
        let mark = Mark::new(UsdMicros::ZERO, MarkKind::Mid, 0).with_slot(100);
        assert_eq!(mark.slots_since(150), Some(50));
        assert_eq!(mark.slots_since(50), Some(0));
    }

    struct FixedSlotConfirmer(u64);

    #[async_trait::async_trait]
    impl rpc::Confirmer for FixedSlotConfirmer {
        async fn confirm_signature(
            &self,
            _signature: &str,
        ) -> rpc::RpcResult<rpc::ConfirmationStatus> {
            panic!("not exercised by this test")
        }

        async fn current_slot(&self) -> rpc::RpcResult<u64> {
            Ok(self.0)
        }
    }

    #[tokio::test]
    async fn stamp_current_slot_fetches_a_real_slot_through_the_confirmer_trait() {
        let mark = Mark::new(UsdMicros::ZERO, MarkKind::Mid, 0);
        let stamped = stamp_current_slot(&FixedSlotConfirmer(12_345), mark)
            .await
            .unwrap();
        assert_eq!(stamped.slot, Some(12_345));
    }
}
