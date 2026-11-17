//! [`IxError`], including the specific "official API drifted since this
//! was written" case every venue module in this crate can hit.

use thiserror::Error;

pub type IxResult<T> = Result<T, IxError>;

#[derive(Debug, Error)]
pub enum IxError {
    #[error("{what}: {reason}")]
    InvalidInput { what: &'static str, reason: String },

    #[error("venue {venue} does not support {operation} in this crate yet: {reason}")]
    VenueUnsupported {
        venue: &'static str,
        operation: &'static str,
        reason: &'static str,
    },

    /// The real, currently-published source this module's layout/account
    /// list/discriminator was fetched from has changed shape since
    /// 2026-11-17 — see the module's own doc comment for its source.
    #[error("{venue} {what}: official API/IDL appears to have drifted since this was last verified (2026-11-17) — {detail}")]
    ApiDrift {
        venue: &'static str,
        what: &'static str,
        detail: String,
    },

    #[error("http error calling {venue}: {detail}")]
    Http { venue: &'static str, detail: String },

    #[error("could not parse {venue} response: {detail}")]
    ResponseParse { venue: &'static str, detail: String },

    #[error("encode error: {0}")]
    Encode(String),
}

impl IxError {
    pub fn invalid(what: &'static str, reason: impl Into<String>) -> Self {
        IxError::InvalidInput {
            what,
            reason: reason.into(),
        }
    }
}
