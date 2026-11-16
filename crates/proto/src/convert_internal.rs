//! Conversion between `internal::events::InternalEvent` (the wire form
//! generated from `protos/internal/events.proto`) and
//! [`InternalEventRecord`] (an ergonomic Rust-side form), used wherever
//! the future `report`/MCP event streams (FP-37, FP-34) read or write an
//! audit row. Neither side of this conversion handles a key, seed, or
//! signer handle — see `protos/internal/events.proto` for the full field
//! list and its secret-free contract.

use std::str::FromStr;

use chrono::{DateTime, TimeZone, Utc};
use solana_pubkey::Pubkey;
use types::{AgentId, Venue};

use crate::error::ConversionError;
use crate::internal::events::{EventKind, InternalEvent};

/// Which kind of internal event occurred. Mirrors `EventKind` in
/// `events.proto` 1:1, kept as its own Rust enum (rather than re-exporting
/// the generated `EventKind` directly) so call sites outside this crate
/// never have to know the proto's `i32`-backed representation or its
/// `Unspecified` zero-value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InternalEventKind {
    Fill,
    FailedSend,
    PoolUpdate,
    KillSwitchTripped,
    PolicyChange,
    AgentVote,
}

impl InternalEventKind {
    fn to_proto(self) -> EventKind {
        match self {
            InternalEventKind::Fill => EventKind::Fill,
            InternalEventKind::FailedSend => EventKind::FailedSend,
            InternalEventKind::PoolUpdate => EventKind::PoolUpdate,
            InternalEventKind::KillSwitchTripped => EventKind::KillSwitchTripped,
            InternalEventKind::PolicyChange => EventKind::PolicyChange,
            InternalEventKind::AgentVote => EventKind::AgentVote,
        }
    }

    fn from_proto(kind: EventKind) -> Result<Self, ConversionError> {
        match kind {
            EventKind::Fill => Ok(InternalEventKind::Fill),
            EventKind::FailedSend => Ok(InternalEventKind::FailedSend),
            EventKind::PoolUpdate => Ok(InternalEventKind::PoolUpdate),
            EventKind::KillSwitchTripped => Ok(InternalEventKind::KillSwitchTripped),
            EventKind::PolicyChange => Ok(InternalEventKind::PolicyChange),
            EventKind::AgentVote => Ok(InternalEventKind::AgentVote),
            EventKind::Unspecified => Err(ConversionError::missing("kind")),
        }
    }
}

/// Ergonomic Rust-side form of one `InternalEvent` row. `report`/MCP
/// streams build this and hand it to [`record_to_internal_event`] to get
/// the wire form, and do the reverse with [`internal_event_to_record`] on
/// read.
#[derive(Debug, Clone, PartialEq)]
pub struct InternalEventRecord {
    pub event_id: String,
    pub occurred_at: DateTime<Utc>,
    pub kind: InternalEventKind,
    pub venue: Option<Venue>,
    pub mint_pubkey: Option<Pubkey>,
    pub agent_id: Option<AgentId>,
    pub detail_json: Option<serde_json::Value>,
}

/// Builds the wire form. Never fails — every field on the Rust side is
/// already well-formed by construction.
pub fn record_to_internal_event(record: &InternalEventRecord) -> InternalEvent {
    InternalEvent {
        event_id: record.event_id.clone(),
        occurred_at_unix_ms: record.occurred_at.timestamp_millis(),
        kind: record.kind.to_proto() as i32,
        venue: record
            .venue
            .map(|v| v.as_str().to_string())
            .unwrap_or_default(),
        mint_pubkey: record
            .mint_pubkey
            .map(|pk| pk.to_string())
            .unwrap_or_default(),
        agent_id: record
            .agent_id
            .as_ref()
            .map(|a| a.as_str().to_string())
            .unwrap_or_default(),
        detail_json: record
            .detail_json
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default(),
    }
}

/// Parses the wire form. Returns [`ConversionError`] — never panics — on
/// a missing `event_id`, an unknown `kind` tag, an out-of-range
/// timestamp, a malformed `mint_pubkey`, or malformed `detail_json`.
pub fn internal_event_to_record(
    event: &InternalEvent,
) -> Result<InternalEventRecord, ConversionError> {
    if event.event_id.is_empty() {
        return Err(ConversionError::missing("event_id"));
    }

    let kind_tag = EventKind::try_from(event.kind)
        .map_err(|_| ConversionError::invalid("kind", format!("unknown tag {}", event.kind)))?;
    let kind = InternalEventKind::from_proto(kind_tag)?;

    let occurred_at = Utc
        .timestamp_millis_opt(event.occurred_at_unix_ms)
        .single()
        .ok_or_else(|| ConversionError::invalid("occurred_at_unix_ms", "out of range"))?;

    let venue = if event.venue.is_empty() {
        None
    } else {
        Some(
            Venue::from_str(&event.venue)
                .map_err(|_| ConversionError::invalid("venue", "unknown venue"))?,
        )
    };
    let agent_id = if event.agent_id.is_empty() {
        None
    } else {
        Some(
            AgentId::from_str(&event.agent_id)
                .map_err(|_| ConversionError::invalid("agent_id", "empty agent id"))?,
        )
    };

    let mint_pubkey = if event.mint_pubkey.is_empty() {
        None
    } else {
        Some(
            Pubkey::from_str(&event.mint_pubkey)
                .map_err(|_| ConversionError::invalid("mint_pubkey", "not valid base58 pubkey"))?,
        )
    };

    let detail_json = if event.detail_json.is_empty() {
        None
    } else {
        Some(
            serde_json::from_str(&event.detail_json)
                .map_err(|err| ConversionError::invalid("detail_json", err.to_string()))?,
        )
    };

    Ok(InternalEventRecord {
        event_id: event.event_id.clone(),
        occurred_at,
        kind,
        venue,
        mint_pubkey,
        agent_id,
        detail_json,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_record() -> InternalEventRecord {
        InternalEventRecord {
            event_id: "evt-1".to_string(),
            occurred_at: Utc.with_ymd_and_hms(2026, 11, 16, 12, 0, 0).unwrap(),
            kind: InternalEventKind::Fill,
            venue: Some(Venue::Pump),
            mint_pubkey: Some(Pubkey::from_str("11111111111111111111111111111111").unwrap()),
            agent_id: Some(AgentId::ClaudeCode),
            detail_json: Some(serde_json::json!({"lamports": 1_000_000})),
        }
    }

    #[test]
    fn full_record_round_trips_through_the_wire_form() {
        let record = sample_record();
        let wire = record_to_internal_event(&record);
        let back = internal_event_to_record(&wire).expect("round trip decodes");
        assert_eq!(back, record);
    }

    #[test]
    fn minimal_record_with_no_optional_fields_round_trips() {
        let record = InternalEventRecord {
            event_id: "evt-2".to_string(),
            occurred_at: Utc.with_ymd_and_hms(2026, 11, 16, 0, 0, 0).unwrap(),
            kind: InternalEventKind::KillSwitchTripped,
            venue: None,
            mint_pubkey: None,
            agent_id: None,
            detail_json: None,
        };

        let wire = record_to_internal_event(&record);
        let back = internal_event_to_record(&wire).expect("round trip decodes");
        assert_eq!(back, record);
    }

    #[test]
    fn empty_event_id_is_rejected_not_panicking() {
        let mut wire = record_to_internal_event(&sample_record());
        wire.event_id.clear();

        let err = internal_event_to_record(&wire).unwrap_err();
        assert_eq!(err, ConversionError::missing("event_id"));
    }

    #[test]
    fn unspecified_kind_is_rejected() {
        let mut wire = record_to_internal_event(&sample_record());
        wire.kind = EventKind::Unspecified as i32;

        let err = internal_event_to_record(&wire).unwrap_err();
        assert_eq!(err, ConversionError::missing("kind"));
    }

    #[test]
    fn unknown_kind_tag_errors_instead_of_panicking() {
        let mut wire = record_to_internal_event(&sample_record());
        wire.kind = 999;

        let err = internal_event_to_record(&wire);
        assert!(err.is_err());
    }

    #[test]
    fn malformed_mint_pubkey_errors_instead_of_panicking() {
        let mut wire = record_to_internal_event(&sample_record());
        wire.mint_pubkey = "not-a-real-pubkey".to_string();

        let err = internal_event_to_record(&wire);
        assert!(err.is_err());
    }

    #[test]
    fn malformed_detail_json_errors_instead_of_panicking() {
        let mut wire = record_to_internal_event(&sample_record());
        wire.detail_json = "{not json".to_string();

        let err = internal_event_to_record(&wire);
        assert!(err.is_err());
    }
}
