//! A good buy fixture simulates ok: the RPC simulation succeeds, the
//! realized amount decoded out of the simulated logs matches what was
//! expected, and `would_send.allowed` ends up `true`.

use base64::Engine;
use solana_sdk::pubkey::Pubkey;

use simulate::{DefaultSimulator, FeePlan, FixtureBank, SimRequest, Simulator};
use types::{Lamports, Mint, Mode, Venue};

fn trade_event_discriminator() -> [u8; 8] {
    use sha2::{Digest, Sha256};
    let hash = Sha256::digest(b"event:TradeEvent");
    let mut out = [0u8; 8];
    out.copy_from_slice(&hash[..8]);
    out
}

/// Mirrors `decode::pump_events::PumpTradeEvent`'s real on-chain `emit!`
/// log shape: `Program data: ` + base64(disc(8) + borsh fields).
fn trade_event_log(mint: Pubkey, is_buy: bool, sol_amount: u64, token_amount: u64) -> String {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&trade_event_discriminator());
    bytes.extend_from_slice(&mint.to_bytes());
    bytes.extend_from_slice(&sol_amount.to_le_bytes());
    bytes.extend_from_slice(&token_amount.to_le_bytes());
    bytes.push(u8::from(is_buy));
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

#[tokio::test]
async fn a_good_buy_fixture_simulates_ok() {
    let mint_key = Pubkey::new_unique();
    let mint = Mint::legacy(mint_key);
    let tx = "buy-tx-good".to_string();

    let bank = FixtureBank::new().with_fixture(
        tx.clone(),
        rpc::SimResult {
            endpoint: "fixture".to_string(),
            success: true,
            logs: vec![trade_event_log(mint_key, true, 1_000_000, 950_000)],
            units_consumed: Some(42_000),
            error: None,
        },
    );

    let request = SimRequest {
        mode: Mode::Paper,
        venue: Venue::Pump,
        mint,
        signed_tx_base64: tx,
        expected_amount: 950_000,
        max_slippage_bps: 500,
        spend_lamports: Some(Lamports(1_000_000)),
        fees: FeePlan::none(),
        honeypot_probe: None,
    };

    let report = DefaultSimulator
        .simulate(&bank, &request)
        .await
        .expect("simulate succeeds against a registered fixture");

    assert!(report.rpc_success);
    assert!(
        report.would_send.allowed,
        "reason: {}",
        report.would_send.reason
    );
    assert!(report.fail.is_none());

    let slippage = report
        .slippage
        .expect("slippage is computed on a successful sim");
    assert_eq!(slippage.realized_amount, Some(950_000));
    assert!(slippage.within_tolerance);
    assert_eq!(report.units_consumed, Some(42_000));
}
