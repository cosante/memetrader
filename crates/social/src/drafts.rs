//! Draft storage; default is draft-only until posting policy is on.
//! Reuses `storage::Store::put_report`/`reports_since` (the same
//! "denormalized report rows" table `referrals`/`promote` already
//! write non-report-shaped records into, per `storage`'s own doc
//! comment) with `kind = "social_draft"` rather than adding a ninth
//! table to `storage`'s already-tested schema.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::accounts::PostAccount;
use crate::error::SocialResult;

pub const DRAFT_REPORT_KIND: &str = "social_draft";

/// One proposed post. `would_post` is this crate's own honest stand-in
/// for an "actually sent" flag — see `lib.rs`'s top-level doc comment:
/// this crate has no HTTP/network dependency anywhere, so `posted` is
/// always `false`, structurally, never just by convention.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DraftPost {
    pub id: Uuid,
    pub account: PostAccount,
    pub body: String,
    pub is_trade_related: bool,
    pub created_at: DateTime<Utc>,
    /// Always `false` — no code path in this crate ever flips it.
    pub posted: bool,
    /// What `execute_post` computed this draft *would* do if a real
    /// poster existed and policy allowed it.
    pub would_post: bool,
}

impl DraftPost {
    pub fn new(account: PostAccount, body: String, is_trade_related: bool) -> Self {
        Self {
            id: Uuid::new_v4(),
            account,
            body,
            is_trade_related,
            created_at: Utc::now(),
            posted: false,
            would_post: false,
        }
    }
}

/// Persists `draft` as a `storage::ReportRow` (`kind =
/// "social_draft"`), JSON-encoded in `summary` so decoding is exact.
pub fn save_draft(store: &dyn storage::Store, draft: &DraftPost) -> SocialResult<()> {
    let summary = serde_json::to_string(draft).map_err(storage::StorageError::Serde)?;
    let row = storage::ReportRow {
        id: draft.id.to_string(),
        kind: DRAFT_REPORT_KIND.to_string(),
        generated_at: draft.created_at,
        summary,
        value_usd_micros: 0,
    };
    store.put_report(&row)?;
    Ok(())
}

/// Every draft saved since `since`, newest-report-table semantics
/// (`storage::Store::reports_since` is append-only and already
/// time-sorted).
pub fn drafts_since(
    store: &dyn storage::Store,
    since: DateTime<Utc>,
) -> SocialResult<Vec<DraftPost>> {
    store
        .reports_since(since)?
        .into_iter()
        .filter(|row| row.kind == DRAFT_REPORT_KIND)
        .map(|row| {
            serde_json::from_str::<DraftPost>(&row.summary)
                .map_err(|e| storage::StorageError::Serde(e).into())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn a_saved_draft_round_trips_through_reports_since() {
        let dir = tempdir().unwrap();
        let db = storage::open(dir.path().join("drafts.redb")).unwrap();
        let draft = DraftPost::new(PostAccount::cosante(), "a clean draft".to_string(), false);
        save_draft(&db, &draft).unwrap();

        let drafts = drafts_since(&db, Utc::now() - chrono::Duration::minutes(1)).unwrap();
        assert_eq!(drafts.len(), 1);
        assert_eq!(drafts[0].id, draft.id);
        assert!(!drafts[0].posted);
    }

    #[test]
    fn a_fresh_draft_is_never_posted_and_never_would_post() {
        let draft = DraftPost::new(PostAccount::cosante(), "body".to_string(), false);
        assert!(!draft.posted);
        assert!(!draft.would_post);
    }
}
