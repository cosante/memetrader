//! Pump create/trade fixtures normalize, exercised through the crate's
//! public API (unit tests inside `src/normalize.rs` cover the same logic
//! from inside the crate; this is the black-box version the FP-10 file
//! tree asks for).

use chrono::Utc;
use ingest::{normalize_log, LogFrame};
use types::{Mint, Side, Venue};

fn mint() -> Mint {
    "11111111111111111111111111111111".parse().unwrap()
}

fn pump_frame(logs: Vec<String>) -> LogFrame {
    LogFrame {
        venue: Venue::Pump,
        program_id: "PumpProgram".to_string(),
        signature: "pump-sig".to_string(),
        slot: 12_345,
        logs,
        mint: Some(mint()),
        trader: Some("TraderWallet".to_string()),
        sol_lamports: Some(2_500_000_000),
        token_amount: Some(1_000_000),
        observed_at: Utc::now(),
    }
}

#[test]
fn a_pump_create_fixture_normalizes_to_no_trade() {
    let frame = pump_frame(vec![
        "Program PumpProgram invoke [1]".to_string(),
        "Program log: Instruction: Create".to_string(),
        "Program PumpProgram success".to_string(),
    ]);
    assert_eq!(normalize_log(&frame).unwrap(), None);
}

#[test]
fn a_pump_buy_fixture_normalizes_to_a_trade_update() {
    let frame = pump_frame(vec![
        "Program PumpProgram invoke [1]".to_string(),
        "Program log: Instruction: Buy".to_string(),
        "Program PumpProgram success".to_string(),
    ]);
    let update = normalize_log(&frame).unwrap().expect("a trade");
    assert_eq!(update.venue, Venue::Pump);
    assert_eq!(update.side, Side::Buy);
    assert_eq!(update.mint, mint());
    assert_eq!(update.signature, "pump-sig");
    assert_eq!(update.sol_lamports, Some(2_500_000_000));
    assert_eq!(update.token_amount, Some(1_000_000));
    assert_eq!(update.slot, 12_345);
}

#[test]
fn a_pump_sell_fixture_normalizes_to_a_trade_update() {
    let frame = pump_frame(vec![
        "Program PumpProgram invoke [1]".to_string(),
        "Program log: Instruction: Sell".to_string(),
        "Program PumpProgram success".to_string(),
    ]);
    let update = normalize_log(&frame).unwrap().expect("a trade");
    assert_eq!(update.side, Side::Sell);
}
