//! FP-28 acceptance: MCP cannot enable subscriptions. There is no
//! agent-facing or MCP-facing function in this crate that can flip
//! `policy::MonetizationFlags::copy_trade_subscriptions_enabled` — the
//! only lever is the owner editing `POLICY.toml` by hand, outside this
//! crate entirely. The default (what any agent/MCP call actually sees)
//! must refuse to activate a subscription.

use copy_trade::{subscription, CopyError};

#[test]
fn the_default_policy_an_agent_would_see_refuses_to_enable_a_subscription() {
    let flags = policy::MonetizationFlags::default();
    assert!(
        !flags.copy_trade_subscriptions_enabled,
        "copy-trade subscriptions must default off"
    );

    let err = subscription::activate("some-agent-proposed-subscriber", &flags).unwrap_err();
    assert!(matches!(err, CopyError::SubscriptionsDisabled));
}

#[test]
fn loading_a_policy_file_that_never_mentions_the_flag_still_defaults_off() {
    // Mirrors how a real `POLICY.toml` the owner never touched would
    // deserialize: the field is `#[serde(default)]`, so an owner who
    // never opts in gets `false`, never an implicit opt-in.
    let flags: policy::MonetizationFlags = toml::from_str("").expect("an empty toml table parses");
    assert!(!flags.copy_trade_subscriptions_enabled);
    assert!(subscription::activate("x", &flags).is_err());
}
