//! Liveness report: which public keys this process holds unlocked, and
//! whether the kill switch is tripped. **Never material** — there is
//! no field here, and never should be, that could carry a secret byte;
//! `pubkeys` is base58 of already-public keys.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthReport {
    /// Base58 public keys of every key in this process's unlocked
    /// session.
    pub pubkeys: Vec<String>,
    /// Always `true` while a [`crate::SignerServer`] exists to answer
    /// this at all — a locked/not-yet-unlocked process has no
    /// `SignerServer` to ask. Kept as an explicit field (rather than
    /// implied by "you got a response") so a future transport that can
    /// distinguish "process alive but still unlocking" from "fully
    /// ready" has somewhere to put that without a protocol change.
    pub unlocked: bool,
    pub tripped: bool,
}

impl HealthReport {
    pub fn new(pubkeys: Vec<String>, tripped: bool) -> Self {
        Self {
            pubkeys,
            unlocked: true,
            tripped,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_carries_anything_but_the_known_safe_fields() {
        let report = HealthReport::new(
            vec!["Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS".to_string()],
            false,
        );
        let value = serde_json::to_value(&report).unwrap();
        let mut keys: Vec<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, vec!["pubkeys", "tripped", "unlocked"]);
    }

    #[test]
    fn unlocked_is_always_true_once_constructed() {
        let report = HealthReport::new(vec![], true);
        assert!(report.unlocked);
        assert!(report.tripped);
    }
}
