#[derive(Debug, thiserror::Error)]
pub enum ExitPolicyError {
    #[error("source error: {0}")]
    Source(String),
    #[error("parse error: {0}")]
    Parse(String),
    #[error("io error: {0}")]
    Io(String),
}

pub type ExitPolicyResult<T> = Result<T, ExitPolicyError>;
