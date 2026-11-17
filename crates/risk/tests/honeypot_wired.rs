//! A honeypot fixture (a sell-back simulation that "succeeds" at the RPC
//! level but shows no real decoded sell event) is a fail in the full
//! report — exercised through `DefaultRiskChecker::check`, proving
//! `simulate::probe_honeypot` really is wired into this crate's
//! `RiskFlag`/score output, not just `honeypot.rs`'s own unit tests.

use async_trait::async_trait;
use solana_sdk::pubkey::Pubkey;

use risk::{DefaultRiskChecker, HoneypotCheckInput, RiskCheckInput, RiskChecker, RiskFlag};
use simulate::HoneypotProbe;
use types::{Mint, TokenProgramKind, Venue};

struct AlwaysMissingFetcher;

#[async_trait]
impl rpc::AccountFetcher for AlwaysMissingFetcher {
    async fn get_account(&self, _pubkey: &Pubkey) -> rpc::RpcResult<Option<rpc::AccountData>> {
        // No mint/pool account configured in this test — this crate's own
        // "missing input means fewer flags, not an error" convention
        // means the check still completes and the honeypot result still
        // comes through.
        Ok(None)
    }

    async fn get_multiple_accounts(
        &self,
        _pubkeys: &[Pubkey],
    ) -> rpc::RpcResult<Vec<Option<rpc::AccountData>>> {
        Ok(Vec::new())
    }
}

struct FixedSim {
    result: rpc::SimResult,
}

#[async_trait]
impl rpc::Simulator for FixedSim {
    async fn simulate_transaction(
        &self,
        _signed_tx_base64: &str,
    ) -> rpc::RpcResult<rpc::SimResult> {
        Ok(self.result.clone())
    }
}

#[tokio::test]
async fn a_honeypot_fixture_fails_the_full_risk_report() {
    let sim = FixedSim {
        result: rpc::SimResult {
            endpoint: "primary".to_string(),
            success: true,
            // Simulation "succeeded" at the RPC level, but no decoded
            // sell event is present in the logs — exactly the honeypot
            // shape `simulate::honeypot`'s own doc comment describes.
            logs: vec!["Program log: nothing relevant".to_string()],
            units_consumed: Some(100),
            error: None,
        },
    };

    let mint = Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy);
    let mut input = RiskCheckInput::new(mint);
    input.honeypot = Some(HoneypotCheckInput {
        venue: Venue::Pump,
        probe: HoneypotProbe {
            sell_tx_base64: "ZmFrZQ==".to_string(),
        },
    });

    let checker = DefaultRiskChecker::new();
    let report = checker
        .check(&AlwaysMissingFetcher, &sim, &input)
        .await
        .expect("check succeeds");

    assert!(report.flags.contains(&RiskFlag::Honeypot));
    assert!(report.honeypot.is_some());
    assert_eq!(report.score.0, 100);
    assert_eq!(report.score.band(), risk::RiskBand::Dangerous);
}

#[tokio::test]
async fn a_sellable_fixture_raises_no_honeypot_flag() {
    let mint_key = Pubkey::new_unique();
    let sim = FixedSim {
        result: rpc::SimResult {
            endpoint: "primary".to_string(),
            success: true,
            logs: vec![sell_trade_event_log(mint_key)],
            units_consumed: Some(100),
            error: None,
        },
    };

    let mint = Mint::new(mint_key, TokenProgramKind::Legacy);
    let mut input = RiskCheckInput::new(mint);
    input.honeypot = Some(HoneypotCheckInput {
        venue: Venue::Pump,
        probe: HoneypotProbe {
            sell_tx_base64: "ZmFrZQ==".to_string(),
        },
    });

    let checker = DefaultRiskChecker::new();
    let report = checker
        .check(&AlwaysMissingFetcher, &sim, &input)
        .await
        .expect("check succeeds");

    assert!(!report.flags.contains(&RiskFlag::Honeypot));
    assert_eq!(report.score.0, 0);
}

/// Builds a real pump.fun `TradeEvent` log line (a sell, for `mint`) the
/// same way `decode::pump_events`'s own fixtures do — see that crate's
/// `tests/pump_fixtures.rs` for the independently-verified discriminator
/// this mirrors.
fn sell_trade_event_log(mint: Pubkey) -> String {
    use base64::Engine;
    use sha2::{Digest, Sha256};

    let mut disc = [0u8; 8];
    disc.copy_from_slice(&Sha256::digest(b"event:TradeEvent")[..8]);

    let mut bytes = Vec::new();
    bytes.extend_from_slice(&disc);
    bytes.extend_from_slice(&mint.to_bytes());
    bytes.extend_from_slice(&42_000u64.to_le_bytes()); // sol_amount
    bytes.extend_from_slice(&1_000_000u64.to_le_bytes()); // token_amount
    bytes.push(0u8); // is_buy = false (a sell)
    bytes.extend_from_slice(&Pubkey::new_unique().to_bytes()); // user
    bytes.extend_from_slice(&0i64.to_le_bytes()); // timestamp
    bytes.extend_from_slice(&0u64.to_le_bytes()); // virtual_sol_reserves
    bytes.extend_from_slice(&0u64.to_le_bytes()); // virtual_token_reserves
    bytes.extend_from_slice(&0u64.to_le_bytes()); // real_sol_reserves
    bytes.extend_from_slice(&0u64.to_le_bytes()); // real_token_reserves

    format!(
        "Program data: {}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}
