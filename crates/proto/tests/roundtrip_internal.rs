//! Integration-level round-trip test for the internal event proto,
//! exercised through the crate's public API only (no `pub(crate)`
//! internals), matching FP-09's named `tests/roundtrip_internal.rs`.

use chrono::{TimeZone, Utc};
use proto::{
    internal_event_to_record, record_to_internal_event, InternalEventKind, InternalEventRecord,
};
use std::str::FromStr;
use types::{AgentId, Venue};

#[test]
fn internal_event_round_trips_through_the_generated_proto() {
    let record = InternalEventRecord {
        event_id: "evt-roundtrip-1".to_string(),
        occurred_at: Utc.with_ymd_and_hms(2026, 11, 17, 9, 30, 0).unwrap(),
        kind: InternalEventKind::PoolUpdate,
        venue: Some(Venue::PumpSwap),
        mint_pubkey: Some(
            solana_pubkey::Pubkey::from_str("So11111111111111111111111111111111111111112").unwrap(),
        ),
        agent_id: Some(AgentId::GrokBot),
        detail_json: Some(serde_json::json!({"reserves_lamports": 42_000_000})),
    };

    let wire = record_to_internal_event(&record);
    let decoded = internal_event_to_record(&wire).expect("round trip decodes cleanly");

    assert_eq!(decoded, record);
}

#[test]
fn internal_event_round_trips_with_every_optional_field_absent() {
    let record = InternalEventRecord {
        event_id: "evt-roundtrip-2".to_string(),
        occurred_at: Utc.with_ymd_and_hms(2026, 11, 17, 0, 0, 0).unwrap(),
        kind: InternalEventKind::AgentVote,
        venue: None,
        mint_pubkey: None,
        agent_id: None,
        detail_json: None,
    };

    let wire = record_to_internal_event(&record);
    let decoded = internal_event_to_record(&wire).expect("round trip decodes cleanly");

    assert_eq!(decoded, record);
}
