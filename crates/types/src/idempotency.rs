//! Idempotency keys so a retried intent (same agent, same decision) never
//! double-sends.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::TypesError;

/// A stable, caller-chosen string that uniquely identifies one logical
/// action attempt. Executors must treat two [`HasIdempotencyKey::idempotency_key`]
/// calls returning the same key as "the same action", even across retries.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct IdempotencyKey(String);

impl IdempotencyKey {
    pub fn new(raw: impl Into<String>) -> Result<Self, TypesError> {
        let raw = raw.into();
        if raw.trim().is_empty() {
            return Err(TypesError::invalid("idempotency_key", "must not be empty"));
        }
        if raw.len() > 256 {
            return Err(TypesError::invalid(
                "idempotency_key",
                "must be <= 256 chars",
            ));
        }
        Ok(Self(raw))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for IdempotencyKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Implemented by every intent/action type that can be safely retried.
pub trait HasIdempotencyKey {
    fn idempotency_key(&self) -> IdempotencyKey;
}
