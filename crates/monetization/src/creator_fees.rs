//! Launch fee claims, booked when confirmed. **Deliberately does not
//! depend on `launch::ClaimIx`** — see this crate's own top-level doc
//! comment for why (the `launch` <-> `monetization` cycle). A
//! [`ClaimedFee`] carries only the plain, already-confirmed facts a
//! landed on-chain claim produces; `launch` itself writes its own
//! *expected* `"creator_fees"` line directly into the same `storage`
//! ledger table before any claim exists.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::{Ledger, LedgerEntry, Line, LineHandler, MonetizationResult};

pub struct CreatorFeesHandler;

impl LineHandler for CreatorFeesHandler {
    fn line(&self) -> Line {
        Line::CreatorFees
    }
}

/// A creator-fee claim that has already landed on-chain. Plain,
/// serializable facts only — no `launch`/`ix` type, so this module has
/// no way to reach a key or build a transaction even by accident.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ClaimedFee {
    pub pad: String,
    pub mint: String,
    pub amount_usd_micros: types::UsdMicros,
    pub tx_signature: String,
    pub claimed_at: DateTime<Utc>,
}

/// Records and immediately books `claim` — a claim this function is
/// handed already happened on-chain (by construction: callers only
/// ever learn of a `ClaimedFee` from a confirmed transaction), so
/// there is nothing left to merely "expect."
pub fn record_claimed_fee(
    ledger: &dyn Ledger,
    claim: &ClaimedFee,
) -> MonetizationResult<LedgerEntry> {
    let flags = policy::MonetizationFlags::default();
    let entry = ledger.record_expected(Line::CreatorFees, claim.amount_usd_micros, &flags)?;
    tracing::info!(
        pad = %claim.pad,
        mint = %claim.mint,
        tx = %claim.tx_signature,
        claimed_at = %claim.claimed_at,
        "monetization: booking a confirmed creator-fee claim"
    );
    ledger.book(&entry, claim.amount_usd_micros)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn open_store() -> (tempfile::TempDir, storage::Db) {
        let dir = tempdir().unwrap();
        let db = storage::open(dir.path().join("creator_fees.redb")).unwrap();
        (dir, db)
    }

    fn claim() -> ClaimedFee {
        ClaimedFee {
            pad: "pump.fun".to_string(),
            mint: "So11111111111111111111111111111111111111112".to_string(),
            amount_usd_micros: types::UsdMicros(250_000),
            tx_signature: "5sampleSignatureNotReal".to_string(),
            claimed_at: Utc::now(),
        }
    }

    #[test]
    fn a_confirmed_claim_is_booked_not_merely_expected() {
        let (_dir, db) = open_store();
        let ledger = crate::DefaultLedger::new(&db);
        let entry = record_claimed_fee(&ledger, &claim()).unwrap();
        assert_eq!(entry.booked_usd_micros, Some(types::UsdMicros(250_000)));
        assert_eq!(entry.line, Line::CreatorFees);
    }
}
