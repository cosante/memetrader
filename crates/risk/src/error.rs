//! `RiskError`: every way this crate's own checks can fail to produce a
//! [`crate::RiskReport`] at all. Not the same thing as a [`crate::RiskFlag`]
//! — a flag is a *successful* check that happens to say "this looks
//! risky"; a `RiskError` is this crate failing to even finish checking.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum RiskError {
    #[error("rpc error while checking risk: {0}")]
    Rpc(#[from] rpc::RpcError),

    #[error("could not decode an account while checking risk: {0}")]
    Decode(#[from] decode::DecodeError),

    #[error("honeypot probe simulation failed: {0}")]
    Sim(#[from] simulate::SimError),

    #[error("storage error while persisting a risk report: {0}")]
    Storage(#[from] storage::StorageError),

    #[error("could not decode a raw SPL token account: {reason}")]
    TokenAccountDecode { reason: String },

    #[error("account data for {what} was not valid base64")]
    InvalidBase64 { what: &'static str },

    #[error("required account missing or not found on-chain: {what}")]
    MissingAccount { what: &'static str },
}

pub type RiskResult<T> = Result<T, RiskError>;
