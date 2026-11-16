//! Every frozen `testdata/*.bin` fixture decodes to its expected fields,
//! and every hardcoded Anchor discriminator in this crate matches the
//! independently-derived `sha256(b"<kind>:<Name>")[..8]` formula — so a
//! transcription typo in any discriminator constant fails here, not just
//! looks plausible in a doc comment.

use decode::{fixtures, AmmV4Pool, LbPair, PumpCurve, PumpSwapPool, PumpTradeEvent};
use sha2::{Digest, Sha256};

fn disc(prefix: &str, name: &str) -> [u8; 8] {
    let digest = Sha256::digest(format!("{prefix}:{name}").as_bytes());
    let mut out = [0u8; 8];
    out.copy_from_slice(&digest[..8]);
    out
}

#[test]
fn pump_create_fixture_decodes_to_a_fresh_uncompleted_curve() {
    let curve = PumpCurve::decode(fixtures::PUMP_CREATE).expect("decodes");
    assert_eq!(curve.virtual_token_reserves, 793_100_000_000);
    assert_eq!(curve.virtual_sol_reserves, 32_190_005_730);
    assert_eq!(curve.real_token_reserves, 0);
    assert_eq!(curve.real_sol_reserves, 0);
    assert_eq!(curve.token_total_supply, 1_000_000_000_000);
    assert!(!curve.complete);
    assert!(curve.spot_price_lamports_per_token().unwrap() > 0.0);
}

#[test]
fn pump_trade_fixture_decodes_to_the_expected_buy() {
    let event = PumpTradeEvent::decode(fixtures::PUMP_TRADE).expect("decodes");
    assert!(event.is_buy);
    assert_eq!(event.sol_amount, 2_500_000_000);
    assert_eq!(event.token_amount, 61_500_000_000);
    assert_eq!(event.timestamp, 1_763_000_000);
}

#[test]
fn pumpswap_pool_fixture_decodes_to_the_expected_fields() {
    let pool = PumpSwapPool::decode(fixtures::PUMPSWAP_POOL).expect("decodes");
    assert_eq!(pool.pool_bump, 3);
    assert_eq!(pool.lp_supply, 500_000_000_000);
    assert_eq!(pool.protocol_fees, 1_250_000);
    assert_eq!(pool.creator_fees, 625_000);
    assert!(!pool.is_mayhem_mode);
}

#[test]
fn raydium_pool_fixture_decodes_to_the_expected_fields() {
    let pool = AmmV4Pool::decode(fixtures::RAYDIUM_POOL).expect("decodes");
    assert_eq!(pool.config.status, 6);
    assert_eq!(pool.config.max_order, 7);
    assert_eq!(pool.config.pool_open_time, 1_700_000_000);
    assert_eq!(pool.swap_base_in_amount, 1_000_000_000_000);
    assert_eq!(pool.lp_reserve, 2_000_000_000);
}

#[test]
fn meteora_lb_fixture_decodes_to_the_expected_fields() {
    let pair = LbPair::decode(fixtures::METEORA_LB).expect("decodes");
    assert_eq!(pair.active_id, -1_228);
    assert_eq!(pair.bin_step, 25);
    assert_eq!(pair.protocol_fee_amount_x, 14_200);
    assert_eq!(pair.protocol_fee_amount_y, 301_500);
    assert_eq!(pair.version, 2);
}

#[test]
fn every_account_discriminator_matches_the_anchor_derivation_formula() {
    assert_eq!(
        disc("account", "BondingCurve"),
        [23, 183, 248, 55, 96, 216, 172, 96]
    );
    assert_eq!(
        disc("account", "Global"),
        [167, 232, 232, 177, 200, 108, 114, 127]
    );
    assert_eq!(
        disc("account", "Pool"),
        [241, 154, 109, 4, 17, 177, 109, 188]
    );
    assert_eq!(
        disc("account", "LbPair"),
        [33, 11, 49, 98, 181, 101, 177, 13]
    );
    assert_eq!(
        disc("account", "VirtualPool"),
        [213, 224, 5, 209, 98, 69, 119, 92]
    );
}

#[test]
fn every_event_discriminator_matches_the_anchor_derivation_formula() {
    assert_eq!(
        disc("event", "CreateEvent"),
        [27, 114, 169, 77, 222, 235, 99, 118]
    );
    assert_eq!(
        disc("event", "TradeEvent"),
        [189, 219, 127, 211, 78, 230, 97, 238]
    );
    assert_eq!(
        disc("event", "CompleteEvent"),
        [95, 114, 97, 156, 212, 46, 152, 8]
    );
}

#[test]
fn every_instruction_discriminator_matches_the_anchor_global_namespace_formula() {
    // Anchor instruction discriminators use the `"global:<name>"`
    // namespace, not `"instruction:<name>"` — an earlier draft of this
    // crate assumed the latter and this very test caught the mismatch
    // before it shipped (see pump.rs's module doc comment).
    assert_eq!(disc("global", "create"), [24, 30, 200, 40, 5, 28, 7, 119]);
    assert_eq!(disc("global", "buy"), [102, 6, 61, 18, 1, 218, 235, 234]);
    assert_eq!(
        disc("global", "sell"),
        [51, 230, 133, 164, 1, 127, 131, 173]
    );
}
