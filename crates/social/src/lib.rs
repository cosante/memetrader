//! `social`: posting loop for @cosanteshills and other owner-
//! allowlisted accounts, with an independence linter.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-27-social.md` and
//! `plans/ss-2026-11-15/file-tree/27-social.md` for the full spec this
//! crate implements.
//!
//! **This crate has no HTTP/network client dependency anywhere.**
//! `execute_post` is real code (it lints, labels, persists, and
//! computes `would_post`), but [`drafts::DraftPost::posted`] is
//! always `false` — there is no code path in this crate, with or
//! without `Mode::Live`, that can actually reach X/Telegram/Cosante's
//! real posting API. Per this session's own hard rule ("No outbound
//! posting") and the owner's ANONYMITY RULE, that boundary is
//! structural, not just a default.
//!
//! No key, signer, or kill-switch dependency anywhere in this crate.

#![forbid(unsafe_code)]

pub mod accounts;
pub mod cosante;
pub mod drafts;
mod error;
pub mod labels;
pub mod linter;

use chrono::{DateTime, Utc};

pub use accounts::{AccountKind, PostAccount};
pub use drafts::DraftPost;
pub use error::{SocialError, SocialResult};
pub use linter::{IndependenceLinter, LintReport};

/// What `simulate_post` returns: the draft as it would look after
/// `execute_post`, plus the lint report that was (or would be) run.
#[derive(Debug, Clone, PartialEq)]
pub struct SimulatedPost {
    pub draft: DraftPost,
    pub lint: LintReport,
}

/// Implemented by [`DefaultPoster`]. `propose_post`/`simulate_post`/
/// `execute_post` per FP-27's own `lib.rs` purpose line.
pub trait Poster {
    fn propose_post(
        &self,
        account: PostAccount,
        body: String,
        is_trade_related: bool,
        zero_real_trades: bool,
    ) -> SocialResult<DraftPost>;

    fn simulate_post(&self, draft: &DraftPost) -> SimulatedPost;

    fn execute_post(
        &self,
        draft: &DraftPost,
        mode: types::Mode,
        flags: &policy::MonetizationFlags,
    ) -> SocialResult<DraftPost>;
}

/// The one real [`Poster`] implementation, backed by `storage`'s own
/// `reports` table (see `drafts.rs`).
pub struct DefaultPoster<'a> {
    store: &'a dyn storage::Store,
}

impl<'a> DefaultPoster<'a> {
    pub fn new(store: &'a dyn storage::Store) -> Self {
        Self { store }
    }

    /// Every draft proposed/executed through this poster since
    /// `since` — convenience wrapper over `drafts::drafts_since`.
    pub fn drafts_since(&self, since: DateTime<Utc>) -> SocialResult<Vec<DraftPost>> {
        drafts::drafts_since(self.store, since)
    }
}

fn lint_for_account(account: &PostAccount, body: &str) -> LintReport {
    if account.is_cosante() {
        cosante::lint_cosante_draft(body)
    } else {
        // A non-Cosante allowlisted account still must never leak the
        // owner's identity — reuse Cosante's own identity-only subset
        // by running the full linter and keeping only identity hits.
        let full = cosante::lint_cosante_draft(body);
        LintReport {
            hits: full
                .hits
                .into_iter()
                .filter(|h| h.rule == "identity_leak")
                .collect(),
        }
    }
}

impl Poster for DefaultPoster<'_> {
    fn propose_post(
        &self,
        account: PostAccount,
        body: String,
        is_trade_related: bool,
        zero_real_trades: bool,
    ) -> SocialResult<DraftPost> {
        if body.trim().is_empty() {
            return Err(SocialError::EmptyBody);
        }
        let report = lint_for_account(&account, &body);
        if !report.passed() {
            return Err(SocialError::LintFailed(report.hits));
        }

        let labeled = labels::apply_required_label(&body, is_trade_related, zero_real_trades);
        let draft = DraftPost::new(account, labeled, is_trade_related);
        drafts::save_draft(self.store, &draft)?;
        tracing::info!(id = %draft.id, "social: saved a draft (not posted)");
        Ok(draft)
    }

    fn simulate_post(&self, draft: &DraftPost) -> SimulatedPost {
        let lint = lint_for_account(&draft.account, &draft.body);
        SimulatedPost {
            draft: draft.clone(),
            lint,
        }
    }

    fn execute_post(
        &self,
        draft: &DraftPost,
        mode: types::Mode,
        flags: &policy::MonetizationFlags,
    ) -> SocialResult<DraftPost> {
        let report = lint_for_account(&draft.account, &draft.body);
        if !report.passed() {
            return Err(SocialError::LintFailed(report.hits));
        }

        // A trade-related post additionally needs
        // `share_calls_publicly_enabled` before it would ever be sent
        // live — an educational/paper draft never needs this flag.
        let policy_allows = !draft.is_trade_related || flags.share_calls_publicly_enabled;
        let would_post = mode.permits_live_send() && policy_allows;

        let mut executed = draft.clone();
        executed.would_post = would_post;
        // `posted` never changes — see this module's own top-level doc
        // comment. Re-saved so a reader of `drafts_since` sees the
        // up-to-date `would_post` value.
        drafts::save_draft(self.store, &executed)?;
        tracing::info!(
            id = %executed.id,
            would_post,
            "social: execute_post is draft-only; no real network call was made"
        );
        Ok(executed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn open_store() -> (tempfile::TempDir, storage::Db) {
        let dir = tempdir().unwrap();
        let db = storage::open(dir.path().join("social.redb")).unwrap();
        (dir, db)
    }

    #[test]
    fn propose_post_rejects_an_empty_body() {
        let (_dir, db) = open_store();
        let poster = DefaultPoster::new(&db);
        let err = poster
            .propose_post(PostAccount::cosante(), "   ".to_string(), false, true)
            .unwrap_err();
        assert!(matches!(err, SocialError::EmptyBody));
    }

    #[test]
    fn propose_post_rejects_a_linter_hit() {
        let (_dir, db) = open_store();
        let poster = DefaultPoster::new(&db);
        let err = poster
            .propose_post(
                PostAccount::cosante(),
                "buy now everyone".to_string(),
                false,
                true,
            )
            .unwrap_err();
        assert!(matches!(err, SocialError::LintFailed(_)));
    }

    #[test]
    fn propose_post_labels_a_trade_related_draft_under_zero_real_trades() {
        let (_dir, db) = open_store();
        let poster = DefaultPoster::new(&db);
        let draft = poster
            .propose_post(
                PostAccount::cosante(),
                "took a paper long on SOL".to_string(),
                true,
                true,
            )
            .unwrap();
        assert!(draft.body.starts_with(labels::PAPER_EDUCATIONAL_LABEL));
        assert!(!draft.posted);
    }

    #[test]
    fn execute_post_never_sets_posted_true_even_in_live_mode() {
        let (_dir, db) = open_store();
        let poster = DefaultPoster::new(&db);
        let draft = poster
            .propose_post(
                PostAccount::cosante(),
                "clean educational note".to_string(),
                false,
                true,
            )
            .unwrap();

        let flags = policy::MonetizationFlags::default();
        let executed = poster
            .execute_post(&draft, types::Mode::Live, &flags)
            .unwrap();
        assert!(!executed.posted);
        assert!(executed.would_post);
    }

    #[test]
    fn execute_post_of_a_trade_related_draft_needs_share_calls_publicly_enabled() {
        let (_dir, db) = open_store();
        let poster = DefaultPoster::new(&db);
        let draft = poster
            .propose_post(
                PostAccount::cosante(),
                "closed the paper position flat".to_string(),
                true,
                false,
            )
            .unwrap();

        let flags = policy::MonetizationFlags::default();
        let executed = poster
            .execute_post(&draft, types::Mode::Live, &flags)
            .unwrap();
        assert!(
            !executed.would_post,
            "share_calls_publicly_enabled is off by default"
        );
    }
}
