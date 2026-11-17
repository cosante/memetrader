//! Paid copy-trade subscription module: the flip side of this crate —
//! instead of us copying leader wallets, strangers pay to copy *us*.
//! **Disabled unless policy is on.** This module compiles and is fully
//! wired, but [`activate`] structurally refuses to produce an active
//! [`Subscription`] unless
//! `policy::MonetizationFlags::copy_trade_subscriptions_enabled` is
//! true — off by default (see `policy::flags`'s own doc comment: every
//! "public-facing / other people's money" line starts off and only the
//! owner, editing `POLICY.toml` directly, ever turns one on). No MCP
//! tool or agent-facing function anywhere in this crate can flip that
//! flag itself.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::error::{CopyError, CopyResult};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Subscription {
    pub subscriber_id: String,
    pub active: bool,
    pub started_at: DateTime<Utc>,
}

/// The only constructor. Returns [`CopyError::SubscriptionsDisabled`]
/// whenever `flags.copy_trade_subscriptions_enabled` is `false` — there
/// is no other path in this module to an [`Subscription`] with
/// `active: true`.
pub fn activate(
    subscriber_id: impl Into<String>,
    flags: &policy::MonetizationFlags,
) -> CopyResult<Subscription> {
    if !flags.copy_trade_subscriptions_enabled {
        return Err(CopyError::SubscriptionsDisabled);
    }
    Ok(Subscription {
        subscriber_id: subscriber_id.into(),
        active: true,
        started_at: Utc::now(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_by_default_policy_refuses_to_activate() {
        let flags = policy::MonetizationFlags::default();
        let err = activate("stranger@example.com", &flags).unwrap_err();
        assert!(matches!(err, CopyError::SubscriptionsDisabled));
    }

    #[test]
    fn an_owner_enabled_policy_allows_activation() {
        let flags = policy::MonetizationFlags {
            copy_trade_subscriptions_enabled: true,
            ..policy::MonetizationFlags::default()
        };
        let subscription = activate("paying-customer", &flags).expect("should activate");
        assert!(subscription.active);
        assert_eq!(subscription.subscriber_id, "paying-customer");
    }
}
