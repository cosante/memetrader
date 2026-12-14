//! Raydium CP-Swap swap decoding: discriminators re-derived from
//! Anchor's formula, both `SwapEvent` shapes, and the instruction +
//! event join that answers "did this wallet sell this mint".

use base64::Engine;
use decode::{
    cp_swap_program_id, cp_swap_trades_from_tx, CpSwapAccounts, CpSwapEvent, CpSwapInstruction,
    CpSwapIx, CP_SWAP_BASE_INPUT_IX_DISCRIMINATOR, CP_SWAP_BASE_OUTPUT_IX_DISCRIMINATOR,
    CP_SWAP_EVENT_DISCRIMINATOR,
};
use sha2::{Digest, Sha256};
use solana_sdk::pubkey::Pubkey;

fn disc(prefix: &str, name: &str) -> [u8; 8] {
    let d = Sha256::digest(format!("{prefix}:{name}").as_bytes());
    let mut out = [0u8; 8];
    out.copy_from_slice(&d[..8]);
    out
}

fn pk(n: u8) -> Pubkey {
    Pubkey::new_from_array([n; 32])
}

fn ix_data(disc: [u8; 8], a: u64, b: u64) -> Vec<u8> {
    let mut v = disc.to_vec();
    v.extend_from_slice(&a.to_le_bytes());
    v.extend_from_slice(&b.to_le_bytes());
    v
}

/// 13 accounts: payer=1, pool=4, input mint=11, output mint=12.
fn accounts(payer: u8, pool: u8, in_mint: u8, out_mint: u8) -> Vec<Pubkey> {
    let mut keys: Vec<Pubkey> = (0..13).map(|i| pk(100 + i)).collect();
    keys[0] = pk(payer);
    keys[3] = pk(pool);
    keys[10] = pk(in_mint);
    keys[11] = pk(out_mint);
    keys
}

fn event_bytes(pool: u8, input: u64, output: u64, ext: Option<(u8, u8)>) -> Vec<u8> {
    let mut v = CP_SWAP_EVENT_DISCRIMINATOR.to_vec();
    v.extend_from_slice(pk(pool).as_ref());
    for x in [1_000u64, 2_000, input, output, 0, 0] {
        v.extend_from_slice(&x.to_le_bytes());
    }
    v.push(1); // base_input
    if let Some((im, om)) = ext {
        v.extend_from_slice(pk(im).as_ref());
        v.extend_from_slice(pk(om).as_ref());
        v.extend_from_slice(&25u64.to_le_bytes());
        v.extend_from_slice(&5u64.to_le_bytes());
        v.push(0);
    }
    v
}

fn data_line(bytes: &[u8]) -> String {
    format!(
        "Program data: {}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

fn cp_frame(payloads: &[Vec<u8>], depth: u8) -> Vec<String> {
    let id = cp_swap_program_id().to_string();
    let mut v = vec![format!("Program {id} invoke [{depth}]")];
    v.extend(payloads.iter().map(|p| data_line(p)));
    v.push(format!("Program {id} success"));
    v
}

#[test]
fn discriminators_match_anchors_formula() {
    assert_eq!(
        CP_SWAP_BASE_INPUT_IX_DISCRIMINATOR,
        disc("global", "swap_base_input")
    );
    assert_eq!(
        CP_SWAP_BASE_OUTPUT_IX_DISCRIMINATOR,
        disc("global", "swap_base_output")
    );
    assert_eq!(CP_SWAP_EVENT_DISCRIMINATOR, disc("event", "SwapEvent"));
    assert_eq!(
        cp_swap_program_id().to_string(),
        "CPMMoo8L3F4NbTegBCKVNunggL7H1ZpdTHKxQB5qKP1C"
    );
}

#[test]
fn instructions_decode_and_others_are_typed_errors() {
    assert_eq!(
        CpSwapInstruction::decode(&ix_data(CP_SWAP_BASE_INPUT_IX_DISCRIMINATOR, 5, 7)).unwrap(),
        CpSwapInstruction::SwapBaseInput {
            amount_in: 5,
            minimum_amount_out: 7
        }
    );
    assert_eq!(
        CpSwapInstruction::decode(&ix_data(CP_SWAP_BASE_OUTPUT_IX_DISCRIMINATOR, 9, 3)).unwrap(),
        CpSwapInstruction::SwapBaseOutput {
            max_amount_in: 9,
            amount_out: 3
        }
    );
    assert!(CpSwapInstruction::decode(&ix_data(disc("global", "deposit"), 1, 1)).is_err());
    assert!(CpSwapInstruction::decode(&CP_SWAP_BASE_INPUT_IX_DISCRIMINATOR[..]).is_err());
    assert!(CpSwapAccounts::from_keys(&accounts(1, 2, 3, 4)[..12]).is_err());
}

#[test]
fn both_event_shapes_decode() {
    let old = CpSwapEvent::decode(&event_bytes(4, 10, 20, None)).unwrap();
    assert_eq!((old.input_amount, old.output_amount), (10, 20));
    assert!(old.base_input && old.extension.is_none());
    let new = CpSwapEvent::decode(&event_bytes(4, 10, 20, Some((11, 12)))).unwrap();
    let ext = new.extension.unwrap();
    assert_eq!((ext.input_mint, ext.output_mint), (pk(11), pk(12)));
    assert_eq!((ext.trade_fee, ext.creator_fee), (25, 5));
    assert!(CpSwapEvent::decode(&event_bytes(4, 1, 2, None)[..60]).is_err());
}

#[test]
fn a_dev_sell_is_found_and_a_foreign_swap_event_is_ignored() {
    let dev = 1;
    let mint = 11;
    let wsol = 12;
    let sell_accts = accounts(dev, 4, mint, wsol);
    let sell_data = ix_data(CP_SWAP_BASE_INPUT_IX_DISCRIMINATOR, 500, 1);
    let deposit = ix_data(disc("global", "deposit"), 1, 1);

    // An aggregator frame around CP-Swap, plus another program that also
    // logs an event named `SwapEvent` (same discriminator) with a layout
    // that would decode to nonsense if it were read as CP-Swap's.
    let mut logs =
        vec!["Program JUP4Fb2cqiRUcaTHdrPC8h2gNsA2ETXiPDD33WcGuJB invoke [1]".to_string()];
    logs.extend(cp_frame(&[event_bytes(4, 500, 42, Some((mint, wsol)))], 2));
    logs.push("Program CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK invoke [2]".to_string());
    logs.push(data_line(&event_bytes(99, 7, 7, None)));
    logs.push("Program CAMMCzo5YL8w4VFF8KVHrK22GGUsp5VTaW7grrKgrWqK success".to_string());
    logs.push("Program JUP4Fb2cqiRUcaTHdrPC8h2gNsA2ETXiPDD33WcGuJB success".to_string());

    let trades = cp_swap_trades_from_tx(
        &[
            CpSwapIx {
                data: &deposit,
                accounts: &sell_accts,
            },
            CpSwapIx {
                data: &sell_data,
                accounts: &sell_accts,
            },
        ],
        &logs,
    )
    .unwrap();
    assert_eq!(trades.len(), 1);
    let t = trades[0];
    assert!(t.is_sell_of(&pk(dev), &pk(mint)));
    assert!(!t.is_buy_of(&pk(dev), &pk(mint)));
    assert_eq!(t.event.unwrap().output_amount, 42);
    assert_eq!(t.input_amount(), 500);
}

#[test]
fn a_missing_or_mismatched_event_leaves_the_trade_without_one() {
    let accts = accounts(1, 4, 11, 12);
    let data = ix_data(CP_SWAP_BASE_OUTPUT_IX_DISCRIMINATOR, 900, 10);
    let ixs = [CpSwapIx {
        data: &data,
        accounts: &accts,
    }];
    // No logs: falls back to the instruction's bound.
    let t = cp_swap_trades_from_tx(&ixs, &[]).unwrap()[0];
    assert!(t.event.is_none());
    assert_eq!(t.input_amount(), 900);
    // Event for another pool: not attached.
    let logs = cp_frame(&[event_bytes(5, 1, 1, None)], 1);
    assert!(cp_swap_trades_from_tx(&ixs, &logs).unwrap()[0]
        .event
        .is_none());
    // Event whose mints disagree with the accounts: not attached.
    let logs = cp_frame(&[event_bytes(4, 1, 1, Some((12, 11)))], 1);
    assert!(cp_swap_trades_from_tx(&ixs, &logs).unwrap()[0]
        .event
        .is_none());
}
