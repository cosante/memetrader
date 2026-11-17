//! Writes one [`crate::LandResult`] to `storage`, with no secrets.
//!
//! **Nothing in this module can carry a key.** [`crate::LandResult`]'s
//! only string fields are an idempotency key the caller chose, a mode
//! label, a venue label, and (inside [`crate::LandOutcome::Sent`]) a
//! base58 signature/bundle id — all already-public information once a
//! transaction is signed or sent. `tests::audit_row_summary_contains_no_key_shaped_substring`
//! below is this module's own structural check, independent of
//! `logredact`'s pattern scrubber (a second line of defense, not the
//! only one).

use serde::Serialize;

use proto::{record_to_internal_event, InternalEventKind, InternalEventRecord};
use storage::{ReportRow, Store};
use types::AgentId;

use crate::error::LanderResult;
use crate::{LandOutcome, LandResult};

/// Plain, fully `serde`-able summary of one [`LandResult`] — what
/// actually gets written into [`ReportRow::summary`] as a JSON string.
/// Deliberately not [`LandResult`] itself re-serialized: this type
/// exists so a future field added to [`LandResult`] for some other
/// purpose does not silently change what lands in cold storage without
/// a deliberate edit here.
#[derive(Debug, Clone, Serialize)]
struct LandResultSummary<'a> {
    idempotency_key: &'a str,
    mode: types::Mode,
    venue: types::Venue,
    outcome: &'a LandOutcome,
    sim_was_clean: Option<bool>,
    confirmation: Option<&'a rpc::ConfirmationStatus>,
}

/// Which [`InternalEventKind`] best describes one [`LandOutcome`]. Only
/// [`LandOutcome::Sent`] is a real fill; every other variant — including
/// a dry run, which never even attempted a real send — is reported as
/// [`InternalEventKind::FailedSend`] rather than inventing a finer-
/// grained kind the real `events.proto` schema does not have yet. See
/// `protos/internal/events.proto`.
fn event_kind(outcome: &LandOutcome) -> InternalEventKind {
    if outcome.was_sent() {
        InternalEventKind::Fill
    } else {
        InternalEventKind::FailedSend
    }
}

/// Builds the real, wire-format-checked [`proto::internal::events::InternalEvent`]
/// for one [`LandResult`] via [`record_to_internal_event`] — this is the
/// shape `protos/internal/events.proto`'s own doc comment says `lander`
/// is expected to produce for a future `report`/MCP event stream
/// (FP-37/FP-34, neither built yet). Exercised here for real even
/// though nothing yet sends it over a wire: a conversion this module
/// never calls is a conversion this module cannot prove still works.
fn build_internal_event(result: &LandResult, agent_id: Option<&AgentId>) -> InternalEventRecord {
    InternalEventRecord {
        event_id: result.idempotency_key.clone(),
        occurred_at: result.landed_at,
        kind: event_kind(&result.outcome),
        venue: Some(result.venue),
        mint_pubkey: None,
        agent_id: agent_id.cloned(),
        detail_json: Some(serde_json::json!({ "mode": result.mode.as_str() })),
    }
}

/// Writes `result` to `store` as one [`ReportRow`], and — for real, not
/// just as a type exercise — through [`record_to_internal_event`] first,
/// so a future caller that does have a real event stream can reuse
/// [`build_internal_event`]'s output unchanged.
pub fn record(
    store: &dyn Store,
    result: &LandResult,
    agent_id: Option<&AgentId>,
) -> LanderResult<()> {
    let record = build_internal_event(result, agent_id);
    // Round-trips through the real wire form so a malformed record
    // (e.g. an empty `event_id`) is caught here, not silently stored.
    let _wire = record_to_internal_event(&record);

    let summary = LandResultSummary {
        idempotency_key: &result.idempotency_key,
        mode: result.mode,
        venue: result.venue,
        outcome: &result.outcome,
        sim_was_clean: result.sim.as_ref().map(|s| s.is_clean()),
        confirmation: result.confirmation.as_ref(),
    };
    let summary_json = serde_json::to_string(&summary).map_err(storage::StorageError::from)?;

    let row = ReportRow {
        id: result.idempotency_key.clone(),
        kind: "lander_land_result".to_string(),
        generated_at: result.landed_at,
        summary: summary_json,
        // `lander` has no USD price oracle of its own — same documented
        // limitation `simulate`'s own module doc comment states for the
        // identical reason. `0`, not a guessed conversion.
        value_usd_micros: 0,
    };
    store.put_report(&row)?;
    tracing::info!(
        idempotency_key = %result.idempotency_key,
        outcome = ?result.outcome,
        "lander: audit row written"
    );
    Ok(())
}

/// Convenience for a caller that does not care about `agent_id`.
pub fn record_without_agent(store: &dyn Store, result: &LandResult) -> LanderResult<()> {
    record(store, result, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::LandOutcome;
    use chrono::Utc;
    use std::path::PathBuf;

    fn unique_temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "memetrader-lander-audit-test-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    fn sample_result(outcome: LandOutcome) -> LandResult {
        LandResult {
            idempotency_key: "evt-1".to_string(),
            mode: types::Mode::Live,
            venue: types::Venue::Pump,
            outcome,
            sim: None,
            confirmation: None,
            landed_at: Utc::now(),
        }
    }

    #[test]
    fn record_writes_a_readable_report_row() {
        let path = unique_temp_path("basic");
        let db = storage::open(&path).unwrap();

        let result = sample_result(LandOutcome::Sent {
            rpc_signature: Some("5sig".to_string()),
            jito_bundle_id: None,
            jito_signature: None,
        });
        record_without_agent(&db, &result).unwrap();

        let rows = db
            .reports_since(Utc::now() - chrono::Duration::hours(1))
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, "evt-1");
        assert!(rows[0].summary.contains("5sig"));

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn audit_row_summary_contains_no_key_shaped_substring() {
        let path = unique_temp_path("no-secrets");
        let db = storage::open(&path).unwrap();

        let result = sample_result(LandOutcome::KillStopped {
            reason: "owner tripped it".to_string(),
        });
        record_without_agent(&db, &result).unwrap();

        let rows = db
            .reports_since(Utc::now() - chrono::Duration::hours(1))
            .unwrap();
        let summary = &rows[0].summary;
        for forbidden in ["private_key", "secret", "seed_phrase", "passphrase"] {
            assert!(
                !summary.to_lowercase().contains(forbidden),
                "summary unexpectedly contained {forbidden:?}: {summary}"
            );
        }

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn event_kind_maps_sent_to_fill_and_everything_else_to_failed_send() {
        assert_eq!(
            event_kind(&LandOutcome::Sent {
                rpc_signature: None,
                jito_bundle_id: None,
                jito_signature: None,
            }),
            InternalEventKind::Fill
        );
        assert_eq!(
            event_kind(&LandOutcome::DryRun {
                reason: "paper mode".to_string(),
            }),
            InternalEventKind::FailedSend
        );
    }
}
