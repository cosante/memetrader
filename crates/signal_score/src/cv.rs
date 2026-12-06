//! Cross-validation appropriate to this dataset's size: a handful of
//! real trades and gate rejections, not thousands. Two harnesses:
//!
//! - [`leave_one_out`]: trains on every labeled candidate but one,
//!   predicts the held-out one, repeats for every candidate. Uses every
//!   bit of a small `n`, at the cost of not respecting time order (a
//!   later trade can "train" a prediction for an earlier one) — reported
//!   alongside, not instead of, the walk-forward result.
//! - [`walk_forward`]: trains only on candidates whose timestamp is
//!   strictly before the one being predicted, replaying the model as it
//!   would really have accrued evidence over time. This is the harness
//!   that answers "would this have actually helped the live bot," but
//!   needs more history before its first fold, so at small `n` it can
//!   have very few folds.
//!
//! Neither harness invents confidence it doesn't have: [`CvReport::auc`]
//! is `None` when the labeled set has only one class (AUC is undefined
//! with zero negatives or zero positives), and
//! [`feature_separation`] reports a bootstrap interval, not a point
//! estimate dressed up as certainty.

use crate::features::{Candidate, FEATURE_NAMES};
use crate::model::{LogisticModel, TrainConfig};

#[derive(Debug, Clone)]
pub struct FoldResult {
    pub id: String,
    pub symbol: String,
    pub predicted_proba: f64,
    pub actual_label: f64,
}

#[derive(Debug, Clone)]
pub struct FeatureSeparation {
    pub feature: String,
    pub winner_mean: f64,
    pub loser_mean: f64,
    pub diff: f64,
    /// 95% bootstrap interval on `diff`, resampling winners and losers
    /// independently with replacement — deterministic (fixed seed), so
    /// re-running this report reproduces the exact same interval.
    pub ci_low: f64,
    pub ci_high: f64,
}

#[derive(Debug, Clone)]
pub struct CvReport {
    pub n_labeled: usize,
    pub n_winners: usize,
    pub n_losers: usize,
    pub folds: Vec<FoldResult>,
    pub auc: Option<f64>,
    pub accuracy_at_half: f64,
    pub feature_separation: Vec<FeatureSeparation>,
}

fn labeled(candidates: &[Candidate]) -> Vec<&Candidate> {
    candidates.iter().filter(|c| c.label.is_some()).collect()
}

/// Mann-Whitney-style AUC: the fraction of (winner, loser) pairs the
/// model ranked correctly, with ties counted as half a correct pair.
/// `None` when there are zero winners or zero losers in `folds` — AUC
/// has no meaning in that case, and this never silently reports `1.0`
/// or `0.5` to paper over it.
fn auc_from_folds(folds: &[FoldResult]) -> Option<f64> {
    let winners: Vec<f64> = folds
        .iter()
        .filter(|f| f.actual_label > 0.5)
        .map(|f| f.predicted_proba)
        .collect();
    let losers: Vec<f64> = folds
        .iter()
        .filter(|f| f.actual_label <= 0.5)
        .map(|f| f.predicted_proba)
        .collect();
    if winners.is_empty() || losers.is_empty() {
        return None;
    }
    let mut correct_pairs = 0.0;
    for w in &winners {
        for l in &losers {
            if w > l {
                correct_pairs += 1.0;
            } else if (w - l).abs() < 1e-12 {
                correct_pairs += 0.5;
            }
        }
    }
    Some(correct_pairs / (winners.len() as f64 * losers.len() as f64))
}

fn accuracy_from_folds(folds: &[FoldResult]) -> f64 {
    if folds.is_empty() {
        return 0.0;
    }
    let correct = folds
        .iter()
        .filter(|f| (f.predicted_proba >= 0.5) == (f.actual_label >= 0.5))
        .count();
    correct as f64 / folds.len() as f64
}

/// Leave-one-out CV over every labeled candidate. Returns a report with
/// `n_labeled <= 1` folds empty — a dataset that small cannot leave
/// anything out and still have something to train on, and this says so
/// via an empty `folds` rather than pretending to cross-validate.
pub fn leave_one_out(candidates: &[Candidate]) -> CvReport {
    let labeled = labeled(candidates);
    let n = labeled.len();
    let mut folds = Vec::new();
    if n > 1 {
        for i in 0..n {
            let train_x: Vec<Vec<f64>> = labeled
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(_, c)| c.to_vector())
                .collect();
            let train_y: Vec<f64> = labeled
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != i)
                .map(|(_, c)| c.label.unwrap())
                .collect();
            let model =
                LogisticModel::train(&train_x, &train_y, FEATURE_NAMES, TrainConfig::default());
            let held_out = labeled[i];
            folds.push(FoldResult {
                id: held_out.id.clone(),
                symbol: held_out.symbol.clone(),
                predicted_proba: model.predict_proba(&held_out.to_vector()),
                actual_label: held_out.label.unwrap(),
            });
        }
    }
    build_report(&labeled, folds)
}

/// Walk-forward CV: sorts labeled candidates by `at` (ISO-8601 strings
/// sort correctly lexically), then for each candidate at index `i >=
/// min_train_n`, trains only on indices `< i` and predicts index `i`.
/// `min_train_n` lets a caller require, e.g., at least 3 prior labeled
/// examples before the first fold is attempted.
pub fn walk_forward(candidates: &[Candidate], min_train_n: usize) -> CvReport {
    let mut labeled_sorted = labeled(candidates);
    labeled_sorted.sort_by(|a, b| a.at.cmp(&b.at));
    let n = labeled_sorted.len();
    let mut folds = Vec::new();
    for i in min_train_n..n {
        let train_x: Vec<Vec<f64>> = labeled_sorted[..i].iter().map(|c| c.to_vector()).collect();
        let train_y: Vec<f64> = labeled_sorted[..i]
            .iter()
            .map(|c| c.label.unwrap())
            .collect();
        let model = LogisticModel::train(&train_x, &train_y, FEATURE_NAMES, TrainConfig::default());
        let target = labeled_sorted[i];
        folds.push(FoldResult {
            id: target.id.clone(),
            symbol: target.symbol.clone(),
            predicted_proba: model.predict_proba(&target.to_vector()),
            actual_label: target.label.unwrap(),
        });
    }
    build_report(&labeled_sorted, folds)
}

fn build_report(labeled: &[&Candidate], folds: Vec<FoldResult>) -> CvReport {
    let n_winners = labeled.iter().filter(|c| c.label == Some(1.0)).count();
    let n_losers = labeled.iter().filter(|c| c.label == Some(0.0)).count();
    CvReport {
        n_labeled: labeled.len(),
        n_winners,
        n_losers,
        auc: auc_from_folds(&folds),
        accuracy_at_half: accuracy_from_folds(&folds),
        folds,
        feature_separation: feature_separation(labeled),
    }
}

/// Deterministic xorshift64* — a fixed, documented seed so the
/// bootstrap interval below is exactly reproducible, with zero new
/// dependency on a `rand` crate for one small, fully-owned loop.
struct Xorshift64(u64);
impl Xorshift64 {
    fn next_f64(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        (x >> 11) as f64 / (1u64 << 53) as f64
    }
    fn next_index(&mut self, len: usize) -> usize {
        (self.next_f64() * len as f64) as usize % len.max(1)
    }
}

const BOOTSTRAP_SEED: u64 = 0x9E3779B97F4A7C15;
const BOOTSTRAP_RESAMPLES: usize = 2_000;

/// For every feature, the raw mean among winners vs losers in the
/// labeled set, and a 95% bootstrap interval on that difference. At
/// this dataset's real `n` (see the research doc), most of these
/// intervals are expected to cross zero — that is the honest finding,
/// not a bug in this function.
pub fn feature_separation(labeled: &[&Candidate]) -> Vec<FeatureSeparation> {
    let winners: Vec<Vec<f64>> = labeled
        .iter()
        .filter(|c| c.label == Some(1.0))
        .map(|c| c.to_vector())
        .collect();
    let losers: Vec<Vec<f64>> = labeled
        .iter()
        .filter(|c| c.label == Some(0.0))
        .map(|c| c.to_vector())
        .collect();
    if winners.is_empty() || losers.is_empty() {
        return Vec::new();
    }
    let mean_col = |rows: &[Vec<f64>], j: usize| -> f64 {
        rows.iter().map(|r| r[j]).sum::<f64>() / rows.len() as f64
    };
    let mut rng = Xorshift64(BOOTSTRAP_SEED);
    FEATURE_NAMES
        .iter()
        .enumerate()
        .map(|(j, name)| {
            let winner_mean = mean_col(&winners, j);
            let loser_mean = mean_col(&losers, j);
            let mut diffs = Vec::with_capacity(BOOTSTRAP_RESAMPLES);
            for _ in 0..BOOTSTRAP_RESAMPLES {
                let w_sample_mean: f64 = (0..winners.len())
                    .map(|_| winners[rng.next_index(winners.len())][j])
                    .sum::<f64>()
                    / winners.len() as f64;
                let l_sample_mean: f64 = (0..losers.len())
                    .map(|_| losers[rng.next_index(losers.len())][j])
                    .sum::<f64>()
                    / losers.len() as f64;
                diffs.push(w_sample_mean - l_sample_mean);
            }
            diffs.sort_by(|a, b| a.total_cmp(b));
            let lo_idx = ((diffs.len() as f64) * 0.025) as usize;
            let hi_idx = (((diffs.len() as f64) * 0.975) as usize).min(diffs.len() - 1);
            FeatureSeparation {
                feature: name.to_string(),
                winner_mean,
                loser_mean,
                diff: winner_mean - loser_mean,
                ci_low: diffs[lo_idx],
                ci_high: diffs[hi_idx],
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dataset::DatasetRow;

    fn row(id: &str, at: &str, liq: f64, label: &str) -> DatasetRow {
        DatasetRow {
            id: id.into(),
            at: at.into(),
            symbol: id.into(),
            mint: format!("mint-{id}"),
            gate: "propose_auto_buy".into(),
            decided_action: "bought".into(),
            buy_sol: Some(0.05),
            liq_usd: Some(liq),
            mcap: None,
            top10_pct: Some(10.0),
            holder_growth_pct: Some(0.0),
            pool_age_h: Some(1.0),
            buys_1h: Some(100.0),
            sells_1h: Some(100.0),
            pace_5m_vs_1h: Some(1.0),
            runner_1h_pct: None,
            ath_pct: Some(50.0),
            rug_score: Some(1.0),
            lp_locked_pct: Some(100.0),
            dev_pct: Some(0.0),
            insider_pct: Some(0.0),
            insider_nets: Some(0.0),
            has_x_handle: Some(true),
            serial_launches_24h: Some(0.0),
            serial_launches_total: Some(0.0),
            migrated_ratio: Some(1.0),
            source: Some("runner".into()),
            outcome_has_pairs: Some(true),
            outcome_liq_usd_now: None,
            outcome_price_change_h1: None,
            outcome_price_change_h6: None,
            outcome_price_change_h24: None,
            outcome_multiple: None,
            label: label.into(),
        }
    }

    fn toy_candidates() -> Vec<Candidate> {
        vec![
            Candidate::from_row(&row("a", "2026-12-01T00:00:00Z", 500_000.0, "pumped")),
            Candidate::from_row(&row("b", "2026-12-02T00:00:00Z", 10_000.0, "died")),
            Candidate::from_row(&row("c", "2026-12-03T00:00:00Z", 400_000.0, "pumped")),
            Candidate::from_row(&row("d", "2026-12-04T00:00:00Z", 8_000.0, "died")),
            Candidate::from_row(&row("e", "2026-12-05T00:00:00Z", 600_000.0, "pumped")),
            Candidate::from_row(&row("f", "2026-12-06T00:00:00Z", 9_000.0, "flat")),
        ]
    }

    #[test]
    fn leave_one_out_produces_one_fold_per_labeled_row() {
        let cands = toy_candidates();
        let report = leave_one_out(&cands);
        assert_eq!(report.n_labeled, 6);
        assert_eq!(report.folds.len(), 6);
        assert!(report.auc.is_some());
    }

    #[test]
    fn walk_forward_never_trains_on_the_future() {
        let cands = toy_candidates();
        let report = walk_forward(&cands, 2);
        // First 2 are training-only; folds start at index 2, so 4 folds total.
        assert_eq!(report.folds.len(), 4);
    }

    #[test]
    fn single_class_dataset_has_no_auc_not_a_fake_one() {
        let rows = vec![
            Candidate::from_row(&row("a", "2026-12-01T00:00:00Z", 500_000.0, "pumped")),
            Candidate::from_row(&row("b", "2026-12-02T00:00:00Z", 400_000.0, "pumped")),
            Candidate::from_row(&row("c", "2026-12-03T00:00:00Z", 300_000.0, "pumped")),
        ];
        let report = leave_one_out(&rows);
        assert_eq!(report.auc, None);
    }

    #[test]
    fn unknown_labeled_rows_are_excluded_from_both_harnesses() {
        let mut cands = toy_candidates();
        cands.push(Candidate::from_row(&row(
            "g",
            "2026-12-07T00:00:00Z",
            1.0,
            "unknown",
        )));
        let report = leave_one_out(&cands);
        assert_eq!(
            report.n_labeled, 6,
            "the 7th row ('unknown') must not count"
        );
    }

    #[test]
    fn feature_separation_is_deterministic() {
        let cands = toy_candidates();
        let labeled_refs: Vec<&Candidate> = cands.iter().filter(|c| c.label.is_some()).collect();
        let a = feature_separation(&labeled_refs);
        let b = feature_separation(&labeled_refs);
        for (x, y) in a.iter().zip(b.iter()) {
            assert_eq!(x.ci_low, y.ci_low);
            assert_eq!(x.ci_high, y.ci_high);
        }
    }

    #[test]
    fn feature_separation_finds_the_real_signal_in_liquidity() {
        let cands = toy_candidates();
        let labeled_refs: Vec<&Candidate> = cands.iter().filter(|c| c.label.is_some()).collect();
        let sep = feature_separation(&labeled_refs);
        let liq = sep.iter().find(|s| s.feature == "liq_usd_log10").unwrap();
        assert!(
            liq.diff > 0.0,
            "winners had far higher liquidity in this toy set"
        );
    }
}
