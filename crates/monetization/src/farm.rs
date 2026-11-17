//! Airdrop/points expected value, not booked until claimable. Per
//! `monetization-map.md` row 8: "Occasional upside, often zero,
//! sometimes a clawback. Treat as a side option, not a budget."

use serde::{Deserialize, Serialize};

use crate::{Ledger, LedgerEntry, Line, LineHandler, MonetizationError, MonetizationResult};

pub struct FarmHandler;

impl LineHandler for FarmHandler {
    fn line(&self) -> Line {
        Line::AirdropFarming
    }
}

/// One campaign's current expected value. `claimable` only turns
/// `true` once the real campaign/snapshot actually allows a claim —
/// this type does not itself verify that; the caller (eventually
/// `airdrop`'s own `CampaignRunner`) is responsible for setting it
/// honestly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FarmExpectedValue {
    pub campaign_id: String,
    pub expected_usd_micros: types::UsdMicros,
    pub claimable: bool,
}

/// Always allowed to record (airdrop farming is never flag-gated —
/// see `lines::Line::is_enabled`); records the campaign's current
/// expected value regardless of `claimable`.
pub fn record_farm_expected(
    ledger: &dyn Ledger,
    farm: &FarmExpectedValue,
) -> MonetizationResult<LedgerEntry> {
    let flags = policy::MonetizationFlags::default();
    ledger.record_expected(Line::AirdropFarming, farm.expected_usd_micros, &flags)
}

/// Refuses (`MonetizationError::NotYetClaimable`) unless
/// `farm.claimable` is `true` — see `tests/expected_vs_booked.rs`'s
/// sibling coverage in `referrals.rs` for the same "expected now,
/// booked only once real" shape.
pub fn book_farm(
    ledger: &dyn Ledger,
    entry: &LedgerEntry,
    farm: &FarmExpectedValue,
    booked_usd_micros: types::UsdMicros,
) -> MonetizationResult<LedgerEntry> {
    if !farm.claimable {
        return Err(MonetizationError::NotYetClaimable {
            campaign_id: farm.campaign_id.clone(),
        });
    }
    ledger.book(entry, booked_usd_micros)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn open_store() -> (tempfile::TempDir, storage::Db) {
        let dir = tempdir().unwrap();
        let db = storage::open(dir.path().join("farm.redb")).unwrap();
        (dir, db)
    }

    fn farm(claimable: bool) -> FarmExpectedValue {
        FarmExpectedValue {
            campaign_id: "example-campaign".to_string(),
            expected_usd_micros: types::UsdMicros(10_000_000),
            claimable,
        }
    }

    #[test]
    fn an_unclaimable_campaign_can_be_recorded_but_not_booked() {
        let (_dir, db) = open_store();
        let ledger = crate::DefaultLedger::new(&db);
        let f = farm(false);
        let entry = record_farm_expected(&ledger, &f).unwrap();
        let err = book_farm(&ledger, &entry, &f, types::UsdMicros(10_000_000)).unwrap_err();
        assert!(matches!(err, MonetizationError::NotYetClaimable { .. }));
    }

    #[test]
    fn a_claimable_campaign_can_be_booked() {
        let (_dir, db) = open_store();
        let ledger = crate::DefaultLedger::new(&db);
        let f = farm(true);
        let entry = record_farm_expected(&ledger, &f).unwrap();
        let booked = book_farm(&ledger, &entry, &f, types::UsdMicros(10_000_000)).unwrap();
        assert_eq!(booked.booked_usd_micros, Some(types::UsdMicros(10_000_000)));
    }
}
