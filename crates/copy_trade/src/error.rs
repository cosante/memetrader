//! [`CopyError`]: every way mapping a leader trade into an intent, or
//! activating a copy-trade subscription, can fail.

use thiserror::Error;

pub type CopyResult<T> = Result<T, CopyError>;

#[derive(Debug, Error)]
pub enum CopyError {
    #[error("copy_trade: sizing error: {0}")]
    Sizing(#[from] sizing::SizingError),

    /// Raised by [`crate::subscription::activate`] whenever
    /// `policy::MonetizationFlags::copy_trade_subscriptions_enabled` is
    /// off (the default). There is no agent-facing or MCP path anywhere
    /// in this crate that can flip that flag — only the owner, editing
    /// `POLICY.toml` by hand, can.
    #[error(
        "copy_trade: copy-trade subscriptions are disabled by policy \
         (policy::MonetizationFlags::copy_trade_subscriptions_enabled is off)"
    )]
    SubscriptionsDisabled,
}
