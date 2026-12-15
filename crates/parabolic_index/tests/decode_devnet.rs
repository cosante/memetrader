//! Decodes two real devnet transactions of the walkthrough launch
//! (mint 6v2YHhMF…, DBC pool hjSk2mDe…) saved from getTransaction.

use devpool_client::dbc::dbc_program_id;
use parabolic_index::events::{DbcEvent, DevPoolEvent};
use parabolic_index::tx::parse_transaction;

const MINT: &str = "6v2YHhMFVmiFx5syLcUpdb2ydevcPShCoHTNLGbB1zoY";
const POOL: &str = "hjSk2mDeGBZv2VeL8bgz5XZfZHBaAW4DMPCheEs7q7q";
const CONFIG: &str = "EmKbesHeeLybwp5n7x6x5QT4BLEdHriBWZaw6e6d9QH";
const DEV: &str = "HwaSe4LvNra6KuNUCjr163UiWTAHRTXSEQnJmjM83p8Q";

fn load(name: &str) -> serde_json::Value {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn create_tx_yields_the_pool_and_the_dev_first_buy() {
    let tx = parse_transaction(
        &load("devnet_create_and_buy.json"),
        &devpool_client::program_id(),
        &dbc_program_id(),
    )
    .unwrap();
    assert_eq!(tx.fee_payer, DEV);
    assert!(tx.dev_pool.is_empty());
    let created = tx.dbc.iter().find_map(|e| match e {
        DbcEvent::PoolCreated {
            pool,
            base_mint,
            config,
            creator,
            ..
        } => Some((
            pool.to_string(),
            base_mint.to_string(),
            config.to_string(),
            creator.to_string(),
        )),
        _ => None,
    });
    assert_eq!(
        created,
        Some((POOL.into(), MINT.into(), CONFIG.into(), DEV.into()))
    );
    let swaps: Vec<_> = tx
        .dbc
        .iter()
        .filter_map(|e| match e {
            DbcEvent::Swap(s) => Some(s),
            _ => None,
        })
        .collect();
    assert_eq!(swaps.len(), 1, "one EvtSwap3, EvtSwap/EvtSwap2 skipped");
    let s = swaps[0];
    assert!(s.buy);
    assert_eq!(s.pool.to_string(), POOL);
    assert!(s.sol_amount > 0 && s.token_amount > 0 && s.trading_fee > 0);
    // Fees are taken in SOL, so the curve keeps what was paid minus fees.
    assert_eq!(
        s.quote_reserve,
        s.sol_amount - s.trading_fee - s.protocol_fee - s.referral_fee
    );
}

#[test]
fn lock_tx_yields_pool_initialized_and_attach() {
    let tx = parse_transaction(
        &load("devnet_lock_and_attach.json"),
        &devpool_client::program_id(),
        &dbc_program_id(),
    )
    .unwrap();
    let kinds: Vec<String> = tx.dev_pool.iter().map(DevPoolEvent::kind).collect();
    assert_eq!(kinds, ["pool_initialized", "dbc_pool_attached"]);
    match &tx.dev_pool[0] {
        DevPoolEvent::PoolInitialized {
            mint,
            dev,
            committed_lock_amount,
            ..
        } => {
            assert_eq!((mint.as_str(), dev.as_str()), (MINT, DEV));
            assert!(*committed_lock_amount > 0);
        }
        other => panic!("unexpected {other:?}"),
    }
    match &tx.dev_pool[1] {
        DevPoolEvent::DbcPoolAttached { mint, dbc_pool } => {
            assert_eq!((mint.as_str(), dbc_pool.as_str()), (MINT, POOL))
        }
        other => panic!("unexpected {other:?}"),
    }
}
