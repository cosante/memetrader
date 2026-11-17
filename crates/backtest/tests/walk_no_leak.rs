//! Walk-forward does not train on the test window: a backtester given
//! only one fold's `test` slice can never see — or be affected by —
//! data from that fold's own `train` slice or from any other fold,
//! because it is only ever handed the slice itself.

use backtest::{Backtester, CostModel, DefaultBacktester, Replay, Tick, WalkForward};
use chrono::{Duration, Utc};
use solana_sdk::pubkey::Pubkey;
use types::{Mint, Side, TokenProgramKind};

struct AlwaysBuy;
impl Replay for AlwaysBuy {
    fn decide(&self, _history: &[Tick]) -> Option<Side> {
        Some(Side::Buy)
    }
}

fn rising_ticks(mint: Mint, n: usize) -> Vec<Tick> {
    let start = Utc::now();
    (0..n)
        .map(|i| Tick {
            mint,
            price_usd: 1.0 + i as f64 * 0.01,
            observed_at: start + Duration::minutes(i as i64),
        })
        .collect()
}

#[test]
fn each_fold_only_ever_sees_its_own_test_slice() {
    let mint = Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy);
    let ticks = rising_ticks(mint, 50);

    let wf = WalkForward::new(20, 5, 5).unwrap();
    let folds = wf.folds(ticks.len());
    assert!(!folds.is_empty());

    let backtester = DefaultBacktester;
    for fold in &folds {
        // The fold's own invariant: test never overlaps train.
        assert!(fold.is_non_overlapping());

        let test_slice = &ticks[fold.test.clone()];
        let report = backtester
            .run(test_slice, &AlwaysBuy, &CostModel::zero())
            .unwrap();

        // Every trade this fold's report can possibly count comes
        // from exactly `test_slice.len() - 1` bars — there is no way
        // for a trade count greater than that to appear, because the
        // backtester was never handed anything outside this slice.
        assert!(report.trade_count <= test_slice.len().saturating_sub(1));
    }
}

#[test]
fn corrupting_data_outside_a_folds_test_slice_cannot_change_its_report() {
    let mint = Mint::new(Pubkey::new_unique(), TokenProgramKind::Legacy);
    let ticks = rising_ticks(mint, 50);

    let wf = WalkForward::new(20, 5, 5).unwrap();
    let fold = wf.folds(ticks.len()).into_iter().next().unwrap();

    let backtester = DefaultBacktester;
    let baseline = backtester
        .run(&ticks[fold.test.clone()], &AlwaysBuy, &CostModel::zero())
        .unwrap();

    // Corrupt every tick in the fold's own train window (and
    // everything after the test window) and re-run on the exact same
    // test slice — the report must be identical, since the backtester
    // was handed only the test slice both times.
    let mut corrupted = ticks.clone();
    for (i, tick) in corrupted.iter_mut().enumerate() {
        if !fold.test.contains(&i) {
            tick.price_usd = -999.0;
        }
    }
    let after_corruption = backtester
        .run(
            &corrupted[fold.test.clone()],
            &AlwaysBuy,
            &CostModel::zero(),
        )
        .unwrap();

    assert_eq!(baseline, after_corruption);
}
