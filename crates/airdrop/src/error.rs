//! `FarmError`: every way a campaign or a proposed action plan can be
//! refused.

use std::path::PathBuf;

use crate::allowlist::CampaignId;

#[derive(Debug, thiserror::Error)]
pub enum FarmError {
    #[error("campaign {0} is not on the owner's allowlist")]
    UnknownCampaign(CampaignId),

    /// `sybil.rs`'s hard-fail: a campaign (or a proposed plan) asks
    /// for multiple wallets. Never a soft warning — this refuses the
    /// whole campaign/plan outright.
    #[error("refused: {0} requires a multi-wallet ring, which this crate never runs")]
    RefusedSybil(String),

    /// A proposed plan contains a buy and a sell of the same mint, on
    /// the same wallet and venue — a self-trade farm pattern, not an
    /// organic action.
    #[error("refused: plan contains a self-trade (wash) pattern for {0}")]
    RefusedWash(String),

    #[error("campaign name must not be empty")]
    EmptyName,

    #[error("a plan must contain at least one action")]
    EmptyPlan,

    #[error("failed to read {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },

    #[error("failed to parse campaign config: {0}")]
    Parse(String),

    #[error("storage error: {0}")]
    Storage(#[from] storage::StorageError),
}

impl FarmError {
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

pub type FarmResult<T> = Result<T, FarmError>;
