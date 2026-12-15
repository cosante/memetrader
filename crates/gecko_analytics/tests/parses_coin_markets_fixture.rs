//! Parses and scores `testdata/coins_markets_solana_meme_asc.json` —
//! a real response body saved 2026-12-06 from
//! `GET https://api.coingecko.com/api/v3/coins/markets?vs_currency=usd&category=solana-meme-coins&per_page=20&order=market_cap_asc`
//! (no API key — the genuinely keyless path). Exact bytes CoinGecko
//! returned, not a hand-written fixture.

use gecko_analytics::{CoinMarketLongTailReport, CoinMarketSnapshot, LongTailCoinScore};

fn load_fixture() -> serde_json::Value {
    let raw = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/testdata/coins_markets_solana_meme_asc.json"
    ))
    .expect("fixture file must exist");
    serde_json::from_str(&raw).expect("fixture must be valid JSON")
}

#[test]
fn parses_every_coin_in_the_real_fixture() {
    let body = load_fixture();
    let coins = CoinMarketSnapshot::from_response(&body);
    assert_eq!(coins.len(), 20);
    for coin in &coins {
        assert!(!coin.id.is_empty());
    }
}

#[test]
fn real_fixture_includes_a_zero_market_cap_coin_and_does_not_panic_scoring_it() {
    let body = load_fixture();
    let coins = CoinMarketSnapshot::from_response(&body);
    // The real, saved response's first (smallest) coin has
    // market_cap: 0.0 — this must degrade turnover to None, not panic
    // or divide by zero.
    let first = &coins[0];
    assert_eq!(first.market_cap, Some(0.0));
    let score = LongTailCoinScore::compute(first);
    assert_eq!(score.turnover, None);
}

#[test]
fn full_coin_report_renders_from_the_real_fixture() {
    let body = load_fixture();
    let coins = CoinMarketSnapshot::from_response(&body);
    let scores: Vec<LongTailCoinScore> = coins.iter().map(LongTailCoinScore::compute).collect();
    let report = CoinMarketLongTailReport::build("solana-meme-coins", "fixture", scores);

    let md = report.render_markdown();
    assert!(md.contains("# Long-tail coin analytics — solana-meme-coins"));
    assert!(md.contains("Data by CoinGecko API"));
    assert!(md.contains("20 coins scored"));

    let json = report.render_json().expect("report must serialize");
    let parsed: serde_json::Value = serde_json::from_str(&json).expect("must be valid JSON");
    assert_eq!(parsed["coins_scored"], 20);
}
