//! Confirms the walk-forward split used by `evalkit::walk_forward_split`
//! never lets the "test" window leak into the "train" window — a
//! strategy that was fit (even informally, by eyeballing the chart) on
//! data that overlaps its evaluation window would produce an optimistic,
//! dishonest leaderboard number.

use chrono::{Duration, Utc};
use papertrade::MarketTick;

fn ticks(n: usize) -> Vec<MarketTick> {
    let base = Utc::now();
    let mint = solana_pubkey::Pubkey::new_unique().to_string();
    (0..n)
        .map(|i| MarketTick {
            mint: mint.clone(),
            price_usd: 1.0 + i as f64 * 0.001,
            observed_at: base + Duration::seconds(i as i64),
        })
        .collect()
}

#[test]
fn train_and_test_windows_never_overlap_in_time() {
    let data = ticks(200);
    let (train, test) = evalkit::walk_forward_split(&data, 0.6);

    assert_eq!(train.len() + test.len(), data.len());
    assert_eq!(train.len(), 120);

    let train_max_ts = train.iter().map(|t| t.observed_at).max().unwrap();
    let test_min_ts = test.iter().map(|t| t.observed_at).min().unwrap();
    assert!(
        train_max_ts < test_min_ts,
        "train window must end strictly before the test window begins"
    );
}

#[test]
fn split_fraction_is_clamped_to_a_valid_range() {
    let data = ticks(50);
    let (train_all, test_none) = evalkit::walk_forward_split(&data, 5.0);
    assert_eq!(train_all.len(), 50);
    assert_eq!(test_none.len(), 0);

    let (train_none, test_all) = evalkit::walk_forward_split(&data, -1.0);
    assert_eq!(train_none.len(), 0);
    assert_eq!(test_all.len(), 50);
}
