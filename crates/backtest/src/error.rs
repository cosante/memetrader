//! [`BacktestError`]: every way loading a tick fixture, running a
//! replay, or computing a report can fail.

use thiserror::Error;

pub type BacktestResult<T> = Result<T, BacktestError>;

#[derive(Debug, Error)]
pub enum BacktestError {
    #[error("backtest: invalid {field}: {reason}")]
    Invalid {
        field: &'static str,
        reason: &'static str,
    },

    #[error("backtest: could not read tick fixture {path}: {detail}")]
    FixtureIo { path: String, detail: String },

    #[error("backtest: malformed tick fixture line {line}: {detail}")]
    FixtureParse { line: usize, detail: String },

    #[error("backtest: strategy error: {0}")]
    Strategy(#[from] strategy::StrategyError),

    #[error("backtest: storage error: {0}")]
    Storage(#[from] storage::StorageError),
}

impl BacktestError {
    pub fn invalid(field: &'static str, reason: &'static str) -> Self {
        Self::Invalid { field, reason }
    }
}
