//! Write and read a fill and a ledger row.

use chrono::Utc;
use storage::Store;

#[test]
fn writes_and_reads_a_fill() {
    let dir = tempfile::tempdir().unwrap();
    let db = storage::open(dir.path().join("roundtrip-fill.redb")).unwrap();

    let intent_id = types::IntentId::new();
    let fill = types::Fill {
        intent_id,
        side: types::Side::Buy,
        price_usd_micros: types::UsdMicros(1_500_000),
        filled_token_amount: 42_000,
        filled_at: Utc::now(),
        signature: Some("5sigfake".to_string()),
    };

    db.append_fill(&fill).unwrap();

    let fills = db.fills_for_intent(&intent_id.to_string()).unwrap();
    assert_eq!(fills.len(), 1);
    match &fills[0].kind {
        storage::FillEntryKind::Fill(f) => {
            assert_eq!(f.filled_token_amount, 42_000);
            assert_eq!(f.price_usd_micros, types::UsdMicros(1_500_000));
        }
        storage::FillEntryKind::FailedCost(_) => panic!("expected a Fill entry"),
    }
}

#[test]
fn writes_and_reads_a_ledger_row() {
    let dir = tempfile::tempdir().unwrap();
    let db = storage::open(dir.path().join("roundtrip-ledger.redb")).unwrap();

    let row = storage::LedgerRow::new_expected("trading_pnl", types::UsdMicros(2_000_000));
    db.append_ledger_row(&row).unwrap();

    let since = row.recorded_at - chrono::Duration::seconds(1);
    let rows = db.ledger_rows_since(since).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, row.id);
    assert_eq!(rows[0].line, "trading_pnl");
    assert_eq!(rows[0].expected_usd_micros, types::UsdMicros(2_000_000));
    assert!(rows[0].booked_usd_micros.is_none());
}

#[test]
fn writes_and_reads_a_failed_tx_cost() {
    let dir = tempfile::tempdir().unwrap();
    let db = storage::open(dir.path().join("roundtrip-cost.redb")).unwrap();

    let intent_id = types::IntentId::new();
    let cost = types::FailedTxCost {
        intent_id,
        reason: "slippage exceeded".to_string(),
        cost_usd_micros: types::UsdMicros(500),
        occurred_at: Utc::now(),
    };
    db.record_failed_tx_cost(&cost).unwrap();

    let records = db.fills_for_intent(&intent_id.to_string()).unwrap();
    assert_eq!(records.len(), 1);
    match &records[0].kind {
        storage::FillEntryKind::FailedCost(c) => assert_eq!(c.reason, "slippage exceeded"),
        storage::FillEntryKind::Fill(_) => panic!("expected a FailedCost entry"),
    }
}
