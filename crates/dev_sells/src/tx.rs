//! A Solana `getTransaction` result (`"encoding": "json"`, legacy or v0)
//! flattened into the instructions that actually ran, in execution
//! order, with resolved account keys and raw data bytes.

use std::str::FromStr;

use serde::Deserialize;
use solana_sdk::pubkey::Pubkey;

use crate::{DevSellsError, DevSellsResult};

#[derive(Debug, Clone)]
pub struct RawIx {
    pub program_id: Pubkey,
    pub accounts: Vec<Pubkey>,
    pub data: Vec<u8>,
    /// `false` for a top-level instruction, `true` for a CPI.
    pub inner: bool,
}

#[derive(Debug, Clone)]
pub struct DecodedTx {
    pub signature: String,
    pub block_time: Option<i64>,
    pub failed: bool,
    pub instructions: Vec<RawIx>,
    pub logs: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Result_ {
    #[serde(rename = "blockTime")]
    block_time: Option<i64>,
    transaction: Tx,
    meta: Option<Meta>,
}

#[derive(Debug, Deserialize)]
struct Tx {
    signatures: Vec<String>,
    message: Message,
}

#[derive(Debug, Deserialize)]
struct Message {
    #[serde(rename = "accountKeys")]
    account_keys: Vec<String>,
    instructions: Vec<CompiledIx>,
}

#[derive(Debug, Deserialize)]
struct CompiledIx {
    #[serde(rename = "programIdIndex")]
    program_id_index: usize,
    accounts: Vec<usize>,
    data: String,
}

#[derive(Debug, Deserialize)]
struct Meta {
    err: Option<serde_json::Value>,
    #[serde(rename = "logMessages", default)]
    log_messages: Option<Vec<String>>,
    #[serde(rename = "innerInstructions", default)]
    inner_instructions: Option<Vec<InnerSet>>,
    #[serde(rename = "loadedAddresses", default)]
    loaded_addresses: Option<Loaded>,
}

#[derive(Debug, Deserialize)]
struct InnerSet {
    index: usize,
    instructions: Vec<CompiledIx>,
}

#[derive(Debug, Deserialize, Default)]
struct Loaded {
    #[serde(default)]
    writable: Vec<String>,
    #[serde(default)]
    readonly: Vec<String>,
}

fn bad(msg: impl Into<String>) -> DevSellsError {
    DevSellsError::BadTransaction(msg.into())
}

impl DecodedTx {
    /// Accepts either the bare `result` object or a whole JSON-RPC
    /// envelope (`{"jsonrpc":..,"result":{..}}`).
    pub fn from_json(v: &serde_json::Value) -> DevSellsResult<Self> {
        let inner = v.get("result").unwrap_or(v);
        if inner.is_null() {
            return Err(bad("transaction not found (null result)"));
        }
        let r: Result_ =
            serde_json::from_value(inner.clone()).map_err(|e| bad(format!("shape: {e}")))?;
        let meta = r
            .meta
            .ok_or_else(|| bad("no meta: cannot tell success or read logs"))?;

        // Static keys, then v0 lookup-table keys: writable, then readonly.
        let loaded = meta.loaded_addresses.unwrap_or_default();
        let keys: Vec<Pubkey> = r
            .transaction
            .message
            .account_keys
            .iter()
            .chain(loaded.writable.iter())
            .chain(loaded.readonly.iter())
            .map(|k| Pubkey::from_str(k).map_err(|e| bad(format!("account key {k}: {e}"))))
            .collect::<Result<_, _>>()?;

        let resolve = |ix: &CompiledIx, inner: bool| -> DevSellsResult<RawIx> {
            let key = |i: usize| {
                keys.get(i)
                    .copied()
                    .ok_or_else(|| bad(format!("account index {i} out of range")))
            };
            Ok(RawIx {
                program_id: key(ix.program_id_index)?,
                accounts: ix
                    .accounts
                    .iter()
                    .map(|&i| key(i))
                    .collect::<Result<_, _>>()?,
                data: bs58::decode(&ix.data)
                    .into_vec()
                    .map_err(|e| bad(format!("instruction data: {e}")))?,
                inner,
            })
        };

        let inner_sets = meta.inner_instructions.unwrap_or_default();
        let mut instructions = Vec::new();
        for (i, ix) in r.transaction.message.instructions.iter().enumerate() {
            instructions.push(resolve(ix, false)?);
            for set in inner_sets.iter().filter(|s| s.index == i) {
                for cpi in &set.instructions {
                    instructions.push(resolve(cpi, true)?);
                }
            }
        }

        Ok(Self {
            signature: r
                .transaction
                .signatures
                .first()
                .cloned()
                .ok_or_else(|| bad("no signature"))?,
            block_time: r.block_time,
            failed: meta.err.is_some_and(|e| !e.is_null()),
            instructions,
            logs: meta.log_messages.unwrap_or_default(),
        })
    }
}
