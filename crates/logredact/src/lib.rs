//! `logredact`: a tracing layer that redacts keys, seeds, passphrases, and
//! zk material from every log line before it reaches any sink.
//!
//! Two independent defenses, meant to be used together:
//!
//! - [`PatternSet`] (via [`Redactor`]) scrubs *text that looks like* a
//!   secret out of rendered log lines — PEM headers, `private_key=...`,
//!   `sk-...` tokens, `APEX-...` tokens, base58 blobs sitting next to a
//!   `secret`/`keypair`/`private` keyword, and bip39-style seed phrases.
//!   Plain public keys and signatures are left visible.
//! - [`Sensitive<T>`] wraps a value that genuinely *is* secret material
//!   so it structurally cannot be printed by `{:?}` or `{}`, independent
//!   of whether the surrounding log text happens to match a pattern.
//!
//! See `plans/ss-2026-11-15/claude-tasks/fp-02-logredact.md` and
//! `plans/ss-2026-11-15/file-tree/02-logredact.md` for the full spec this
//! crate implements.
//!
//! This crate never reads or stores a real key — it only touches text
//! that has already been formatted for a log line. It does not, and must
//! never, provide any helper that raises a cap, clears a kill switch, or
//! exports a keystore.

#![forbid(unsafe_code)]

mod config;
mod error;
mod layer;
mod patterns;
mod sensitive;
pub mod testutil;

pub use config::RedactConfig;
pub use error::{RedactError, RedactResult};
pub use layer::RedactLayer;
pub use patterns::PatternSet;
pub use sensitive::Sensitive;

/// Anything that can redact sensitive substrings out of a piece of text.
/// Implemented by [`PatternSet`] (the built-in patterns) and
/// [`RedactConfig`] (the owner's extra deny list); [`RedactLayer`] applies
/// both, in that order, to every line it writes.
pub trait Redactor {
    /// Return a copy of `input` with every sensitive substring this
    /// redactor recognizes replaced by a `[REDACTED:...]` placeholder.
    fn redact(&self, input: &str) -> String;
}

/// Install the redacting tracing subscriber as the process-wide default.
///
/// Call once near the start of `main()` in any memetrader binary, before
/// any other code logs. From then on, logs pass through
/// [`PatternSet::builtin`] and `config`'s deny-substrings before they
/// ever reach stdout — no key, seed, passphrase, or zk secret this crate
/// recognizes can leave the process in a log line.
pub fn install(config: RedactConfig) -> RedactResult<()> {
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;

    let layer = RedactLayer::new(config).stdout_layer();
    tracing_subscriber::registry()
        .with(layer)
        .try_init()
        .map_err(|e| RedactError::InstallFailed(e.to_string()))
}
