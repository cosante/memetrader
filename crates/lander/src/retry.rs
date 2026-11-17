//! Idempotent retry — only ever with the same signature/idempotency key.
//!
//! Solana itself dedupes by transaction signature (`rpc::send`'s own
//! doc comment already says so): resubmitting the exact same signed
//! bytes after a dropped response, a rate limit, or a transient network
//! error is always safe. Signing a *new* message for the same logical
//! attempt is not — that would produce a second, different signature
//! for what the caller still thinks is one action. [`RetryGuard`] is the
//! one place `pipeline::run` checks before a retry: it holds the
//! idempotency key and (once produced) the signature a retry must
//! match, and refuses — with a real, typed error, never a silent
//! re-sign — the moment either one would differ.

use types::IdempotencyKey;

use crate::error::{LandError, LanderResult};

/// Tracks one land attempt's idempotency key and (once signed) its
/// signature, so a retry of the *send* step never drifts into
/// re-signing a different message under the same key.
#[derive(Debug, Clone)]
pub struct RetryGuard {
    idempotency_key: IdempotencyKey,
    signed_tx_base64: Option<String>,
}

impl RetryGuard {
    pub fn new(idempotency_key: IdempotencyKey) -> Self {
        Self {
            idempotency_key,
            signed_tx_base64: None,
        }
    }

    pub fn idempotency_key(&self) -> &IdempotencyKey {
        &self.idempotency_key
    }

    /// Records the one signature produced for this attempt. Called at
    /// most once per [`RetryGuard`] in `pipeline::run` — a second call
    /// with a *different* value is a bug in the caller (it would mean
    /// this crate signed twice for one idempotency key), so it is
    /// refused rather than silently overwritten.
    pub fn record_signed(&mut self, signed_tx_base64: impl Into<String>) -> LanderResult<()> {
        let signed_tx_base64 = signed_tx_base64.into();
        match &self.signed_tx_base64 {
            None => {
                self.signed_tx_base64 = Some(signed_tx_base64);
                Ok(())
            }
            Some(existing) if existing == &signed_tx_base64 => Ok(()),
            Some(_) => Err(LandError::Encode(format!(
                "idempotency key {} already has a different recorded signed transaction — refusing to overwrite it",
                self.idempotency_key
            ))),
        }
    }

    /// The bytes a retry of the *send* step should resubmit — never a
    /// freshly signed message. `None` before `record_signed` has been
    /// called once (nothing to retry yet).
    pub fn signed_tx_base64(&self) -> Option<&str> {
        self.signed_tx_base64.as_deref()
    }

    /// Checks that a caller-supplied `retried_key` is the exact same key
    /// this guard was built for. A real guardrail against "retry" calls
    /// that are actually a different logical action: refuses instead of
    /// quietly treating a new key as a continuation of the old attempt.
    pub fn verify_retry_key(&self, retried_key: &IdempotencyKey) -> LanderResult<()> {
        if &self.idempotency_key == retried_key {
            Ok(())
        } else {
            Err(LandError::IdempotencyKeyMismatch {
                original: self.idempotency_key.to_string(),
                retried: retried_key.to_string(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(raw: &str) -> IdempotencyKey {
        IdempotencyKey::new(raw).unwrap()
    }

    #[test]
    fn a_fresh_guard_has_no_signed_bytes_to_retry() {
        let guard = RetryGuard::new(key("attempt-1"));
        assert!(guard.signed_tx_base64().is_none());
    }

    #[test]
    fn recording_the_same_signature_twice_is_a_no_op() {
        let mut guard = RetryGuard::new(key("attempt-1"));
        guard.record_signed("abc").unwrap();
        guard.record_signed("abc").unwrap();
        assert_eq!(guard.signed_tx_base64(), Some("abc"));
    }

    #[test]
    fn recording_a_different_signature_for_the_same_key_is_refused() {
        let mut guard = RetryGuard::new(key("attempt-1"));
        guard.record_signed("abc").unwrap();
        let result = guard.record_signed("xyz");
        assert!(result.is_err());
        // The original recording is preserved, not clobbered.
        assert_eq!(guard.signed_tx_base64(), Some("abc"));
    }

    #[test]
    fn verify_retry_key_accepts_the_same_key() {
        let guard = RetryGuard::new(key("attempt-1"));
        assert!(guard.verify_retry_key(&key("attempt-1")).is_ok());
    }

    #[test]
    fn verify_retry_key_refuses_a_different_key() {
        let guard = RetryGuard::new(key("attempt-1"));
        let result = guard.verify_retry_key(&key("attempt-2"));
        assert!(matches!(
            result,
            Err(LandError::IdempotencyKeyMismatch { .. })
        ));
    }
}
