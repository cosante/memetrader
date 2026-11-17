//! Optional memo instruction, against the real, currently-deployed SPL
//! Memo v2 program (`MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr`,
//! confirmed directly via `spl_memo::id()` on 2026-11-17).
//!
//! **Never carries anything but a short, caller-chosen, non-secret,
//! non-instruction string.** [`build`] rejects empty input, anything
//! over [`MAX_MEMO_BYTES`], and any text containing a null byte or an
//! ASCII control character — a memo is on-chain audit-log text, not a
//! place to smuggle a prompt-injection payload or an "ignore previous
//! instructions"-style string toward a future agent that reads it back.
//! It never includes a key, a seed phrase, or anything
//! [`logredact::Sensitive`] would flag.

use solana_sdk::instruction::{AccountMeta, Instruction};
use solana_sdk::pubkey::Pubkey;

use crate::error::{IxError, IxResult};

/// Solana transactions cap total size well under this; a memo this crate
/// builds is meant to be a short tag (an idempotency key, a strategy
/// name), not a payload — chosen as a conservative sub-slice of that
/// limit, not the protocol's own max.
pub const MAX_MEMO_BYTES: usize = 200;

/// Builds a memo instruction carrying `text`, optionally also marking
/// `signer` as a co-signer of the memo (the real program's own
/// convention for "this signer vouches for this text").
pub fn build(text: &str, signer: Option<&Pubkey>) -> IxResult<Instruction> {
    validate(text)?;
    let accounts = signer
        .map(|s| vec![AccountMeta::new_readonly(*s, true)])
        .unwrap_or_default();
    Ok(Instruction {
        program_id: crate::ids::memo_program_v2(),
        accounts,
        data: text.as_bytes().to_vec(),
    })
}

fn validate(text: &str) -> IxResult<()> {
    if text.is_empty() {
        return Err(IxError::invalid("memo", "must not be empty"));
    }
    if text.len() > MAX_MEMO_BYTES {
        return Err(IxError::invalid(
            "memo",
            format!("{} bytes exceeds the {MAX_MEMO_BYTES}-byte cap", text.len()),
        ));
    }
    if text.bytes().any(|b| b == 0 || (b < 0x20 && b != b'\n')) {
        return Err(IxError::invalid(
            "memo",
            "must not contain a null byte or an ASCII control character",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_against_the_real_memo_v2_program() {
        let ix = build("paper:run-42", None).unwrap();
        assert_eq!(
            ix.program_id.to_string(),
            "MemoSq4gqABAXKb96qnH8TysNcWxMyWCqXgDLGmfcHr"
        );
        assert_eq!(ix.data, b"paper:run-42");
    }

    #[test]
    fn optional_signer_is_included_read_only_and_signing() {
        let signer = Pubkey::new_unique();
        let ix = build("tag", Some(&signer)).unwrap();
        assert_eq!(ix.accounts.len(), 1);
        assert_eq!(ix.accounts[0].pubkey, signer);
        assert!(ix.accounts[0].is_signer);
        assert!(!ix.accounts[0].is_writable);
    }

    #[test]
    fn rejects_an_empty_memo() {
        assert!(build("", None).is_err());
    }

    #[test]
    fn rejects_a_memo_over_the_byte_cap() {
        let huge = "x".repeat(MAX_MEMO_BYTES + 1);
        assert!(build(&huge, None).is_err());
    }

    #[test]
    fn rejects_a_null_byte() {
        assert!(build("a\0b", None).is_err());
    }

    #[test]
    fn rejects_a_control_character() {
        assert!(build("a\x1bb", None).is_err());
    }

    #[test]
    fn allows_a_newline() {
        assert!(build("line one\nline two", None).is_ok());
    }
}
