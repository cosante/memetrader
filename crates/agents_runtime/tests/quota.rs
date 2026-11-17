//! Quota binds.

use agents_runtime::{ActionKind, AgentError, QuotaTracker};

#[test]
fn quota_binds_exactly_at_the_configured_limit() {
    let tracker = QuotaTracker::new();
    let quota = policy::AgentQuota {
        max_trades_per_day: 3,
        max_posts_per_day: 0,
        max_launches_per_day: 0,
    };

    for _ in 0..3 {
        tracker
            .check_and_record(&types::AgentId::ClaudeCode, ActionKind::Trade, &quota)
            .unwrap();
    }

    let result = tracker.check_and_record(&types::AgentId::ClaudeCode, ActionKind::Trade, &quota);
    assert!(matches!(result, Err(AgentError::QuotaExceeded { .. })));
    assert_eq!(tracker.used_by(&types::AgentId::ClaudeCode).trades_today, 3);
}

#[test]
fn a_zero_quota_binds_immediately() {
    let tracker = QuotaTracker::new();
    let quota = policy::AgentQuota::default();
    let result = tracker.check_and_record(&types::AgentId::GrokBot, ActionKind::Post, &quota);
    assert!(matches!(result, Err(AgentError::QuotaExceeded { .. })));
}
