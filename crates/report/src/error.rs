//! [`ReportError`]: every way building or writing a daily report can
//! honestly fail.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum ReportError {
    #[error("storage error: {0}")]
    Storage(#[from] storage::StorageError),

    #[error("portfolio error: {0}")]
    Portfolio(#[from] portfolio::PortfolioError),

    #[error("monetization error: {0}")]
    Monetization(#[from] monetization::MonetizationError),

    #[error("io error writing report to {path}: {source}")]
    Io {
        path: String,
        #[source]
        source: std::io::Error,
    },

    #[error("could not serialize report: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("a stored row this crate is supposed to read back could not be decoded: {0}")]
    BadRow(String),
}

pub type ReportResult<T> = Result<T, ReportError>;
