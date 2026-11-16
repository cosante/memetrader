//! pump.fun's `emit!`'d events (`CreateEvent`/`TradeEvent`/`CompleteEvent`)
//! — read from a transaction's log lines via `logs::find_by_discriminator`,
//! not from account bytes. Field layouts and discriminators are taken
//! verbatim from the same real IDL `pump.rs`'s doc comment cites.

use solana_sdk::pubkey::Pubkey;

use crate::error::{DecodeError, DecodeResult};
use crate::logs::find_by_discriminator;
use crate::ByteCursor;

/// `sha256(b"event:CreateEvent")[..8]`.
pub const CREATE_EVENT_DISCRIMINATOR: [u8; 8] = [27, 114, 169, 77, 222, 235, 99, 118];
/// `sha256(b"event:TradeEvent")[..8]`.
pub const TRADE_EVENT_DISCRIMINATOR: [u8; 8] = [189, 219, 127, 211, 78, 230, 97, 238];
/// `sha256(b"event:CompleteEvent")[..8]`.
pub const COMPLETE_EVENT_DISCRIMINATOR: [u8; 8] = [95, 114, 97, 156, 212, 46, 152, 8];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PumpCreateEvent {
    pub name: String,
    pub symbol: String,
    pub uri: String,
    pub mint: Pubkey,
    pub bonding_curve: Pubkey,
    pub user: Pubkey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PumpTradeEvent {
    pub mint: Pubkey,
    pub sol_amount: u64,
    pub token_amount: u64,
    pub is_buy: bool,
    pub user: Pubkey,
    pub timestamp: i64,
    pub virtual_sol_reserves: u64,
    pub virtual_token_reserves: u64,
    pub real_sol_reserves: u64,
    pub real_token_reserves: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PumpCompleteEvent {
    pub user: Pubkey,
    pub mint: Pubkey,
    pub bonding_curve: Pubkey,
    pub timestamp: i64,
}

fn decode_payload<T>(
    payload: &[u8],
    what: &'static str,
    expected: [u8; 8],
    body: impl FnOnce(&mut ByteCursor) -> DecodeResult<T>,
) -> DecodeResult<T> {
    let mut cursor = ByteCursor::new(payload, what);
    let disc = cursor.discriminator()?;
    if disc != expected {
        return Err(DecodeError::DiscriminatorMismatch { what, got: disc });
    }
    body(&mut cursor)
}

impl PumpCreateEvent {
    pub fn decode(payload: &[u8]) -> DecodeResult<Self> {
        decode_payload(
            payload,
            "pump CreateEvent",
            CREATE_EVENT_DISCRIMINATOR,
            |c| {
                Ok(Self {
                    name: c.borsh_string("name")?,
                    symbol: c.borsh_string("symbol")?,
                    uri: c.borsh_string("uri")?,
                    mint: c.pubkey("mint")?,
                    bonding_curve: c.pubkey("bonding_curve")?,
                    user: c.pubkey("user")?,
                })
            },
        )
    }

    /// Finds and decodes the first `CreateEvent` in `logs`, if any.
    pub fn find_in_logs(logs: &[String]) -> DecodeResult<Option<Self>> {
        match find_by_discriminator(logs, CREATE_EVENT_DISCRIMINATOR) {
            Some(payload) => Self::decode(&payload).map(Some),
            None => Ok(None),
        }
    }
}

impl PumpTradeEvent {
    pub fn decode(payload: &[u8]) -> DecodeResult<Self> {
        decode_payload(payload, "pump TradeEvent", TRADE_EVENT_DISCRIMINATOR, |c| {
            Ok(Self {
                mint: c.pubkey("mint")?,
                sol_amount: c.u64()?,
                token_amount: c.u64()?,
                is_buy: c.bool()?,
                user: c.pubkey("user")?,
                timestamp: c.i64()?,
                virtual_sol_reserves: c.u64()?,
                virtual_token_reserves: c.u64()?,
                real_sol_reserves: c.u64()?,
                real_token_reserves: c.u64()?,
            })
        })
    }

    pub fn find_in_logs(logs: &[String]) -> DecodeResult<Option<Self>> {
        match find_by_discriminator(logs, TRADE_EVENT_DISCRIMINATOR) {
            Some(payload) => Self::decode(&payload).map(Some),
            None => Ok(None),
        }
    }
}

impl PumpCompleteEvent {
    pub fn decode(payload: &[u8]) -> DecodeResult<Self> {
        decode_payload(
            payload,
            "pump CompleteEvent",
            COMPLETE_EVENT_DISCRIMINATOR,
            |c| {
                Ok(Self {
                    user: c.pubkey("user")?,
                    mint: c.pubkey("mint")?,
                    bonding_curve: c.pubkey("bonding_curve")?,
                    timestamp: c.i64()?,
                })
            },
        )
    }

    pub fn find_in_logs(logs: &[String]) -> DecodeResult<Option<Self>> {
        match find_by_discriminator(logs, COMPLETE_EVENT_DISCRIMINATOR) {
            Some(payload) => Self::decode(&payload).map(Some),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;

    fn trade_event_payload(is_buy: bool) -> Vec<u8> {
        let mut bytes = TRADE_EVENT_DISCRIMINATOR.to_vec();
        bytes.extend_from_slice(&[1u8; 32]); // mint
        bytes.extend_from_slice(&100u64.to_le_bytes()); // sol_amount
        bytes.extend_from_slice(&2_000u64.to_le_bytes()); // token_amount
        bytes.push(if is_buy { 1 } else { 0 });
        bytes.extend_from_slice(&[2u8; 32]); // user
        bytes.extend_from_slice(&1_700_000_000i64.to_le_bytes()); // timestamp
        bytes.extend_from_slice(&30_000_000_000u64.to_le_bytes());
        bytes.extend_from_slice(&1_000_000_000u64.to_le_bytes());
        bytes.extend_from_slice(&5_100u64.to_le_bytes());
        bytes.extend_from_slice(&997_900u64.to_le_bytes());
        bytes
    }

    #[test]
    fn decodes_a_trade_event_payload_directly() {
        let event = PumpTradeEvent::decode(&trade_event_payload(true)).expect("decodes");
        assert!(event.is_buy);
        assert_eq!(event.sol_amount, 100);
        assert_eq!(event.token_amount, 2_000);
    }

    #[test]
    fn finds_a_trade_event_among_unrelated_log_lines() {
        let b64 = base64::engine::general_purpose::STANDARD.encode(trade_event_payload(false));
        let logs = vec![
            "Program 11111111111111111111111111111111 invoke [1]".to_string(),
            "Program log: Instruction: Sell".to_string(),
            format!("Program data: {b64}"),
            "Program 11111111111111111111111111111111 success".to_string(),
        ];
        let event = PumpTradeEvent::find_in_logs(&logs)
            .expect("decodes")
            .expect("a trade event is present");
        assert!(!event.is_buy);
    }

    #[test]
    fn returns_none_not_an_error_when_no_trade_event_is_present() {
        let logs = vec!["Program log: nothing here".to_string()];
        assert_eq!(PumpTradeEvent::find_in_logs(&logs).expect("no error"), None);
    }

    #[test]
    fn a_create_event_round_trips_its_three_strings_and_three_pubkeys() {
        let mut bytes = CREATE_EVENT_DISCRIMINATOR.to_vec();
        for s in ["Name", "SYM", "uri"] {
            bytes.extend_from_slice(&(s.len() as u32).to_le_bytes());
            bytes.extend_from_slice(s.as_bytes());
        }
        bytes.extend_from_slice(&[3u8; 32]);
        bytes.extend_from_slice(&[4u8; 32]);
        bytes.extend_from_slice(&[5u8; 32]);
        let event = PumpCreateEvent::decode(&bytes).expect("decodes");
        assert_eq!(event.name, "Name");
        assert_eq!(event.mint.to_bytes(), [3u8; 32]);
        assert_eq!(event.user.to_bytes(), [5u8; 32]);
    }

    #[test]
    fn a_complete_event_decodes_its_four_fields() {
        let mut bytes = COMPLETE_EVENT_DISCRIMINATOR.to_vec();
        bytes.extend_from_slice(&[6u8; 32]);
        bytes.extend_from_slice(&[7u8; 32]);
        bytes.extend_from_slice(&[8u8; 32]);
        bytes.extend_from_slice(&42i64.to_le_bytes());
        let event = PumpCompleteEvent::decode(&bytes).expect("decodes");
        assert_eq!(event.timestamp, 42);
    }

    #[test]
    fn a_mismatched_discriminator_is_a_typed_error() {
        let bytes = [0u8; 40];
        assert!(PumpTradeEvent::decode(&bytes).is_err());
    }
}
