//! A frozen honeypot fixture fails the sell-back: the buy simulates fine,
//! but the paired sell-back probe transaction simulates as a program
//! error (the shape a frozen token account / blocked transfer-hook would
//! actually produce) — the overall report must refuse to send.

use base64::Engine;
use solana_sdk::pubkey::Pubkey;

use simulate::{
    DefaultSimulator, FeePlan, FixtureBank, HoneypotProbe, HoneypotVerdict, SimFail, SimRequest,
    Simulator,
};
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
async fn a_frozen_sell_back_honeypot_refuses_to_send() {
    let mint_key = Pubkey::new_unique();
    let mint = Mint::legacy(mint_key);
    let buy_tx = "buy-tx-honeypot".to_string();
    let sell_tx = "sell-tx-frozen".to_string();

    let bank = FixtureBank::new()
        .with_fixture(
            buy_tx.clone(),
            rpc::SimResult {
                endpoint: "fixture".to_string(),
                success: true,
                logs: vec![trade_event_log(mint_key, true, 1_000_000, 900_000)],
                units_consumed: Some(1_000),
                error: None,
            },
        )
        .with_fixture(
            sell_tx.clone(),
            rpc::SimResult {
                endpoint: "fixture".to_string(),
                success: false,
                logs: vec![],
                units_consumed: None,
                error: Some(
                    "custom program error: 0x11 (account frozen, transfer blocked)".to_string(),
                ),
            },
        );

    let request = SimRequest {
        mode: Mode::Paper,
        venue: Venue::Pump,
        mint,
        signed_tx_base64: buy_tx,
        expected_amount: 900_000,
        max_slippage_bps: 500,
        spend_lamports: Some(Lamports(1_000_000)),
        fees: FeePlan::none(),
        honeypot_probe: Some(HoneypotProbe {
            sell_tx_base64: sell_tx,
        }),
    };

    let report = DefaultSimulator
        .simulate(&bank, &request)
        .await
        .expect("simulate succeeds; the buy itself simulated fine");

    assert!(
        !report.would_send.allowed,
        "a frozen sell-back must veto the send, reason was: {}",
        report.would_send.reason
    );
    assert!(matches!(
        report.honeypot,
        Some(HoneypotVerdict::SellSimulationFailed { .. })
    ));
    assert!(matches!(report.fail, Some(SimFail::Honeypot { .. })));
}

#[tokio::test]
async fn a_sell_back_with_no_decoded_sell_event_is_also_treated_as_a_honeypot_fail() {
    let mint_key = Pubkey::new_unique();
    let mint = Mint::legacy(mint_key);
    let buy_tx = "buy-tx-no-event".to_string();
    let sell_tx = "sell-tx-no-event".to_string();

    let bank = FixtureBank::new()
        .with_fixture(
            buy_tx.clone(),
            rpc::SimResult {
                endpoint: "fixture".to_string(),
                success: true,
                logs: vec![trade_event_log(mint_key, true, 1_000_000, 900_000)],
                units_consumed: Some(1_000),
                error: None,
            },
        )
        .with_fixture(
            sell_tx.clone(),
            rpc::SimResult {
                endpoint: "fixture".to_string(),
                // RPC-level "success" with no sell event at all — e.g. a
                // transfer-fee extension that eats the whole amount so no
                // TradeEvent is ever emitted.
                success: true,
                logs: vec!["Program log: no trade event here".to_string()],
                units_consumed: Some(900),
                error: None,
            },
        );

    let request = SimRequest {
        mode: Mode::Paper,
        venue: Venue::Pump,
        mint,
        signed_tx_base64: buy_tx,
        expected_amount: 900_000,
        max_slippage_bps: 500,
        spend_lamports: Some(Lamports(1_000_000)),
        fees: FeePlan::none(),
        honeypot_probe: Some(HoneypotProbe {
            sell_tx_base64: sell_tx,
        }),
    };

    let report = DefaultSimulator
        .simulate(&bank, &request)
        .await
        .expect("simulate succeeds");

    assert!(!report.would_send.allowed);
    assert_eq!(report.honeypot, Some(HoneypotVerdict::NoSellEventObserved));
    assert!(matches!(report.fail, Some(SimFail::Honeypot { .. })));
}
