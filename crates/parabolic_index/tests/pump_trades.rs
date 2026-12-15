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

/// A pump.fun `buy` as `getTransaction` (json) shows it: account indices
/// into the message keys, base58 data.
fn buy_tx(top_level: bool, err: Value, creator_vault: &str) -> Value {
    let mint = "Mint1111111111111111111111111111111111111111";
    // Keys: payer, pump.fun, then the buy's own accounts.
    let mut keys = vec![FEE_PAYER.to_string(), PUMP_FUN_PROGRAM.to_string(), ROUTER.to_string()];
    let names = [
        "Globa1", "FeeRec", mint, "Curve1", "CurveAta", "UserAta", FEE_PAYER, "Sys", "Tok",
        creator_vault, "EvAuth", PUMP_FUN_PROGRAM,
    ];
    let mut idx = Vec::new();
    for n in names {
        let i = keys.iter().position(|k| k == n).unwrap_or_else(|| {
            keys.push(n.to_string());
            keys.len() - 1
        });
        idx.push(i);
    }
    let mut data = parabolic_index::tx::PUMP_BUY_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&1u64.to_le_bytes());
    data.extend_from_slice(&2u64.to_le_bytes());
    let ix = json!({ "programIdIndex": 1, "accounts": idx, "data": bs58::encode(&data).into_string() });
    let router = json!({ "programIdIndex": 2, "accounts": [], "data": "" });
    let (top, inner) = if top_level {
        (vec![ix], json!([]))
    } else {
        (vec![router], json!([{ "index": 0, "instructions": [ix] }]))
    };
    json!({
        "slot": 400_000_001u64,
        "transaction": {
            "signatures": ["5buySig"],
            "message": { "accountKeys": keys, "instructions": top }
        },
        "meta": { "err": err, "logMessages": [], "innerInstructions": inner }
    })
}

#[test]
fn a_buy_names_the_creator_vault_it_paid_top_level_or_through_a_router() {
    let vault = "Vau1t11111111111111111111111111111111111111";
    for top in [true, false] {
        let parsed = parse(&buy_tx(top, Value::Null, vault));
        assert_eq!(parsed.pump_fee_routes.len(), 1, "top_level={top}");
        let r = &parsed.pump_fee_routes[0];
        assert_eq!(r.mint, "Mint1111111111111111111111111111111111111111");
        assert_eq!(r.creator_vault, vault);
    }
}

#[test]
fn a_failed_buy_proves_nothing_about_the_creator_vault() {
    let parsed = parse(&buy_tx(true, json!({"InstructionError": [0, "Custom"]}), "AnyVau1t"));
    assert!(parsed.pump_fee_routes.is_empty());
}

#[test]
fn the_buy_discriminator_and_slots_match_the_builder() {
    use solana_sdk::pubkey::Pubkey;
    let (user, mint, creator) = (Pubkey::new_unique(), Pubkey::new_unique(), Pubkey::new_unique());
    let bundle = ix::pump_buy::build(&ix::pump_buy::PumpBuyParams {
        user,
        mint,
        fee_recipient: Pubkey::new_unique(),
        creator,
        amount: 1,
        max_sol_cost: 2,
    })
    .unwrap();
    let buy = &bundle.instructions[0];
    assert_eq!(buy.data[..8], parabolic_index::tx::PUMP_BUY_DISCRIMINATOR);
    assert_eq!(buy.accounts[2].pubkey, mint);
    assert_eq!(buy.accounts[9].pubkey, ix::pump_buy::creator_vault_pda(&creator));
}
