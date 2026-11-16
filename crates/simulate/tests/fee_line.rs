//! Tips and fees appear in the report: priority fee, Jito tip, and a
//! bps-derived venue fee all show up as their own named lines in
//! `SimReport.fees`, with the right lamport amounts.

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
async fn priority_fee_tip_and_venue_fee_all_appear_as_named_lines() {
    let mint_key = Pubkey::new_unique();
    let mint = Mint::legacy(mint_key);
    let tx = "buy-tx-fees".to_string();

    let bank = FixtureBank::new().with_fixture(
        tx.clone(),
        rpc::SimResult {
            endpoint: "fixture".to_string(),
            success: true,
            logs: vec![trade_event_log(mint_key, true, 1_000_000, 950_000)],
            units_consumed: Some(1_000),
            error: None,
        },
    );

    let fees = FeePlan {
        priority_fee_lamports: Lamports(5_000),
        jito_tip_lamports: Lamports(10_000),
        venue_fee_bps: 100, // 1%
    };

    let request = SimRequest {
        mode: Mode::Paper,
        venue: Venue::Pump,
        mint,
        signed_tx_base64: tx,
        expected_amount: 950_000,
        max_slippage_bps: 500,
        spend_lamports: Some(Lamports(1_000_000)),
        fees,
        honeypot_probe: None,
    };

    let report = DefaultSimulator
        .simulate(&bank, &request)
        .await
        .expect("simulate succeeds");

    let labels: Vec<&str> = report
        .fees
        .lines
        .iter()
        .map(|line| line.label.as_str())
        .collect();
    assert!(labels.contains(&"priority_fee"));
    assert!(labels.contains(&"jito_tip"));
    assert!(labels.contains(&"venue_fee"));

    assert_eq!(report.fees.venue_fee_lamports, Some(Lamports(10_000)));
    assert_eq!(
        report.fees.total_lamports,
        Lamports(5_000 + 10_000 + 10_000)
    );
}
