//! One `getTransaction` (json, v0) result -> the events the indexer keeps.

use base64::Engine;
use serde_json::Value;
use solana_sdk::pubkey::Pubkey;

use crate::events::{
    decode_dbc_event, decode_dev_pool_event, decode_pump_trade, DbcEvent, DevPoolEvent, PumpTrade,
    PUMP_FUN_PROGRAM,
};

/// A confirmed, successful transaction reduced to what the tables hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedTx {
    pub signature: String,
    pub slot: u64,
    pub block_time: Option<i64>,
    /// First account key: the wallet that paid for and signed the tx.
    pub fee_payer: String,
    /// dev-pool events in log order.
    pub dev_pool: Vec<DevPoolEvent>,
    /// DBC events in inner-instruction order.
    pub dbc: Vec<DbcEvent>,
    /// pump.fun curve trades in log order (launches made with `pad=pump_fun`).
    pub pump: Vec<PumpTrade>,
    /// Token balances after the tx (closed accounts read as 0). WSOL skipped.
    pub token_balances: Vec<TokenBalance>,
    /// The creator vault each pump.fun `buy` in the tx paid (top-level or
    /// CPI), in instruction order.
    pub pump_fee_routes: Vec<PumpFeeRoute>,
}

/// One successful pump.fun `buy`'s `creator_vault` account. pump.fun checks
/// that account against the PDA `["creator-vault", curve.creator]`, so a
/// buy that succeeded names the coin's real creator vault: the proof of
/// where its creator fees go, with no account layout to trust.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PumpFeeRoute {
    pub mint: String,
    pub creator_vault: String,
}

/// pump.fun `buy`: `ix::pump_buy::BUY_IX_DISCRIMINATOR`.
pub const PUMP_BUY_DISCRIMINATOR: [u8; 8] = [102, 6, 61, 18, 1, 218, 235, 234];
/// Account positions in pump.fun's `buy` (`ix::pump_buy::build`).
const PUMP_BUY_MINT: usize = 2;
const PUMP_BUY_CREATOR_VAULT: usize = 9;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenBalance {
    pub account: String,
    pub mint: String,
    pub owner: String,
    pub amount: u64,
}

const NATIVE_MINT: &str = "So11111111111111111111111111111111111111112";

/// Reads a transaction. Failed transactions come back with no events:
/// their effects never happened.
pub fn parse_transaction(
    tx: &Value,
    dev_pool_program: &Pubkey,
    dbc_program: &Pubkey,
) -> Option<ParsedTx> {
    let meta = tx.get("meta")?;
    let msg = tx.get("transaction")?.get("message")?;
    let signature = tx
        .get("transaction")?
        .get("signatures")?
        .get(0)?
        .as_str()?
        .to_string();
    let keys = account_keys(msg, meta);
    let failed = meta.get("err").is_some_and(|e| !e.is_null());
    let mut out = ParsedTx {
        signature,
        slot: tx.get("slot")?.as_u64()?,
        block_time: tx.get("blockTime").and_then(Value::as_i64),
        fee_payer: keys.first().cloned().unwrap_or_default(),
        dev_pool: Vec::new(),
        dbc: Vec::new(),
        pump: Vec::new(),
        token_balances: Vec::new(),
        pump_fee_routes: Vec::new(),
    };
    if failed {
        return Some(out);
    }
    out.dev_pool = program_data(meta, &dev_pool_program.to_string())
        .iter()
        .filter_map(|b| decode_dev_pool_event(b))
        .collect();
    out.pump = program_data(meta, PUMP_FUN_PROGRAM)
        .iter()
        .filter_map(|b| decode_pump_trade(b))
        .collect();
    out.dbc = dbc_events(meta, &keys, &dbc_program.to_string());
    out.token_balances = token_balances(meta, &keys);
    out.pump_fee_routes = pump_fee_routes(msg, meta, &keys);
    Some(out)
}

/// Every pump.fun `buy` instruction, top-level first, then CPIs in
/// inner-instruction order. Only `buy` is read: its account order is the
/// one this repo builds and has run on devnet (`ix::pump_buy`).
fn pump_fee_routes(msg: &Value, meta: &Value, keys: &[String]) -> Vec<PumpFeeRoute> {
    let top = msg.get("instructions").and_then(Value::as_array);
    let inner = meta
        .get("innerInstructions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|g| g.get("instructions").and_then(Value::as_array))
        .flatten();
    top.into_iter()
        .flatten()
        .chain(inner)
        .filter_map(|ix| pump_buy_route(ix, keys))
        .collect()
}

fn pump_buy_route(ix: &Value, keys: &[String]) -> Option<PumpFeeRoute> {
    let key = |i: u64| keys.get(usize::try_from(i).ok()?).cloned();
    let pid = key(ix.get("programIdIndex")?.as_u64()?)?;
    if pid != PUMP_FUN_PROGRAM {
        return None;
    }
    let data = bs58::decode(ix.get("data")?.as_str()?).into_vec().ok()?;
    if data.get(..8)? != PUMP_BUY_DISCRIMINATOR {
        return None;
    }
    let accounts = ix.get("accounts")?.as_array()?;
    let at = |i: usize| accounts.get(i).and_then(Value::as_u64).and_then(key);
    Some(PumpFeeRoute {
        mint: at(PUMP_BUY_MINT)?,
        creator_vault: at(PUMP_BUY_CREATOR_VAULT)?,
    })
}

/// Static keys, then loaded writable, then loaded readonly: the index
/// order `programIdIndex` uses for v0 transactions.
fn account_keys(msg: &Value, meta: &Value) -> Vec<String> {
    let strs = |v: Option<&Value>| -> Vec<String> {
        v.and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|k| k.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default()
    };
    let loaded = meta.get("loadedAddresses");
    let mut keys = strs(msg.get("accountKeys"));
    keys.extend(strs(loaded.and_then(|l| l.get("writable"))));
    keys.extend(strs(loaded.and_then(|l| l.get("readonly"))));
    keys
}

/// `Program data:` payloads logged while `program` is the running program.
/// A call stack follows `invoke` / `success` / `failed` lines so data
/// logged by a program it calls into is never read as its own. This
/// matters for pump.fun too: Anchor event discriminators carry no program
/// id, so a router or another launchpad that names an event `TradeEvent`
/// would otherwise be read with pump.fun's layout.
fn program_data(meta: &Value, program: &str) -> Vec<Vec<u8>> {
    let Some(logs) = meta.get("logMessages").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut stack: Vec<&str> = Vec::new();
    let mut out = Vec::new();
    for line in logs.iter().filter_map(Value::as_str) {
        if let Some(rest) = line.strip_prefix("Program data: ") {
            if stack.last() == Some(&program) {
                if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(rest.trim()) {
                    out.push(bytes);
                }
            }
            continue;
        }
        let Some(rest) = line.strip_prefix("Program ") else {
            continue;
        };
        let mut parts = rest.split_whitespace();
        let (Some(id), Some(word)) = (parts.next(), parts.next()) else {
            continue;
        };
        match word {
            "invoke" => stack.push(id),
            "success" | "failed" | "failed:" => {
                stack.pop();
            }
            _ => {}
        }
    }
    out
}

/// DBC `emit_cpi!` self-invocations among the inner instructions.
fn dbc_events(meta: &Value, keys: &[String], program: &str) -> Vec<DbcEvent> {
    let Some(groups) = meta.get("innerInstructions").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for group in groups {
        let Some(ixs) = group.get("instructions").and_then(Value::as_array) else {
            continue;
        };
        for ix in ixs {
            let pid = ix
                .get("programIdIndex")
                .and_then(Value::as_u64)
                .and_then(|i| keys.get(i as usize));
            if pid.map(String::as_str) != Some(program) {
                continue;
            }
            let Some(data) = ix.get("data").and_then(Value::as_str) else {
                continue;
            };
            if let Ok(bytes) = bs58::decode(data).into_vec() {
                out.extend(decode_dbc_event(&bytes));
            }
        }
    }
    out
}

/// postTokenBalances, plus a zero for every account in preTokenBalances
/// that is gone afterwards (closed in this tx).
fn token_balances(meta: &Value, keys: &[String]) -> Vec<TokenBalance> {
    let read = |field: &str| -> Vec<(u64, TokenBalance)> {
        meta.get(field)
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(|r| {
                        let index = r.get("accountIndex")?.as_u64()?;
                        Some((
                            index,
                            TokenBalance {
                                account: keys.get(index as usize)?.clone(),
                                mint: r.get("mint")?.as_str()?.to_string(),
                                owner: r.get("owner")?.as_str()?.to_string(),
                                amount: r
                                    .get("uiTokenAmount")?
                                    .get("amount")?
                                    .as_str()?
                                    .parse()
                                    .ok()?,
                            },
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let post = read("postTokenBalances");
    let mut out: Vec<TokenBalance> = post.iter().map(|(_, b)| b.clone()).collect();
    for (index, mut b) in read("preTokenBalances") {
        if !post.iter().any(|(i, _)| *i == index) {
            b.amount = 0;
            out.push(b);
        }
    }
    out.retain(|b| b.mint != NATIVE_MINT);
    out
}
