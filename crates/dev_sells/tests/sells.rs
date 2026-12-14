use base64::Engine;
use serde_json::{json, Value};
use solana_sdk::pubkey::Pubkey;

use dev_sells::{inbox, report, wallet_trades, DecodedTx, Side, Venue, ANCHOR_EVENT_CPI_TAG};

const PUMP: &str = "6EF8rrecthR5Dkzon8Nwu78hRvfCKubJ14M5uBEwF6P";
const CPMM: &str = "CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C";

fn pk(n: u8) -> Pubkey {
    Pubkey::new_from_array([n; 32])
}

fn b58(bytes: &[u8]) -> String {
    bs58::encode(bytes).into_string()
}

fn pump_trade(mint: Pubkey, user: Pubkey, is_buy: bool, tokens: u64, sol: u64) -> Vec<u8> {
    let mut v = decode::PUMP_TRADE_EVENT_DISCRIMINATOR.to_vec();
    v.extend_from_slice(mint.as_ref());
    v.extend_from_slice(&sol.to_le_bytes());
    v.extend_from_slice(&tokens.to_le_bytes());
    v.push(is_buy as u8);
    v.extend_from_slice(user.as_ref());
    v.extend_from_slice(&1_700_000_000i64.to_le_bytes());
    for _ in 0..4 {
        v.extend_from_slice(&1u64.to_le_bytes());
    }
    v
}

fn cp_event(pool: Pubkey, input: u64, output: u64) -> Vec<u8> {
    let mut v = decode::CP_SWAP_EVENT_DISCRIMINATOR.to_vec();
    v.extend_from_slice(pool.as_ref());
    for x in [10u64, 20, input, output, 0, 0] {
        v.extend_from_slice(&x.to_le_bytes());
    }
    v.push(1);
    v
}

fn data_line(b: &[u8]) -> String {
    format!(
        "Program data: {}",
        base64::engine::general_purpose::STANDARD.encode(b)
    )
}

/// Keys: 0 dev, 1 mint, 2 wsol, 3 pool, 4 pump program, 5 cpmm program,
/// 6..=12 filler. Built as a v0 tx: 4.. come from a lookup table.
fn tx_json(
    sig: &str,
    err: Value,
    outer: Vec<Value>,
    inner: Vec<Value>,
    logs: Vec<String>,
) -> Value {
    let static_keys: Vec<String> = [pk(1), pk(11), pk(12), pk(4)]
        .iter()
        .map(|p| p.to_string())
        .collect();
    let mut filler: Vec<String> = (20..27).map(|i| pk(i).to_string()).collect();
    filler.insert(0, CPMM.to_string());
    filler.insert(0, PUMP.to_string());
    json!({"jsonrpc":"2.0","id":1,"result":{
        "blockTime": 1_765_700_000,
        "slot": 1,
        "transaction": {"signatures":[sig], "message": {"accountKeys": static_keys, "instructions": outer}},
        "meta": {"err": err, "logMessages": logs, "innerInstructions": inner,
                 "loadedAddresses": {"writable": filler[..4].to_vec(), "readonly": filler[4..].to_vec()}}
    }})
}

/// The 13 CP-Swap swap accounts as key indexes: payer 0, pool 3,
/// input mint `inp`, output mint `outp`.
fn cp_accounts(inp: usize, outp: usize) -> Vec<usize> {
    vec![0, 6, 7, 3, 8, 9, 10, 11, 12, 6, inp, outp, 7]
}

fn cp_ix(disc: [u8; 8], a: u64, b: u64, inp: usize, outp: usize) -> Value {
    let mut d = disc.to_vec();
    d.extend_from_slice(&a.to_le_bytes());
    d.extend_from_slice(&b.to_le_bytes());
    json!({"programIdIndex": 5, "accounts": cp_accounts(inp, outp), "data": b58(&d)})
}

#[test]
fn finds_pump_and_cp_swap_sells_and_ignores_others() {
    let dev = pk(1);
    let mint = pk(11);
    // tx1: pump.fun sell by dev, logged in pump's own frame, plus a buy
    // by someone else.
    let tx1 = tx_json(
        "sig1",
        Value::Null,
        vec![json!({"programIdIndex": 4, "accounts": [0], "data": b58(&[1,2,3])})],
        vec![],
        vec![
            format!("Program {PUMP} invoke [1]"),
            data_line(&pump_trade(mint, dev, false, 5_000, 70)),
            data_line(&pump_trade(mint, pk(99), true, 1, 1)),
            format!("Program {PUMP} success"),
        ],
    );
    // tx2: CP-Swap sell, mint -> wsol, routed as an inner instruction.
    let tx2 = tx_json(
        "sig2",
        Value::Null,
        vec![json!({"programIdIndex": 6, "accounts": [], "data": ""})],
        vec![json!({"index": 0, "instructions": [
            cp_ix(decode::CP_SWAP_BASE_INPUT_IX_DISCRIMINATOR, 9_000, 1, 1, 2)
        ]})],
        vec![
            format!("Program {} invoke [1]", pk(20)),
            format!("Program {CPMM} invoke [2]"),
            data_line(&cp_event(pk(4), 9_000, 33)),
            format!("Program {CPMM} success"),
            format!("Program {} success", pk(20)),
        ],
    );
    // tx3: a failed sell: ignored.
    let tx3 = tx_json(
        "sig3",
        json!({"InstructionError":[0,"Custom"]}),
        vec![cp_ix(
            decode::CP_SWAP_BASE_INPUT_IX_DISCRIMINATOR,
            1,
            1,
            1,
            2,
        )],
        vec![],
        vec![],
    );
    // tx4: a CP-Swap buy of the mint (wsol -> mint) with no event.
    let tx4 = tx_json(
        "sig4",
        Value::Null,
        vec![cp_ix(
            decode::CP_SWAP_BASE_OUTPUT_IX_DISCRIMINATOR,
            50,
            700,
            2,
            1,
        )],
        vec![],
        vec![],
    );
    let txs: Vec<DecodedTx> = [tx1, tx2, tx3, tx4]
        .iter()
        .map(|v| DecodedTx::from_json(v).unwrap())
        .collect();
    let rep = report(&dev, &mint, &txs, vec![]).unwrap();
    assert!(rep.sold);
    assert_eq!(rep.transactions_failed_or_skipped, 1);
    assert_eq!(rep.sells.len(), 2);
    assert_eq!(rep.tokens_sold, 14_000);
    assert_eq!(rep.sells[0].venue, Venue::PumpFun);
    assert_eq!(rep.sells[0].other_amount, Some(70));
    let cp = rep
        .sells
        .iter()
        .find(|s| s.venue == Venue::RaydiumCpSwap)
        .unwrap();
    assert_eq!(cp.other_amount, Some(33));
    assert_eq!(cp.other_mint.as_deref(), Some(pk(12).to_string().as_str()));
    assert_eq!(rep.buys.len(), 1);
    assert_eq!(rep.buys[0].side, Side::Buy);
    assert_eq!(rep.buys[0].token_amount, 700);
    // Someone else's wallet: nothing.
    assert!(!report(&pk(99), &pk(12), &txs, vec![]).unwrap().sold);
}

#[test]
fn pump_event_via_emit_cpi_is_read_when_logs_have_none() {
    let mut cpi = ANCHOR_EVENT_CPI_TAG.to_vec();
    cpi.extend(pump_trade(pk(11), pk(1), false, 42, 7));
    let tx = tx_json(
        "sig5",
        Value::Null,
        vec![json!({"programIdIndex": 4, "accounts": [0], "data": b58(&[9])})],
        vec![json!({"index": 0, "instructions": [
            {"programIdIndex": 4, "accounts": [], "data": b58(&cpi)}
        ]})],
        vec!["Program log: Instruction: Sell".into()],
    );
    let t = wallet_trades(&DecodedTx::from_json(&tx).unwrap(), &pk(1), &pk(11)).unwrap();
    assert_eq!(t.len(), 1);
    assert_eq!((t[0].side, t[0].token_amount), (Side::Sell, 42));
}

#[test]
fn the_cpi_tag_matches_anchor() {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(b"anchor:event");
    let mut be = [0u8; 8];
    be.copy_from_slice(&h[..8]);
    assert_eq!(u64::from_be_bytes(be).to_le_bytes(), ANCHOR_EVENT_CPI_TAG);
}

#[test]
fn bad_json_is_a_typed_error() {
    assert!(DecodedTx::from_json(&json!({"result": null})).is_err());
    assert!(DecodedTx::from_json(&json!({"foo": 1})).is_err());
}

#[test]
fn inbox_lines_pass_the_alerts_validator() {
    let tx = tx_json(
        "5sig",
        Value::Null,
        vec![json!({"programIdIndex": 4, "accounts": [0], "data": b58(&[1])})],
        vec![],
        vec![
            format!("Program {PUMP} invoke [1]"),
            data_line(&pump_trade(pk(11), pk(1), false, 10, 1)),
            format!("Program {PUMP} success"),
        ],
    );
    let rep = report(
        &pk(1),
        &pk(11),
        &[DecodedTx::from_json(&tx).unwrap()],
        vec![],
    )
    .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("alerts/inbox.jsonl");
    inbox::append(&path, &inbox::inbox_lines(&rep, true)).unwrap();
    inbox::append(&path, &inbox::inbox_lines(&rep, true)).unwrap();
    let (alerts, rejected) =
        alerts::sources::inbox::parse_inbox(&std::fs::read_to_string(&path).unwrap());
    assert_eq!(rejected, 0);
    assert_eq!(alerts.len(), 2);
    assert_eq!(alerts[0].id, alerts[1].id, "same sell, same id");
    assert_eq!(alerts[0].audience, alerts::Audience::Public);
    assert_eq!(alerts[0].links.len(), 1);
}
