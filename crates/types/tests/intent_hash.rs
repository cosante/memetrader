use types::{
    hash_intent, AgentId, Explanation, IntentId, Lamports, Mint, Mode, Side, TokenProgramKind,
    TradeIntent, Venue,
};

fn sample_intent() -> TradeIntent {
    TradeIntent {
        id: IntentId::from_uuid(uuid::Uuid::nil()),
        agent: AgentId::ClaudeCode,
        mode: Mode::Paper,
        venue: Venue::Pump,
        mint: Mint::new(
            solana_pubkey::Pubkey::new_from_array([7u8; 32]),
            TokenProgramKind::Legacy,
        ),
        side: Side::Buy,
        amount_lamports: Lamports(10_000_000),
        max_slippage_bps: 100,
        reason: Explanation::new("test fixture"),
    }
}

#[test]
fn identical_intents_hash_identically() {
    let a = hash_intent(&sample_intent()).unwrap();
    let b = hash_intent(&sample_intent()).unwrap();
    assert_eq!(
        a, b,
        "two agents building the same intent must agree on its hash"
    );
}

#[test]
fn hash_is_stable_across_a_serde_round_trip() {
    let intent = sample_intent();
    let json = serde_json::to_string(&intent).unwrap();
    let round_tripped: TradeIntent = serde_json::from_str(&json).unwrap();

    let before = hash_intent(&intent).unwrap();
    let after = hash_intent(&round_tripped).unwrap();
    assert_eq!(before, after);
}

#[test]
fn different_intents_hash_differently() {
    let mut other = sample_intent();
    other.amount_lamports = Lamports(20_000_000);

    let a = hash_intent(&sample_intent()).unwrap();
    let b = hash_intent(&other).unwrap();
    assert_ne!(a, b);
}
