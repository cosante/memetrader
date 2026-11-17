//! Information-coefficient and walk-forward stats. The "IC" here is a
//! plain Pearson correlation between a model's scores and the forward
//! returns they are trying to predict — the standard, simplest real
//! definition, not a stand-in.

use walkfwd::WalkForward;

use crate::error::{AlphaError, AlphaResult};
use crate::IcReport;

/// Pearson correlation between `scores` and `labels`. `0.0` when either
/// series has zero variance (a constant score or a constant label has
/// no linear relationship to report, not an error).
pub fn information_coefficient(scores: &[f64], labels: &[f64]) -> AlphaResult<f64> {
    if scores.len() != labels.len() {
        return Err(AlphaError::MismatchedLengths {
            left_len: scores.len(),
            right_len: labels.len(),
        });
    }
    if scores.is_empty() {
        return Ok(0.0);
    }

    let n = scores.len() as f64;
    let mean_s = scores.iter().sum::<f64>() / n;
    let mean_l = labels.iter().sum::<f64>() / n;

    let mut cov = 0.0;
    let mut var_s = 0.0;
    let mut var_l = 0.0;
    for (s, l) in scores.iter().zip(labels.iter()) {
        let ds = s - mean_s;
        let dl = l - mean_l;
        cov += ds * dl;
        var_s += ds * ds;
        var_l += dl * dl;
    }

    if var_s <= 0.0 || var_l <= 0.0 {
        return Ok(0.0);
    }
    Ok(cov / (var_s.sqrt() * var_l.sqrt()))
}

/// Splits `scores`/`labels` (already in time order) into
/// [`WalkForward`] folds and reports the IC computed on each fold's
/// *test* window only — training-window rows never contribute to a
/// fold's own reported IC, which is what `tests/walk_no_leak.rs` in
/// `backtest` (and this crate's own `tests/no_leakage.rs`) checks.
pub fn walk_forward_ic(scores: &[f64], labels: &[f64], wf: &WalkForward) -> AlphaResult<IcReport> {
    if scores.len() != labels.len() {
        return Err(AlphaError::MismatchedLengths {
            left_len: scores.len(),
            right_len: labels.len(),
        });
    }

    let overall_ic = information_coefficient(scores, labels)?;

    let folds = wf.folds(scores.len());
    let mut walk_forward_ics = Vec::with_capacity(folds.len());
    for fold in &folds {
        let test_scores = &scores[fold.test.clone()];
        let test_labels = &labels[fold.test.clone()];
        walk_forward_ics.push(information_coefficient(test_scores, test_labels)?);
    }

    let mean_walk_forward_ic = if walk_forward_ics.is_empty() {
        0.0
    } else {
        walk_forward_ics.iter().sum::<f64>() / walk_forward_ics.len() as f64
    };

    Ok(IcReport {
        ic: overall_ic,
        n: scores.len(),
        walk_forward_ics,
        mean_walk_forward_ic,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_perfect_linear_relationship_has_ic_near_one() {
        let scores = vec![1.0, 2.0, 3.0, 4.0, 5.0];
        let labels = vec![0.1, 0.2, 0.3, 0.4, 0.5];
        let ic = information_coefficient(&scores, &labels).unwrap();
        assert!((ic - 1.0).abs() < 1e-9);
    }

    #[test]
    fn a_constant_score_has_zero_ic_not_an_error() {
        let scores = vec![1.0, 1.0, 1.0];
        let labels = vec![0.1, 0.2, 0.3];
        assert_eq!(information_coefficient(&scores, &labels).unwrap(), 0.0);
    }

    #[test]
    fn mismatched_lengths_are_rejected() {
        assert!(information_coefficient(&[1.0], &[1.0, 2.0]).is_err());
    }

    #[test]
    fn walk_forward_ic_reports_one_entry_per_fold() {
        let scores: Vec<f64> = (0..20).map(|i| i as f64).collect();
        let labels: Vec<f64> = (0..20).map(|i| i as f64 * 0.1).collect();
        let wf = WalkForward::new(10, 5, 5).unwrap();
        let report = walk_forward_ic(&scores, &labels, &wf).unwrap();
        assert_eq!(report.walk_forward_ics.len(), wf.folds(scores.len()).len());
        assert!(report.mean_walk_forward_ic > 0.9);
    }
}
