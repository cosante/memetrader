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
}
