//! Disclosed sponsorship drafts. Default off
//! (`policy::MonetizationFlags::cosante_sponsorships_enabled`). Per
//! `monetization-map.md` row 4: "Only with disclosure" — undisclosed
//! paid shilling is refused in code, not just policy, regardless of
//! whether the flag is on.

use serde::{Deserialize, Serialize};

use crate::{Ledger, LedgerEntry, Line, LineHandler, MonetizationError, MonetizationResult};

pub struct SponsorshipHandler;

impl LineHandler for SponsorshipHandler {
    fn line(&self) -> Line {
        Line::DisclosedSponsorship
    }
}

/// A proposed sponsorship/paid-promo post, not yet sent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SponsorshipDraft {
    pub sponsor: String,
    /// Must be `true` — see [`propose_sponsorship`].
    pub disclosed: bool,
    pub amount_usd_micros: types::UsdMicros,
}

/// Refuses outright if `draft.disclosed` is `false` (never a policy
/// toggle away from allowing an undisclosed paid post), and separately
/// refuses if the owner has not turned the line on.
pub fn propose_sponsorship(
    ledger: &dyn Ledger,
    flags: &policy::MonetizationFlags,
    draft: &SponsorshipDraft,
) -> MonetizationResult<LedgerEntry> {
    if !draft.disclosed {
        return Err(MonetizationError::UndisclosedSponsorship);
    }
    ledger.record_expected(Line::DisclosedSponsorship, draft.amount_usd_micros, flags)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn open_store() -> (tempfile::TempDir, storage::Db) {
        let dir = tempdir().unwrap();
        let db = storage::open(dir.path().join("sponsorship.redb")).unwrap();
        (dir, db)
    }

    fn draft(disclosed: bool) -> SponsorshipDraft {
        SponsorshipDraft {
            sponsor: "example-sponsor".to_string(),
            disclosed,
            amount_usd_micros: types::UsdMicros(500_000_000),
        }
    }

    #[test]
    fn an_undisclosed_sponsorship_is_refused_even_if_the_flag_is_on() {
        let (_dir, db) = open_store();
        let ledger = crate::DefaultLedger::new(&db);
        let flags = policy::MonetizationFlags {
            cosante_sponsorships_enabled: true,
            ..Default::default()
        };
        assert!(propose_sponsorship(&ledger, &flags, &draft(false)).is_err());
    }

    #[test]
    fn a_disclosed_sponsorship_is_refused_while_the_flag_is_off() {
        let (_dir, db) = open_store();
        let ledger = crate::DefaultLedger::new(&db);
        let flags = policy::MonetizationFlags::default();
        assert!(propose_sponsorship(&ledger, &flags, &draft(true)).is_err());
    }

    #[test]
    fn a_disclosed_sponsorship_with_the_flag_on_is_recorded() {
        let (_dir, db) = open_store();
        let ledger = crate::DefaultLedger::new(&db);
        let flags = policy::MonetizationFlags {
            cosante_sponsorships_enabled: true,
            ..Default::default()
        };
        let entry = propose_sponsorship(&ledger, &flags, &draft(true)).unwrap();
        assert_eq!(entry.line, Line::DisclosedSponsorship);
    }
}
