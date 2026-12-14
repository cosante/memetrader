//! `dev_sells`: did this wallet sell this mint?
//!
//! The Parabolic badge and claim checker need one fact per launch: has
//! the creator (or any named wallet) sold the coin. This crate answers
//! it from real transactions, for both places a Parabolic coin trades:
//!
//! - **pump.fun bonding curve**: the program's `TradeEvent` (`user`,
//!   `is_buy`, amounts), read from pump.fun's own log frame or from its
//!   `emit_cpi!` self-call.
//! - **Raydium CP-Swap (CPMM)**, where LaunchLab coins graduate:
//!   `decode::cp_swap_trades_from_tx` joins the swap instruction (which
//!   names the trader) with CP-Swap's `SwapEvent` (which has the amounts).
//!
//! Input is `getTransaction` JSON, from files or from a read-only RPC
//! (`rpc.rs`: `getSignaturesForAddress` + `getTransaction`, nothing
//! else). Failed transactions are ignored: a reverted sell moved nothing.
//!
//! Nothing here signs, sends or holds a key.

pub mod inbox;
pub mod rpc;
pub mod tx;

use serde::Serialize;
use solana_sdk::pubkey::Pubkey;

use decode::ids::{PUMP_FUN, RAYDIUM_CPMM};
use decode::{CpSwapIx, PumpTradeEvent};

pub use tx::{DecodedTx, RawIx};

#[derive(Debug, thiserror::Error)]
pub enum DevSellsError {
    #[error("bad transaction JSON: {0}")]
    BadTransaction(String),
    #[error("decode: {0}")]
    Decode(String),
    #[error("rpc: {0}")]
    Rpc(String),
    #[error("io at {path}: {message}")]
    Io { path: String, message: String },
}

pub type DevSellsResult<T> = Result<T, DevSellsError>;

/// Anchor's `emit_cpi!` prefix (`EVENT_IX_TAG_LE`): the first 8 bytes
/// of `sha256("anchor:event")` read as a big-endian `u64`, written
/// little-endian. Checked against the hash in this crate's tests.
pub const ANCHOR_EVENT_CPI_TAG: [u8; 8] = [0xe4, 0x45, 0xa5, 0x2e, 0x51, 0xcb, 0x9a, 0x1d];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Venue {
    PumpFun,
    RaydiumCpSwap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Buy,
    Sell,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WalletTrade {
    pub signature: String,
    pub block_time: Option<i64>,
    pub venue: Venue,
    pub side: Side,
    /// Raw token units of the mint (no decimals applied).
    pub token_amount: u64,
    /// The other side: lamports on pump.fun; raw units of the quote mint
    /// on CP-Swap. `None` when the CP-Swap event was missing and only an
    /// instruction bound is known.
    pub other_amount: Option<u64>,
    pub other_mint: Option<String>,
    /// 0-based position among this transaction's matching trades.
    pub index_in_tx: usize,
}

fn pump_trade_events(tx: &DecodedTx) -> Vec<PumpTradeEvent> {
    let from_logs: Vec<PumpTradeEvent> = decode::program_data_by_program(&tx.logs)
        .into_iter()
        .filter(|d| d.program_id == PUMP_FUN)
        .filter_map(|d| PumpTradeEvent::decode(&d.payload).ok())
        .collect();
    if !from_logs.is_empty() {
        return from_logs;
    }
    // emit_cpi!: an inner instruction to pump.fun itself whose data is
    // the CPI tag followed by the event bytes.
    tx.instructions
        .iter()
        .filter(|ix| ix.inner && ix.program_id.to_string() == PUMP_FUN)
        .filter(|ix| ix.data.len() > 8 && ix.data[..8] == ANCHOR_EVENT_CPI_TAG)
        .filter_map(|ix| PumpTradeEvent::decode(&ix.data[8..]).ok())
        .collect()
}

/// Every trade `wallet` made in `mint` in this transaction, on either
/// venue. A failed transaction has none.
pub fn wallet_trades(
    tx: &DecodedTx,
    wallet: &Pubkey,
    mint: &Pubkey,
) -> DevSellsResult<Vec<WalletTrade>> {
    if tx.failed {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for e in pump_trade_events(tx) {
        if &e.user == wallet && &e.mint == mint {
            out.push(WalletTrade {
                signature: tx.signature.clone(),
                block_time: tx.block_time,
                venue: Venue::PumpFun,
                side: if e.is_buy { Side::Buy } else { Side::Sell },
                token_amount: e.token_amount,
                other_amount: Some(e.sol_amount),
                other_mint: None,
                index_in_tx: out.len(),
            });
        }
    }

    let cp_ixs: Vec<CpSwapIx<'_>> = tx
        .instructions
        .iter()
        .filter(|ix| ix.program_id.to_string() == RAYDIUM_CPMM)
        .map(|ix| CpSwapIx {
            data: &ix.data,
            accounts: &ix.accounts,
        })
        .collect();
    if !cp_ixs.is_empty() {
        let trades = decode::cp_swap_trades_from_tx(&cp_ixs, &tx.logs)
            .map_err(|e| DevSellsError::Decode(e.to_string()))?;
        for t in trades {
            let (side, token_amount, other_amount, other_mint) = if t.is_sell_of(wallet, mint) {
                (
                    Side::Sell,
                    t.input_amount(),
                    t.event.map(|e| e.output_amount),
                    t.output_mint,
                )
            } else if t.is_buy_of(wallet, mint) {
                let out_amt = match (t.event, t.instruction) {
                    (Some(e), _) => e.output_amount,
                    (None, decode::CpSwapInstruction::SwapBaseOutput { amount_out, .. }) => {
                        amount_out
                    }
                    (
                        None,
                        decode::CpSwapInstruction::SwapBaseInput {
                            minimum_amount_out, ..
                        },
                    ) => minimum_amount_out,
                };
                (
                    Side::Buy,
                    out_amt,
                    t.event.map(|e| e.input_amount),
                    t.input_mint,
                )
            } else {
                continue;
            };
            out.push(WalletTrade {
                signature: tx.signature.clone(),
                block_time: tx.block_time,
                venue: Venue::RaydiumCpSwap,
                side,
                token_amount,
                other_amount,
                other_mint: Some(other_mint.to_string()),
                index_in_tx: out.len(),
            });
        }
    }
    Ok(out)
}

/// The answer over many transactions.
#[derive(Debug, Clone, Serialize)]
pub struct SellReport {
    pub wallet: String,
    pub mint: String,
    pub transactions_read: usize,
    pub transactions_failed_or_skipped: usize,
    pub sold: bool,
    pub sells: Vec<WalletTrade>,
    pub buys: Vec<WalletTrade>,
    pub tokens_sold: u128,
    pub tokens_bought: u128,
    pub first_sell_time: Option<i64>,
    /// Signatures whose JSON could not be read, with why. Listed, not
    /// hidden: an unreadable sell is still a sell we did not see.
    pub unreadable: Vec<(String, String)>,
}

pub fn report(
    wallet: &Pubkey,
    mint: &Pubkey,
    txs: &[DecodedTx],
    unreadable: Vec<(String, String)>,
) -> DevSellsResult<SellReport> {
    let mut sells = Vec::new();
    let mut buys = Vec::new();
    let mut failed = 0;
    for tx in txs {
        if tx.failed {
            failed += 1;
            continue;
        }
        for t in wallet_trades(tx, wallet, mint)? {
            match t.side {
                Side::Sell => sells.push(t),
                Side::Buy => buys.push(t),
            }
        }
    }
    sells.sort_by_key(|t| (t.block_time, t.signature.clone(), t.index_in_tx));
    buys.sort_by_key(|t| (t.block_time, t.signature.clone(), t.index_in_tx));
    Ok(SellReport {
        wallet: wallet.to_string(),
        mint: mint.to_string(),
        transactions_read: txs.len(),
        transactions_failed_or_skipped: failed,
        sold: !sells.is_empty(),
        tokens_sold: sells.iter().map(|t| u128::from(t.token_amount)).sum(),
        tokens_bought: buys.iter().map(|t| u128::from(t.token_amount)).sum(),
        first_sell_time: sells.iter().filter_map(|t| t.block_time).min(),
        sells,
        buys,
        unreadable,
    })
}
