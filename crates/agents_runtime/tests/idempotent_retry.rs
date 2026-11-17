//! The same key does not double-execute.

use agents_runtime::{ActionKind, AgentRuntime, CallRequest, DefaultAgentRuntime, GuardDecision};

#[test]
fn a_retried_call_with_the_same_key_never_runs_a_second_side_effect() {
    let dir = tempfile::tempdir().unwrap();
    let db = storage::open(dir.path().join("db.redb")).unwrap();
    let runtime = DefaultAgentRuntime::standard(&db);

    let req = CallRequest {
        agent: types::AgentId::ClaudeCode,
        kind: ActionKind::Trade,
        idempotency_key: types::IdempotencyKey::new("intent-retry-1").unwrap(),
        dry_run: None,
        mode: types::Mode::Paper,
        quota_limit: policy::AgentQuota {
            max_trades_per_day: 5,
            max_posts_per_day: 0,
            max_launches_per_day: 0,
        },
        vote_requirement: None,
    };

    // Simulate the caller actually running its side-effecting action
    // only on `Proceed`, counting how many times it really ran.
    let mut side_effect_runs = 0;
    for _ in 0..3 {
        match runtime.guard(&req).unwrap() {
            GuardDecision::Proceed { .. } => side_effect_runs += 1,
            GuardDecision::Replay { .. } => {}
        }
    }

    assert_eq!(side_effect_runs, 1);
}
