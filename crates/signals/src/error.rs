//! [`SignalError`]: every way pulling, fencing, linting, or scoring a
//! social item in this crate can fail.

use thiserror::Error;

pub type SignalResult<T> = Result<T, SignalError>;

#[derive(Debug, Error)]
pub enum SignalError {
    #[error("signals: invalid {field}: {reason}")]
    Invalid {
        field: &'static str,
        reason: &'static str,
    },

    #[error("signals: chat '{chat}' is not in the owner's Telegram allowlist")]
    ChatNotAllowlisted { chat: String },

    #[error("signals: http error pulling from '{source_name}': {detail}")]
    Http { source_name: String, detail: String },

    #[error("signals: storage error: {0}")]
    Storage(#[from] storage::StorageError),

    #[error("signals: serialization error: {0}")]
    Serde(#[from] serde_json::Error),
}

impl SignalError {
    pub fn invalid(field: &'static str, reason: &'static str) -> Self {
        Self::Invalid { field, reason }
    }
}
