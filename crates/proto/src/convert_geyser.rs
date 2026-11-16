//! Conversion from `vendor::yellowstone::extras::GeyserAccountExtra` (a
//! frozen, hand-written fixture shape — see
//! `protos/vendor/yellowstone/README.md`; the real Yellowstone
//! `SubscribeUpdate` comes from the official `yellowstone-grpc-proto`
//! crate that `ingest`, FP-10, is specified to depend on directly) into
//! [`GeyserAccountSnapshot`], a minimal, allocation-light view `ingest`
//! can build a real `types::MarketEvent` from later. Never panics on a
//! malformed frame — returns [`ConversionError`] instead, per FP-09's
//! acceptance criteria.

use std::str::FromStr;

use chrono::{DateTime, TimeZone, Utc};
use solana_pubkey::Pubkey;

use crate::error::ConversionError;
use crate::vendor::yellowstone::extras::GeyserAccountExtra;

/// Minimal, owned view of one account-update frame. Deliberately does not
/// keep the raw account `data` bytes around (only its length) — this
/// crate has no opinion on how `decode`/`ingest` want to parse account
/// data, and copying it here would be wasted work for every caller that
/// only needs slot/lamports bookkeeping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeyserAccountSnapshot {
    pub pubkey: Pubkey,
    pub slot: u64,
    pub lamports: u64,
    pub data_len: usize,
    pub observed_at: DateTime<Utc>,
}

/// Parses the wire form. Returns [`ConversionError`] — never panics — on
/// a missing/malformed `pubkey` or an out-of-range timestamp.
pub fn geyser_extra_to_account_snapshot(
    frame: &GeyserAccountExtra,
) -> Result<GeyserAccountSnapshot, ConversionError> {
    if frame.pubkey.is_empty() {
        return Err(ConversionError::missing("pubkey"));
    }

    let pubkey = Pubkey::from_str(&frame.pubkey)
        .map_err(|_| ConversionError::invalid("pubkey", "not valid base58 pubkey"))?;

    let observed_at = Utc
        .timestamp_millis_opt(frame.observed_at_unix_ms)
        .single()
        .ok_or_else(|| ConversionError::invalid("observed_at_unix_ms", "out of range"))?;

    Ok(GeyserAccountSnapshot {
        pubkey,
        slot: frame.slot,
        lamports: frame.lamports,
        data_len: frame.data.len(),
        observed_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_frame() -> GeyserAccountExtra {
        GeyserAccountExtra {
            pubkey: "11111111111111111111111111111111".to_string(),
            slot: 123_456_789,
            lamports: 2_039_280,
            data: vec![0u8; 165],
            observed_at_unix_ms: 1_795_000_000_000,
        }
    }

    #[test]
    fn well_formed_frame_converts_cleanly() {
        let snapshot = geyser_extra_to_account_snapshot(&sample_frame()).expect("converts");
        assert_eq!(snapshot.slot, 123_456_789);
        assert_eq!(snapshot.lamports, 2_039_280);
        assert_eq!(snapshot.data_len, 165);
    }

    #[test]
    fn empty_pubkey_errors_instead_of_panicking() {
        let mut frame = sample_frame();
        frame.pubkey.clear();

        assert_eq!(
            geyser_extra_to_account_snapshot(&frame).unwrap_err(),
            ConversionError::missing("pubkey")
        );
    }

    #[test]
    fn malformed_pubkey_errors_instead_of_panicking() {
        let mut frame = sample_frame();
        frame.pubkey = "not-a-real-pubkey".to_string();

        assert!(geyser_extra_to_account_snapshot(&frame).is_err());
    }
}
