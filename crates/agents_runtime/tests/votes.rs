//! One agent cannot clear a threshold action.

use agents_runtime::{Vote, VoteTable, Voter};
use chrono::Utc;

fn fixture_hash(seed: &str) -> types::IntentHash {
    types::hash_intent(&seed.to_string()).unwrap()
}

#[test]
fn one_agent_alone_never_reaches_a_two_agent_threshold() {
    let dir = tempfile::tempdir().unwrap();
    let db = storage::open(dir.path().join("db.redb")).unwrap();
    let table = VoteTable::new(&db);
    let hash = fixture_hash("one-agent-only");
    let now = Utc::now();

    table
        .cast(&Vote {
            agent: types::AgentId::GrokBot,
            approve: true,
            intent_hash: hash.clone(),
            reason: "I approve".to_string(),
            cast_at: now,
            expires_at: now + chrono::Duration::minutes(10),
        })
        .unwrap();

    // Casting again with the *same* agent (changing its mind, or just
    // retrying) still does not add a second distinct voter.
    table
        .cast(&Vote {
            agent: types::AgentId::GrokBot,
            approve: true,
            intent_hash: hash.clone(),
            reason: "still approve".to_string(),
            cast_at: now,
            expires_at: now + chrono::Duration::minutes(10),
        })
        .unwrap();

    assert_eq!(table.agreement_count(&hash, now).unwrap(), 1);
    assert!(!table.has_agreement(&hash, 2, now).unwrap());
}
