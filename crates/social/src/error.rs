//! [`SocialError`]: every way a post draft can honestly be refused.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum SocialError {
    /// The independence linter found at least one real hit — see
    /// `crate::linter::LintReport`.
    #[error("draft failed the independence/no-pump linter: {0:?}")]
    LintFailed(Vec<crate::linter::LintHit>),

    #[error("draft is empty")]
    EmptyBody,

    #[error("storage error: {0}")]
    Storage(#[from] storage::StorageError),

    #[error("draft not found: {0}")]
    DraftNotFound(String),
}

pub type SocialResult<T> = Result<T, SocialError>;
