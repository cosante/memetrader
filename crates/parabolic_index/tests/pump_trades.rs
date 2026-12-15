//! pump.fun-pad launches trade on pump.fun's bonding curve, not on a DBC
//! pool. These check that their `TradeEvent`s reach `ParsedTx::pump`, and
//! only when pump.fun itself logged them.

use base64::Engine;
use devpool_client::dbc::dbc_program_id;
use parabolic_index::events::PUMP_FUN_PROGRAM;
use parabolic_index::tx::parse_transaction;
use serde_json::{json, Value};

const ROUTER: &str = "JUP6LkbZbjS1jKKwapdHNy74zcZ3tLUZoi5QNyVTaV4";
const FEE_PAYER: &str = "HwaSe4LvNra6KuNUCjr163UiWTAHRTXSEQnJmjM83p8Q";

fn data_line(payload: &[u8]) -> String {
    format!(
        "Program data: {}",
        base64::engine::general_purpose::STANDARD.encode(payload)
    )
}

fn tx(logs: Vec<String>, err: Value) -> Value {
    json!({
        "slot": 400_000_000u64,
        "blockTime": 1_765_800_000i64,
        "transaction": {
            "signatures": ["5pumpTradeSig"],
            "message": { "accountKeys": [FEE_PAYER, PUMP_FUN_PROGRAM] }
        },
        "meta": { "err": err, "logMessages": logs, "innerInstructions": [] }
    })
}

fn parse(v: &Value) -> parabolic_index::tx::ParsedTx {
    parse_transaction(v, &devpool_client::program_id(), &dbc_program_id()).unwrap()
}

#[test]
fn a_pump_fun_trade_is_read_with_the_trading_sides_layout() {
    let payload = decode::fixtures::PUMP_TRADE;
    let logs = vec![
        format!("Program {PUMP_FUN_PROGRAM} invoke [1]"),
        "Program log: Instruction: Buy".to_string(),
        data_line(payload),
        format!("Program {PUMP_FUN_PROGRAM} success"),
    ];
    let parsed = parse(&tx(logs, Value::Null));
    assert_eq!(parsed.pump.len(), 1);
    let ours = &parsed.pump[0];
    let theirs = decode::PumpTradeEvent::decode(payload).unwrap();
    assert_eq!(ours.mint, theirs.mint);
    assert_eq!(ours.user, theirs.user);
    assert_eq!(ours.buy, theirs.is_buy);
    assert_eq!(ours.sol_amount, theirs.sol_amount);
    assert_eq!(ours.token_amount, theirs.token_amount);
    assert_eq!(ours.timestamp, theirs.timestamp);
    assert_eq!(ours.virtual_sol_reserves, theirs.virtual_sol_reserves);
    assert_eq!(ours.virtual_token_reserves, theirs.virtual_token_reserves);
    assert_eq!(ours.real_sol_reserves, theirs.real_sol_reserves);
    assert_eq!(ours.real_token_reserves, theirs.real_token_reserves);
    assert!(parsed.dbc.is_empty() && parsed.dev_pool.is_empty());
}

#[test]
fn the_same_bytes_logged_by_another_program_are_not_a_pump_trade() {
    let payload = decode::fixtures::PUMP_TRADE;
    let logs = vec![
        format!("Program {ROUTER} invoke [1]"),
        // A router logging an event that happens to share the name.
        data_line(payload),
        format!("Program {PUMP_FUN_PROGRAM} invoke [2]"),
        data_line(payload),
        format!("Program {PUMP_FUN_PROGRAM} consumed 40000 of 180000 compute units"),
        format!("Program {PUMP_FUN_PROGRAM} success"),
        // Back in the router after pump.fun returned.
        data_line(payload),
        format!("Program {ROUTER} success"),
    ];
    let parsed = parse(&tx(logs, Value::Null));
    assert_eq!(parsed.pump.len(), 1, "only pump.fun's own line counts");
}

#[test]
fn a_failed_transaction_has_no_pump_trades() {
    let logs = vec![
        format!("Program {PUMP_FUN_PROGRAM} invoke [1]"),
        data_line(decode::fixtures::PUMP_TRADE),
        format!("Program {PUMP_FUN_PROGRAM} failed: custom program error: 0x1772"),
    ];
    let parsed = parse(&tx(logs, json!({ "InstructionError": [0, { "Custom": 6002 }] })));
    assert!(parsed.pump.is_empty());
}
