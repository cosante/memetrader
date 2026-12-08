use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum ExecutorError {
    /// [`crate::live_sentinel::LiveSentinelPath`] did not exist at
    /// call time — [`crate::live_backend::LiveBackend::execute`]
    /// returns this *before* building an order, calling its
    /// [`crate::TxBuilder`], or touching `lander`/`signer`/RPC in any
    /// way. Turning live sending on is the owner's own step; nothing
    /// in this crate creates this file.
    #[error("live sending is disabled: sentinel file {0} does not exist")]
    LiveDisabled(PathBuf),

    #[error("failed to build the venue transaction for this order: {0}")]
    TxBuild(String),

    #[error("paper engine error: {0}")]
    Paper(#[from] papertrade::PaperError),

    #[error("lander error: {0}")]
    Lander(#[from] lander::LandError),

    #[error("the paper account's own lock was poisoned by a prior panic")]
    PaperLockPoisoned,
}

pub type ExecutorResult<T> = Result<T, ExecutorError>;
