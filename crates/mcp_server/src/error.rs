//! [`McpError`]: every underlying crate error this server's tools can
//! hit, mapped into a [`types::ToolResult`] envelope by
//! [`crate::envelope::wrap`] — never propagated to the stdio
//! transport as a raw Rust error.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum McpError {
    #[error("storage error: {0}")]
    Storage(#[from] storage::StorageError),
    #[error("portfolio error: {0}")]
    Portfolio(#[from] portfolio::PortfolioError),
    #[error("monetization error: {0}")]
    Monetization(#[from] monetization::MonetizationError),
    #[error("launch error: {0}")]
    Launch(#[from] launch::LaunchError),
    #[error("social error: {0}")]
    Social(#[from] social::SocialError),
    #[error("report error: {0}")]
    Report(#[from] report::ReportError),
    #[error("alpha error: {0}")]
    Alpha(#[from] alpha::AlphaError),
    #[error("promote error: {0}")]
    Promote(#[from] promote::PromoteError),
    #[error("sizing error: {0}")]
    Sizing(#[from] sizing::SizingError),
    #[error("types error: {0}")]
    Types(#[from] types::TypesError),
    #[error("kill error: {0}")]
    Kill(#[from] kill::KillError),

    #[error("unknown tool: {0}")]
    UnknownTool(String),
    #[error("invalid params for {tool}: {reason}")]
    InvalidParams { tool: &'static str, reason: String },
    #[error("refused: {0}")]
    Refused(String),
}

pub type McpResult<T> = Result<T, McpError>;
