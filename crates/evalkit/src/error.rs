//! Error type for the backtester and leaderboard.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum EvalError {
    #[error("paper engine error: {0}")]
    Paper(#[from] papertrade::PaperError),
    #[error("types error: {0}")]
    Types(#[from] types::TypesError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("fixture parse error at line {line}: {reason}")]
    FixtureParse { line: usize, reason: String },
    #[error("no strategies to rank")]
    EmptyLeaderboard,
}

pub type EvalResult<T> = Result<T, EvalError>;
