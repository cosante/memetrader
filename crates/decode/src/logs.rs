//! Log-line parsing shared by every decoder that reads an Anchor `emit!`
//! self-CPI event out of a transaction's log lines (`pump_events.rs`,
//! `jupiter.rs`) rather than out of account bytes. Anchor's `emit!` logs
//! the event as `Program data: <base64 of disc(8) + borsh fields>` on its
//! own program's log stream — this module only ever extracts and
//! base64-decodes that one line shape; it never interprets `Program log:`
//! free text as structured data (that line shape carries no schema and is
//! not decoded here).

use base64::Engine;

const PROGRAM_DATA_PREFIX: &str = "Program data: ";

/// Base64-decodes every `Program data: ...` line in `logs`, in order. A
/// malformed base64 payload is skipped rather than treated as an error —
/// `Program data:` is also used by programs for CPI return-data framing
/// unrelated to this crate's events, so a decode failure here just means
/// "not one of ours", not "truncated input".
pub fn program_data_payloads(logs: &[String]) -> Vec<Vec<u8>> {
    logs.iter()
        .filter_map(|line| line.strip_prefix(PROGRAM_DATA_PREFIX))
        .filter_map(|b64| base64::engine::general_purpose::STANDARD.decode(b64).ok())
        .collect()
}

/// The first [`program_data_payloads`] entry whose leading 8 bytes equal
/// `discriminator`, if any — the shape every `pump_events`/`jupiter` event
/// lookup needs.
pub fn find_by_discriminator(logs: &[String], discriminator: [u8; 8]) -> Option<Vec<u8>> {
    program_data_payloads(logs)
        .into_iter()
        .find(|payload| payload.len() >= 8 && payload[..8] == discriminator)
}

/// One `Program data:` payload, attributed to the program whose
/// invocation was on top of the log's call stack when it was logged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramData {
    pub program_id: String,
    pub payload: Vec<u8>,
}

/// Like [`program_data_payloads`], but keeps which program emitted each
/// payload, by following the runtime's own `Program <id> invoke [n]` /
/// `Program <id> success` / `Program <id> failed: ...` lines.
///
/// This matters because Anchor event discriminators are
/// `sha256("event:<Name>")[..8]` with no program in the hash: every
/// Anchor program that names an event `SwapEvent` (Raydium CP-Swap,
/// Raydium CLMM and many others) logs the same eight leading bytes. A
/// decoder that keys on the discriminator alone can read one program's
/// event with another's layout. Payloads logged with no open invocation
/// (truncated logs) are dropped, not guessed.
pub fn program_data_by_program(logs: &[String]) -> Vec<ProgramData> {
    program_data_with_frames(logs)
        .into_iter()
        .filter_map(|(program_id, payload)| {
            program_id.map(|program_id| ProgramData {
                program_id,
                payload,
            })
        })
        .collect()
}

/// Every decodable `Program data:` payload, in order, with the program
/// whose invocation was open when it was logged, or `None` when the log
/// carries no `invoke` lines around it (hand-built or truncated logs).
pub(crate) fn program_data_with_frames(logs: &[String]) -> Vec<(Option<String>, Vec<u8>)> {
    let mut stack: Vec<&str> = Vec::new();
    let mut out = Vec::new();
    for line in logs {
        if let Some(b64) = line.strip_prefix(PROGRAM_DATA_PREFIX) {
            if let Ok(payload) = base64::engine::general_purpose::STANDARD.decode(b64) {
                out.push((stack.last().map(|id| (*id).to_string()), payload));
            }
            continue;
        }
        let Some(rest) = line.strip_prefix("Program ") else {
            continue;
        };
        let mut parts = rest.splitn(2, ' ');
        let (Some(id), Some(tail)) = (parts.next(), parts.next()) else {
            continue;
        };
        if tail.starts_with("invoke [") {
            stack.push(id);
        } else if (tail == "success" || tail.starts_with("failed")) && stack.last() == Some(&id) {
            stack.pop();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(bytes: &[u8]) -> String {
        base64::engine::general_purpose::STANDARD.encode(bytes)
    }

    #[test]
    fn extracts_every_program_data_line_in_order() {
        let logs = vec![
            "Program 11111111111111111111111111111111 invoke [1]".to_string(),
            format!("Program data: {}", b64(&[1, 2, 3])),
            "Program log: some text".to_string(),
            format!("Program data: {}", b64(&[4, 5])),
        ];
        let payloads = program_data_payloads(&logs);
        assert_eq!(payloads, vec![vec![1, 2, 3], vec![4, 5]]);
    }

    #[test]
    fn a_malformed_base64_line_is_skipped_not_an_error() {
        let logs = vec![
            "Program data: not-valid-base64!!!".to_string(),
            format!("Program data: {}", b64(&[9])),
        ];
        assert_eq!(program_data_payloads(&logs), vec![vec![9]]);
    }

    #[test]
    fn find_by_discriminator_matches_only_the_right_prefix() {
        let logs = vec![
            format!("Program data: {}", b64(&[0xAA; 8])),
            format!(
                "Program data: {}",
                b64(&[0xBB, 0xBB, 0xBB, 0xBB, 0xBB, 0xBB, 0xBB, 0xBB, 42])
            ),
        ];
        let found = find_by_discriminator(&logs, [0xBB; 8]).expect("a match");
        assert_eq!(
            found,
            vec![0xBB, 0xBB, 0xBB, 0xBB, 0xBB, 0xBB, 0xBB, 0xBB, 42]
        );
    }

    #[test]
    fn find_by_discriminator_returns_none_when_nothing_matches() {
        let logs = vec![format!("Program data: {}", b64(&[1; 8]))];
        assert!(find_by_discriminator(&logs, [2; 8]).is_none());
    }

    #[test]
    fn a_payload_shorter_than_the_discriminator_never_matches() {
        let logs = vec![format!("Program data: {}", b64(&[1, 2]))];
        assert!(find_by_discriminator(&logs, [1, 2, 0, 0, 0, 0, 0, 0]).is_none());
    }

    #[test]
    fn program_data_is_attributed_to_the_innermost_open_invocation() {
        let logs: Vec<String> = [
            "Program Outer111 invoke [1]".to_string(),
            format!("Program data: {}", b64(&[1; 9])),
            "Program Inner222 invoke [2]".to_string(),
            format!("Program data: {}", b64(&[2; 9])),
            "Program Inner222 consumed 100 of 200 compute units".to_string(),
            "Program Inner222 success".to_string(),
            format!("Program data: {}", b64(&[3; 9])),
            "Program Outer111 success".to_string(),
            format!("Program data: {}", b64(&[4; 9])),
        ]
        .into();
        let got = program_data_by_program(&logs);
        let ids: Vec<(&str, u8)> = got
            .iter()
            .map(|d| (d.program_id.as_str(), d.payload[0]))
            .collect();
        assert_eq!(ids, vec![("Outer111", 1), ("Inner222", 2), ("Outer111", 3)]);
    }
}
