//! Optional handoff of already-signed bytes to `cxx_hotpath::HotSend`
//! (FP-15) — **not yet built**. See this crate's `Cargo.toml` and
//! top-level `lib.rs` doc comment for why `lander` does not depend on
//! that crate directly yet, the same documented-deviation convention
//! `simulate` (FP-12, re: `ix`) and `ix` (FP-13, re: `signer`) already
//! used for a workspace-dependency named in a spec before it existed on
//! disk.
//!
//! The shape here is deliberately small and feature-gated so wiring in
//! the real `cxx_hotpath::HotSend` trait once FP-15 lands is a one-line
//! change inside [`HotpathHandoff::maybe_send`] (swap the `hotpath`
//! feature's body for a real `cxx_hotpath::HotSend::send` call), not a
//! redesign of this module's public shape.
//!
//! **Without the `hotpath` cargo feature (the default), no C++ is ever
//! called, by construction** — [`HotpathHandoff::maybe_send`]'s
//! `#[cfg(not(feature = "hotpath"))]` body never touches anything beyond
//! a `tracing::debug!` line; there is no code path, feature-gated or
//! not, in this module that can reach a key, since it only ever accepts
//! a plain base64 string of already-signed bytes.

use crate::error::LanderResult;

/// What this crate's pipeline would hand to a hot path, if one existed:
/// already-signed, already-base64-encoded transaction bytes, nothing
/// else. Never a key, a `SignRequest`, or anything `signer` itself
/// handles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedBytes(pub String);

/// Outcome of one hot-path send attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HotpathOutcome {
    /// The `hotpath` feature is off (the default): this crate never
    /// even attempted a hot-path send, and the caller should fall back
    /// to its normal RPC-race/Jito path.
    NotAvailable,
    /// The `hotpath` feature is on and a real `cxx_hotpath::HotSend`
    /// call accepted the bytes. Unreachable until FP-15 lands and this
    /// module's feature-gated body is wired to a real call — kept as a
    /// real variant now so `pipeline.rs`'s match arms do not need to
    /// change shape when that happens.
    Sent,
}

/// The one entry point `pipeline.rs` calls. Stateless — this module
/// holds no connection, buffer, or handle of its own.
#[derive(Debug, Default, Clone, Copy)]
pub struct HotpathHandoff;

impl HotpathHandoff {
    /// Offers already-signed bytes to a hot path, if one is compiled in.
    /// Never blocks on, retries, or falls back for the caller — the
    /// caller (`pipeline::run`) decides what to do with
    /// [`HotpathOutcome::NotAvailable`].
    pub async fn maybe_send(&self, bytes: &SignedBytes) -> LanderResult<HotpathOutcome> {
        if bytes.0.is_empty() {
            // Mirrors `cxx_hotpath`'s own planned
            // `tests/bridge_refuses_empty.rs` invariant one layer up:
            // this crate never even offers an empty buffer to a hot
            // path, feature on or off.
            return Ok(HotpathOutcome::NotAvailable);
        }
        self.dispatch(bytes).await
    }

    #[cfg(not(feature = "hotpath"))]
    async fn dispatch(&self, _bytes: &SignedBytes) -> LanderResult<HotpathOutcome> {
        tracing::debug!("lander: hotpath feature is off, no C++ hot path is compiled in");
        Ok(HotpathOutcome::NotAvailable)
    }

    /// Real wiring point for FP-15. Until `cxx_hotpath` exists on disk,
    /// this arm still returns [`HotpathOutcome::NotAvailable`] rather
    /// than a fabricated `Sent` — turning the feature on today changes
    /// nothing observable, it only marks where the real call goes once
    /// the dependency exists.
    #[cfg(feature = "hotpath")]
    async fn dispatch(&self, _bytes: &SignedBytes) -> LanderResult<HotpathOutcome> {
        tracing::debug!(
            "lander: hotpath feature is on, but cxx_hotpath (FP-15) is not built yet — no C++ call made"
        );
        Ok(HotpathOutcome::NotAvailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn empty_bytes_are_refused_before_any_dispatch() {
        let handoff = HotpathHandoff;
        let outcome = handoff
            .maybe_send(&SignedBytes(String::new()))
            .await
            .unwrap();
        assert_eq!(outcome, HotpathOutcome::NotAvailable);
    }

    #[tokio::test]
    async fn without_the_feature_non_empty_bytes_still_report_not_available() {
        let handoff = HotpathHandoff;
        let outcome = handoff
            .maybe_send(&SignedBytes("ZmFrZS1zaWduZWQtdHg=".to_string()))
            .await
            .unwrap();
        assert_eq!(outcome, HotpathOutcome::NotAvailable);
    }
}
