#[derive(Debug, thiserror::Error)]
pub enum ShadowError {
    #[error("source error: {0}")]
    Source(String),
    #[error("journal error: {0}")]
    Journal(String),
    #[error("paper engine error: {0}")]
    Paper(String),
    #[error("config error: {0}")]
    Config(String),
}

pub type ShadowResult<T> = Result<T, ShadowError>;
