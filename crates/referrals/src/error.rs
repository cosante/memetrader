//! `ReferralError`: every way loading, booking, or linking a referral
//! code can fail.

use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum ReferralError {
    #[error("unknown referral venue: {0}")]
    UnknownVenue(String),

    #[error("no referral code configured for venue {0}")]
    NoCodeForVenue(String),

    #[error(
        "rate source for venue {0} is ThirdPartyUnverified; only Official rates may be booked"
    )]
    ThirdPartyRateNotBookable(String),

    #[error("a Cosante-safe link may never carry a referral code")]
    CosanteRefBlocked,

    #[error("referral code must not be empty")]
    EmptyCode,

    #[error("failed to read {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to parse referral config: {0}")]
    Parse(String),

    #[error("storage error: {0}")]
    Storage(#[from] storage::StorageError),

    #[error("serialize error: {0}")]
    Serialize(#[from] serde_json::Error),
}

impl ReferralError {
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

pub type ReferralResult<T> = Result<T, ReferralError>;
