//! Integration test: the full pipeline (load CSV -> extract features -> CV) against
//! the committed fixture, exactly as `signal-score-train` runs it against the real
//! dataset. No network, no live `dataset.csv` dependency — this must keep working even
//! if the live bot's log (and therefore the real research dataset) changes shape.

use signal_score::{features::Candidate, leave_one_out, load_csv, walk_forward};

#[test]
fn full_pipeline_runs_on_the_committed_fixture_without_panicking() {
    let rows = load_csv(concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/sample.csv")).unwrap();
    assert_eq!(rows.len(), 3);

    let candidates: Vec<Candidate> = rows.iter().map(Candidate::from_row).collect();
    // One "died" (bought, lost), one "unknown" (gate rejection, no outcome anchor), one
    // "pumped" (bought, won) — the fixture is deliberately mixed-class so both CV
    // harnesses below have something real to chew on.
    let labeled_count = candidates.iter().filter(|c| c.label.is_some()).count();
    assert_eq!(
        labeled_count, 2,
        "'unknown' rows must be excluded from training"
    );

    let loo = leave_one_out(&candidates);
    assert_eq!(loo.n_labeled, 2);
    assert_eq!(loo.n_winners, 1);
    assert_eq!(loo.n_losers, 1);
    // A single winner/loser pair is enough for AUC to be defined (it just won't be
    // statistically meaningful) — this is exactly the small-n case the real research
    // pass hit for most features, and the pipeline must not crash on it.
    assert!(loo.auc.is_some());

    let wf = walk_forward(&candidates, 0);
    // min_train_n=0: every labeled row gets a fold, the first trained on an empty
    // (inert, predicts 0.5) model since there is nothing prior to learn from yet.
    assert_eq!(wf.folds.len(), 2);
}
