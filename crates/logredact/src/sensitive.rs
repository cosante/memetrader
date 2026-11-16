//! `Sensitive<T>`: a wrapper for secret-shaped values (private key bytes,
//! seed phrases, passphrases) that can never accidentally reach a log line
//! through `{:?}` or `{}` formatting, independent of whether the message
//! also happens to pass through [`crate::PatternSet`]. The wrapped value
//! is zeroized on drop.
//!
//! This is the crate's second, independent line of defense: `PatternSet`
//! scrubs *text that looks like* a secret; `Sensitive<T>` makes a value
//! that *is* a secret structurally unable to print itself.

use std::fmt;
use zeroize::Zeroize;

/// Wraps a value so normal formatting never exposes it. Callers that
/// genuinely need the raw bytes (the signer, the keystore) must call
/// [`Sensitive::expose_secret`] explicitly — there is no `Deref`, `Debug`,
/// or `Display` path that leaks the value by accident.
pub struct Sensitive<T: Zeroize>(T);

impl<T: Zeroize> Sensitive<T> {
    /// Wrap `value` so it can no longer be printed by accident.
    pub fn new(value: T) -> Self {
        Self(value)
    }

    /// Deliberate, explicit access to the raw value.
    pub fn expose_secret(&self) -> &T {
        &self.0
    }
}

impl<T: Zeroize> fmt::Debug for Sensitive<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Sensitive(<redacted>)")
    }
}

impl<T: Zeroize> fmt::Display for Sensitive<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

impl<T: Zeroize> Drop for Sensitive<T> {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_shows_raw_value() {
        let secret = Sensitive::new(String::from("super-secret-value"));
        let shown = format!("{secret:?}");
        assert!(!shown.contains("super-secret-value"));
        assert_eq!(shown, "Sensitive(<redacted>)");
    }

    #[test]
    fn display_never_shows_raw_value() {
        let secret = Sensitive::new(String::from("super-secret-value"));
        assert_eq!(format!("{secret}"), "<redacted>");
    }

    #[test]
    fn expose_secret_returns_the_real_value() {
        let secret = Sensitive::new(String::from("super-secret-value"));
        assert_eq!(secret.expose_secret(), "super-secret-value");
    }
}
