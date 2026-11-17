//! `referrals`: venue referral/affiliate codes, official-rate flags, and
//! attribution. Codes come from an owner-edited `REFERRALS.toml` only —
//! see `codes.rs`'s module doc comment, there is no save/write method
//! anywhere in this crate's public API. A link built for
//! [`AttributionContext::Cosante`] can never carry a code, enforced in
//! `block_cosante.rs` and routed through on every `ReferralBook::build_url`
//! call, not just checked by convention at the call site.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-30-referrals.md` and
//! `plans/ss-2026-11-15/file-tree/30-referrals.md` for the full spec
//! this crate implements.
//!
//! This crate never reads or logs a key, never clears the kill switch,
//! and never exposes an MCP tool that raises a cap or enables a
//! monetization line — it only tracks owner-configured codes and where
//! they were (or, for Cosante, were deliberately not) attributed.

#![forbid(unsafe_code)]

pub mod axiom;
pub mod block_cosante;
pub mod codes;
mod error;
pub mod rates;

use serde::{Deserialize, Serialize};

pub use codes::{ReferralCode, ReferralCodeSource, ReferralVenue};
pub use error::{ReferralError, ReferralResult};
pub use rates::{Rate, RateSource};

/// Where a referral-attributed link would be used. The one
/// non-negotiable this crate enforces: [`ReferralBook::build_url`]
/// refuses to attach a code for [`AttributionContext::Cosante`], full
/// stop — see `block_cosante.rs`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttributionContext {
    /// The owner's own personal trading session (terminal, wallet).
    PersonalTrading,
    /// A link the owner shares directly (DM, personal note) — still
    /// never Cosante, but not the trading UI either.
    OwnerSharedLink,
    /// Any @cosanteshills (or other Cosante-labeled) surface. Always
    /// refused by [`ReferralBook::build_url`].
    Cosante,
}

/// Record of where one referral code was actually used.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attribution {
    pub venue: ReferralVenue,
    pub context: AttributionContext,
    pub applied_at: chrono::DateTime<chrono::Utc>,
}

/// Store and apply owner-configured referral codes.
pub trait ReferralBook {
    /// Every code the owner has configured, in load order.
    fn codes(&self) -> &[ReferralCode];

    fn code_for(&self, venue: &ReferralVenue) -> Option<&ReferralCode>;

    /// Build a referral-attributed URL for `venue` by appending
    /// `code`'s own `code` string as a `ref=` query parameter to
    /// `base_url`, and the [`Attribution`] record for it.
    ///
    /// Refuses outright (never silently drops the code and continues)
    /// if:
    /// - `context` is [`AttributionContext::Cosante`] (see
    ///   `block_cosante.rs`), or
    /// - no code is configured for `venue` ([`ReferralError::NoCodeForVenue`]).
    ///
    /// This function does not check [`RateSource::may_book`] — a code
    /// built on a `ThirdPartyUnverified` rate can still be *used*
    /// (the owner may already be enrolled in a program whose exact
    /// rate they have not re-verified today); only *booking the
    /// expected revenue figure* into a ledger is gated on `Official`,
    /// which is `monetization`'s job (FP-29), not this crate's.
    fn build_url(
        &self,
        venue: &ReferralVenue,
        base_url: &str,
        context: AttributionContext,
    ) -> ReferralResult<(String, Attribution)> {
        if context == AttributionContext::Cosante {
            return Err(ReferralError::CosanteRefBlocked);
        }
        let code = self
            .code_for(venue)
            .ok_or_else(|| ReferralError::NoCodeForVenue(venue.to_string()))?;

        let separator = if base_url.contains('?') { '&' } else { '?' };
        let url = format!("{base_url}{separator}ref={}", code.code);

        Ok((
            url,
            Attribution {
                venue: venue.clone(),
                context,
                applied_at: chrono::Utc::now(),
            },
        ))
    }
}

/// The one real [`ReferralBook`] implementation: an in-memory list
/// loaded once from a [`ReferralCodeSource`] at construction time (the
/// owner restarts the relevant binary to pick up a `REFERRALS.toml`
/// edit — same granularity `policy::FileSource` has before
/// `PolicyHandle`'s file-watcher, and sufficient here since referral
/// codes change far less often than policy caps).
pub struct OwnerConfiguredBook {
    codes: Vec<ReferralCode>,
}

impl OwnerConfiguredBook {
    pub fn load(source: &dyn ReferralCodeSource) -> ReferralResult<Self> {
        Ok(Self {
            codes: source.load()?,
        })
    }

    pub fn from_codes(codes: Vec<ReferralCode>) -> Self {
        Self { codes }
    }
}

impl ReferralBook for OwnerConfiguredBook {
    fn codes(&self) -> &[ReferralCode] {
        &self.codes
    }

    fn code_for(&self, venue: &ReferralVenue) -> Option<&ReferralCode> {
        self.codes.iter().find(|c| &c.venue == venue)
    }
}

/// `kind` tag this crate writes into `storage::ReportRow::kind`, so a
/// future reader (`report`, FP-37) can filter `reports_since` down to
/// just referral attributions.
///
/// **Real design decision, not a shortcut**: `storage::Tx::put_raw`/
/// `get_raw` (FP-07) is *not* an arbitrary-table KV store — its
/// `redb_backend::RedbTx` dispatches by name onto a fixed, pre-declared
/// set of seven tables (`fills`/`positions`/`votes`/`ledger`/`signals`/
/// `reports`/`idempotency`), each with its own typed reader elsewhere in
/// `storage` or a future crate. Writing an `Attribution`-shaped JSON
/// blob directly into, say, `"ledger"` via `put_raw` would silently
/// corrupt that table from the point of view of `Store::ledger_rows_since`
/// (FP-29 `monetization`'s own typed reader), which assumes every row in
/// it deserializes as `storage::LedgerRow`. Rather than add a new eighth
/// table to `storage` itself (out of this task's one-crate scope, and a
/// schema change every other crate depending on `storage` would need to
/// account for), this crate reuses the one collection `storage` already
/// documents as a generic "denormalized summary" bucket — `reports`,
/// via the typed `Store::put_report`/`reports_since` methods, never the
/// raw `Tx` API — and tags its own rows with `kind =
/// "referral_attribution"` so they are trivially distinguishable from
/// any other crate's report rows.
pub const ATTRIBUTION_REPORT_KIND: &str = "referral_attribution";

/// Build the `storage::ReportRow` an [`Attribution`] is persisted as.
/// `summary` carries the attribution's own canonical JSON encoding
/// (not free-text prose) so [`attributions_since`] can decode it back
/// exactly, with no lossy text-parsing step; `kind` is what a reader
/// filters on, `id` is the caller's own key (e.g. the intent id the
/// link was attached to). `value_usd_micros` is always `0` — an
/// attribution event is not an expected-revenue figure; booking that
/// (only ever from an [`RateSource::Official`] rate) is
/// `monetization`'s job (FP-29), not this crate's.
pub fn report_row_for(
    id: impl Into<String>,
    attribution: &Attribution,
) -> ReferralResult<storage::ReportRow> {
    Ok(storage::ReportRow {
        id: id.into(),
        kind: ATTRIBUTION_REPORT_KIND.to_string(),
        generated_at: attribution.applied_at,
        summary: serde_json::to_string(attribution)?,
        value_usd_micros: 0,
    })
}

/// Persist an [`Attribution`], keyed by a caller-chosen id (e.g. the
/// intent id the link was attached to). Never called for an
/// [`AttributionContext::Cosante`] attribution, since
/// `ReferralBook::build_url` never produces one.
pub fn record_attribution(
    store: &dyn storage::Store,
    id: &str,
    attribution: &Attribution,
) -> ReferralResult<()> {
    store.put_report(&report_row_for(id, attribution)?)?;
    Ok(())
}

/// Read back every previously recorded [`Attribution`] generated at or
/// after `since`, decoded back out of its `storage::ReportRow` form.
/// Any `reports` row with a different `kind` (written by some other
/// crate) is skipped, not an error; a row tagged
/// [`ATTRIBUTION_REPORT_KIND`] whose `summary` fails to decode (should
/// never happen from [`record_attribution`] itself) is also skipped
/// rather than failing the whole read.
pub fn attributions_since(
    store: &dyn storage::Store,
    since: chrono::DateTime<chrono::Utc>,
) -> ReferralResult<Vec<(String, Attribution)>> {
    let rows = store.reports_since(since)?;
    let out = rows
        .into_iter()
        .filter(|row| row.kind == ATTRIBUTION_REPORT_KIND)
        .filter_map(|row| {
            serde_json::from_str::<Attribution>(&row.summary)
                .ok()
                .map(|attribution| (row.id, attribution))
        })
        .collect();
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rates::Rate;

    fn axiom_book() -> OwnerConfiguredBook {
        OwnerConfiguredBook::from_codes(vec![axiom::placeholder("MEMETRADER").unwrap()])
    }

    #[test]
    fn build_url_appends_ref_for_a_non_cosante_context() {
        let book = axiom_book();
        let (url, attribution) = book
            .build_url(
                &ReferralVenue::Axiom,
                "https://axiom.trade/meme/ABC123",
                AttributionContext::PersonalTrading,
            )
            .unwrap();
        assert_eq!(url, "https://axiom.trade/meme/ABC123?ref=MEMETRADER");
        assert_eq!(attribution.venue, ReferralVenue::Axiom);
        assert_eq!(attribution.context, AttributionContext::PersonalTrading);
    }

    #[test]
    fn build_url_refuses_cosante_context_even_with_a_configured_code() {
        let book = axiom_book();
        let result = book.build_url(
            &ReferralVenue::Axiom,
            "https://axiom.trade/meme/ABC123",
            AttributionContext::Cosante,
        );
        assert!(matches!(result, Err(ReferralError::CosanteRefBlocked)));
    }

    #[test]
    fn build_url_refuses_an_unconfigured_venue() {
        let book = axiom_book();
        let result = book.build_url(
            &ReferralVenue::Gmgn,
            "https://gmgn.ai/meme/ABC123",
            AttributionContext::PersonalTrading,
        );
        assert!(matches!(result, Err(ReferralError::NoCodeForVenue(_))));
    }

    #[test]
    fn code_for_finds_the_configured_venue_only() {
        let book = axiom_book();
        assert!(book.code_for(&ReferralVenue::Axiom).is_some());
        assert!(book.code_for(&ReferralVenue::Gmgn).is_none());
    }

    #[test]
    fn attribution_round_trips_through_storage() {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("db.redb")).unwrap();
        let attribution = Attribution {
            venue: ReferralVenue::Axiom,
            context: AttributionContext::PersonalTrading,
            applied_at: chrono::Utc::now(),
        };

        record_attribution(&db, "intent-1", &attribution).unwrap();

        let since = attribution.applied_at - chrono::Duration::seconds(1);
        let found = attributions_since(&db, since).unwrap();
        assert_eq!(found, vec![("intent-1".to_string(), attribution)]);
    }

    #[test]
    fn missing_attribution_reads_back_as_empty() {
        let dir = tempfile::tempdir().unwrap();
        let db = storage::open(dir.path().join("db.redb")).unwrap();

        let found =
            attributions_since(&db, chrono::Utc::now() - chrono::Duration::days(1)).unwrap();
        assert!(found.is_empty());
    }

    #[test]
    fn rate_type_is_reachable_from_crate_root() {
        let rate = Rate::official(100);
        assert_eq!(rate.bookable_share_bps(), Some(100));
    }
}
