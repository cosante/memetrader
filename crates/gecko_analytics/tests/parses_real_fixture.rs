//! Parses and scores `testdata/trending_pools_solana.json` — a real
//! response body saved 2026-12-06 from
//! `GET https://api.coingecko.com/api/v3/onchain/networks/solana/trending_pools?page=1`
//! (no API key; the public tier this crate calls by default). Not a
//! hand-written fixture: it is the exact bytes CoinGecko returned, so
//! this test proves the parser against real-world shape, not an
//! idealized one.

use gecko_analytics::{LongTailReport, LongTailScore, PoolSnapshot};

fn load_fixture() -> serde_json::Value {
    let raw = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/testdata/trending_pools_solana.json"
    ))
    .expect("fixture file must exist");
    serde_json::from_str(&raw).expect("fixture must be valid JSON")
}

#[test]
fn parses_every_pool_in_the_real_fixture() {
    let body = load_fixture();
    let pools = PoolSnapshot::from_response(&body);
    // The saved page had 20 pools; a future re-save with a different
    // count would be a real signal the API shape changed, not a flake
    // to silently loosen — see docs/how-this-fixture-was-saved.md.
    assert_eq!(pools.len(), 20);
    for pool in &pools {
        assert!(!pool.id.is_empty());
        assert!(!pool.address.is_empty());
    }
}

#[test]
fn every_real_pool_scores_without_panicking_and_has_at_least_one_signal() {
    let body = load_fixture();
    let pools = PoolSnapshot::from_response(&body);
    let scores: Vec<LongTailScore> = pools.iter().map(LongTailScore::compute).collect();
    assert_eq!(scores.len(), 20);
    // Real CoinGecko trending-pool data always carries fdv/reserve/
    // volume/transactions — so every real pool should clear at least
    // one of the four signals. A pool with zero signals on live data
    // would mean this crate's field names drifted from the live API.
    for score in &scores {
        assert!(
            score.signals_present > 0,
            "pool {} scored with zero computable signals",
            score.pool_name
        );
    }
}

#[test]
fn full_report_renders_markdown_and_json_from_the_real_fixture() {
    let body = load_fixture();
    let pools = PoolSnapshot::from_response(&body);
    let scores: Vec<LongTailScore> = pools.iter().map(LongTailScore::compute).collect();
    let report = LongTailReport::build("solana", "coingecko-onchain-dex-fixture", scores);

    let md = report.render_markdown();
    assert!(md.contains("# Long-tail analytics — solana"));
    assert!(md.contains("Data by CoinGecko API"));
    assert!(md.contains("20 pools scored"));

    let json = report.render_json().expect("report must serialize");
    let parsed: serde_json::Value = serde_json::from_str(&json).expect("must be valid JSON");
    assert_eq!(parsed["pools_scored"], 20);
}
