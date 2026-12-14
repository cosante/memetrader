//! Jupiter aggregator (program [`crate::ids::JUPITER_V6`]) route/event
//! decode, read from a transaction's log lines like `pump_events.rs`.
//!
//! Jupiter v6's router CPIs into whichever underlying AMM a route hop
//! uses (pump.fun, Raydium, Meteora, ...) — the swapped amounts for each
//! hop are usually easiest to read from that underlying program's own
//! event (`pump_events::PumpTradeEvent` and friends), not from Jupiter's
//! own log. This module exists for the one thing only Jupiter's own log
//! carries: the aggregator-level `amm`/mint/amount summary it self-emits
//! per hop via `emit_cpi!`.
//!
//! **Discriminator provenance differs from every other module in this
//! crate, and that gap is intentional, not hidden:** no public IDL for
//! Jupiter v6 was found during this task (its on-chain IDL account was
//! not fetched), so [`SWAP_EVENT_DISCRIMINATOR`] below is *derived*, not
//! *read from a fetched IDL* — `sha256(b"event:SwapEvent")[..8]`, the same
//! Anchor convention this crate's other, IDL-verified discriminators were
//! independently confirmed to follow (see `pump.rs`'s doc comment and
//! `tests/pump_fixtures.rs`). The field name `SwapEvent` and its five
//! fields (`amm`, `input_mint`, `input_amount`, `output_mint`,
//! `output_amount`) are the Jupiter v6 event every other Solana trading
//! bot in the ecosystem is built against, but that specific name/field
//! match was not independently re-verified against Jupiter's own source
//! within this task — re-confirm against Jupiter's on-chain IDL account
//! before trusting this for a real trade.

use solana_sdk::pubkey::Pubkey;

use crate::error::{DecodeError, DecodeResult};
use crate::ids::JUPITER_V6;
use crate::logs::program_data_with_frames;
use crate::ByteCursor;

/// `sha256(b"event:SwapEvent")[..8]` — see this module's doc comment for
/// the residual, explicitly-flagged confidence gap on the event name
/// itself (the derivation formula is independently verified elsewhere in
/// this crate).
pub const SWAP_EVENT_DISCRIMINATOR: [u8; 8] = [64, 198, 205, 232, 38, 8, 113, 226];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JupiterSwapEvent {
    pub amm: Pubkey,
    pub input_mint: Pubkey,
    pub input_amount: u64,
    pub output_mint: Pubkey,
    pub output_amount: u64,
}

impl JupiterSwapEvent {
    pub fn decode(payload: &[u8]) -> DecodeResult<Self> {
        let mut cursor = ByteCursor::new(payload, "Jupiter SwapEvent");
        let disc = cursor.discriminator()?;
        if disc != SWAP_EVENT_DISCRIMINATOR {
            return Err(DecodeError::DiscriminatorMismatch {
                what: "Jupiter SwapEvent",
                got: disc,
            });
        }
        Ok(Self {
            amm: cursor.pubkey("amm")?,
            input_mint: cursor.pubkey("input_mint")?,
            input_amount: cursor.u64()?,
            output_mint: cursor.pubkey("output_mint")?,
            output_amount: cursor.u64()?,
        })
    }

    /// Decodes every `SwapEvent` found in `logs`, in log order — a route
    /// with N hops self-logs N of these.
    ///
    /// `sha256("event:SwapEvent")` has no program in it, so Raydium
    /// CP-Swap and CLMM (which a Jupiter route often calls into) log
    /// payloads with this exact discriminator and a different layout.
    /// A payload logged inside another program's invocation frame is
    /// therefore skipped; one inside Jupiter's own frame, or with no
    /// frame information at all, is decoded as before. A payload that
    /// fails to decode is skipped rather than ending the scan.
    pub fn find_all_in_logs(logs: &[String]) -> Vec<Self> {
        program_data_with_frames(logs)
            .into_iter()
            .filter(|(program_id, payload)| {
                program_id.as_deref().is_none_or(|id| id == JUPITER_V6)
                    && payload.len() >= 8
                    && payload[..8] == SWAP_EVENT_DISCRIMINATOR
            })
            .filter_map(|(_, payload)| Self::decode(&payload).ok())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use sha2::{Digest, Sha256};

    fn event_payload(output_amount: u64) -> Vec<u8> {
        let mut bytes = SWAP_EVENT_DISCRIMINATOR.to_vec();
        bytes.extend_from_slice(&[1u8; 32]); // amm
        bytes.extend_from_slice(&[2u8; 32]); // input_mint
        bytes.extend_from_slice(&1_000_000u64.to_le_bytes()); // input_amount
        bytes.extend_from_slice(&[3u8; 32]); // output_mint
        bytes.extend_from_slice(&output_amount.to_le_bytes());
        bytes
    }

    #[test]
    fn the_hardcoded_discriminator_matches_the_anchor_event_formula() {
        let digest = Sha256::digest(b"event:SwapEvent");
        assert_eq!(&digest[..8], SWAP_EVENT_DISCRIMINATOR);
    }

    #[test]
    fn decodes_a_well_formed_swap_event() {
        let event = JupiterSwapEvent::decode(&event_payload(500)).expect("decodes");
        assert_eq!(event.input_amount, 1_000_000);
        assert_eq!(event.output_amount, 500);
        assert_eq!(event.amm.to_bytes(), [1u8; 32]);
    }

    #[test]
    fn finds_every_hop_of_a_multi_hop_route_in_order() {
        let logs = vec![
            format!(
                "Program data: {}",
                base64::engine::general_purpose::STANDARD.encode(event_payload(100))
            ),
            "Program log: hop 2".to_string(),
            format!(
                "Program data: {}",
                base64::engine::general_purpose::STANDARD.encode(event_payload(200))
            ),
        ];
        let events = JupiterSwapEvent::find_all_in_logs(&logs);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].output_amount, 100);
        assert_eq!(events[1].output_amount, 200);
    }

    #[test]
    fn no_swap_events_in_logs_returns_an_empty_vec_not_an_error() {
        let logs = vec!["Program log: unrelated".to_string()];
        assert!(JupiterSwapEvent::find_all_in_logs(&logs).is_empty());
    }

    #[test]
    fn a_mismatched_discriminator_is_a_typed_error() {
        let bytes = [0u8; 80];
        assert!(JupiterSwapEvent::decode(&bytes).is_err());
    }

    #[test]
    fn a_same_named_event_from_another_program_is_not_read_as_jupiters() {
        let enc = |b: Vec<u8>| {
            format!(
                "Program data: {}",
                base64::engine::general_purpose::STANDARD.encode(b)
            )
        };
        let logs = vec![
            format!("Program {JUPITER_V6} invoke [1]"),
            "Program CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C invoke [2]".to_string(),
            enc(event_payload(999)),
            "Program CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C success".to_string(),
            enc(event_payload(100)),
            format!("Program {JUPITER_V6} success"),
        ];
        let events = JupiterSwapEvent::find_all_in_logs(&logs);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].output_amount, 100);
    }
}
