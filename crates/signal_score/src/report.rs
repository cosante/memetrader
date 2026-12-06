//! Renders a [`crate::cv::CvReport`] into the plain-text report both the
//! CLI prints and `research/signal-score-2026-12-06.md` quotes from —
//! one source of truth for the numbers, never hand-copied/retyped.

use crate::cv::CvReport;

pub fn render_report(title: &str, report: &CvReport) -> String {
    let mut out = String::new();
    out.push_str(&format!("== {title} ==\n"));
    out.push_str(&format!(
        "n_labeled={} (winners={}, losers={}), folds={}\n",
        report.n_labeled,
        report.n_winners,
        report.n_losers,
        report.folds.len()
    ));
    match report.auc {
        Some(auc) => out.push_str(&format!(
            "AUC = {auc:.3} (0.5 = no better than a coin flip)\n"
        )),
        None => out.push_str("AUC = undefined (held-out folds were all one class)\n"),
    }
    out.push_str(&format!(
        "accuracy @ 0.5 threshold = {:.3}\n",
        report.accuracy_at_half
    ));
    out.push_str("\nfeature separation (winner mean - loser mean, 95% bootstrap CI):\n");
    for sep in &report.feature_separation {
        let crosses_zero = sep.ci_low <= 0.0 && sep.ci_high >= 0.0;
        out.push_str(&format!(
            "  {:<20} diff={:>9.3}  ci=[{:>9.3}, {:>9.3}]{}\n",
            sep.feature,
            sep.diff,
            sep.ci_low,
            sep.ci_high,
            if crosses_zero {
                "  (crosses zero: not significant at this n)"
            } else {
                ""
            }
        ));
    }
    if report.feature_separation.is_empty() {
        out.push_str("  (no separation computable: need at least one winner and one loser)\n");
    }
    out
}
